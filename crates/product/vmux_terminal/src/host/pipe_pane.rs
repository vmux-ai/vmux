use std::collections::HashMap;
use std::env;
use std::io::Write;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use vmux_api::protocol::ProcessId;
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::notify::OsNotify;
use vmux_ecs::{AsyncIoTask, AsyncIoTaskPlugin, DomainSet, PipelinePlugin, TaskError};
use vmux_path::AppendFile;
use vmux_transport::ServiceMessageSet;

use super::command::PipePaneRequest;
use super::input_queue::TerminalProcessIndex;
use super::service::{TerminalProcessOutput, TerminalViewportUpdate};
use crate::Terminal;

pub(super) struct PipePanePlugin;

impl Plugin for PipePanePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, AsyncIoTaskPlugin::<PipePaneDone>::default()))
            .add_message::<PipePaneRequest>()
            .add_message::<OsNotify>()
            .add_systems(Update, toggle.in_set(DomainSet::Domain))
            .add_systems(
                Update,
                (forward_raw_output, forward_viewport_output).after(ServiceMessageSet),
            )
            .add_systems(Update, collect_completion)
            .add_observer(cleanup);
    }
}

#[derive(Component)]
pub struct PipePaneState {
    pub path: PathBuf,
    pub sender: UnboundedSender<Vec<u8>>,
    pub sink: Entity,
    pub saw_raw_output: bool,
    pub written_rows: HashMap<u32, String>,
}

#[derive(Component)]
struct PipePaneSink {
    terminal: Entity,
    path: PathBuf,
}

#[derive(Component)]
struct PipePaneDone;

struct PipePathSpec<'a>(Option<&'a str>, ProcessId);

impl From<PipePathSpec<'_>> for PathBuf {
    fn from(spec: PipePathSpec<'_>) -> Self {
        let Some(raw) = spec.0.map(str::trim).filter(|s| !s.is_empty()) else {
            let id = spec.1.to_string();
            let short = id.get(..8).unwrap_or(&id);
            return env::temp_dir().join(format!("vmux-pipe-{short}.log"));
        };
        if let Some(rest) = raw.strip_prefix("~/")
            && let Some(home) = vmux_path::UserHome::try_from(()).ok()
        {
            return home.as_path().join(rest);
        }
        Self::from(raw)
    }
}

fn toggle(
    mut requests: PopulatedMessageReader<PipePaneRequest>,
    focus: FocusedStack,
    terminals: Query<(Entity, &ProcessId, &ChildOf, Option<&PipePaneState>), With<Terminal>>,
    mut commands: Commands,
) {
    let focused_terminal = focus.stack.and_then(|stack| {
        terminals
            .iter()
            .find(|(_, _, parent, _)| parent.get() == stack)
            .map(|(entity, pid, _, pipe)| (entity, *pid, pipe.map(|p| (p.sink, p.path.clone()))))
    });
    for request in requests.read() {
        let Some((terminal, process_id, existing)) = focused_terminal.as_ref() else {
            continue;
        };
        if let Some((sink, current_path)) = existing {
            commands.entity(*terminal).remove::<PipePaneState>();
            commands.entity(*sink).try_despawn();
            let same_or_toggle_off = request
                .path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none_or(|raw| {
                    PathBuf::from(PipePathSpec(Some(raw), *process_id)) == *current_path
                });
            if same_or_toggle_off {
                continue;
            }
        }
        let path = PathBuf::from(PipePathSpec(request.path.as_deref(), *process_id));
        let (sender, mut receiver) = unbounded_channel::<Vec<u8>>();
        let sink_path = path.clone();
        let task = AsyncIoTask::<PipePaneDone>::spawn(async move {
            let mut file = AppendFile::try_from(sink_path.as_path())
                .map_err(|err| err.to_string())?
                .0;
            while let Some(chunk) = receiver.recv().await {
                file.write_all(&chunk).map_err(|err| err.to_string())?;
                file.flush().map_err(|err| err.to_string())?;
            }
            Ok(PipePaneDone)
        });
        let sink = commands
            .spawn((
                Name::new(format!("Pipe pane sink: {}", path.display())),
                PipePaneSink {
                    terminal: *terminal,
                    path: path.clone(),
                },
                task,
            ))
            .id();
        commands.entity(*terminal).insert(PipePaneState {
            path,
            sender,
            sink,
            saw_raw_output: false,
            written_rows: HashMap::new(),
        });
    }
}

fn forward_raw_output(
    mut output: PopulatedMessageReader<TerminalProcessOutput>,
    process_index: Single<&TerminalProcessIndex>,
    mut pipes: Query<&mut PipePaneState, With<Terminal>>,
) {
    for message in output.read() {
        let Some(entity) = process_index.by_process.get(&message.process_id).copied() else {
            continue;
        };
        let Ok(mut pipe) = pipes.get_mut(entity) else {
            continue;
        };
        pipe.saw_raw_output = true;
        if !message.data.is_empty() {
            let _ = pipe.sender.send(message.data.clone());
        }
    }
}

fn forward_viewport_output(
    mut updates: PopulatedMessageReader<TerminalViewportUpdate>,
    process_index: Single<&TerminalProcessIndex>,
    mut pipes: Query<&mut PipePaneState, With<Terminal>>,
) {
    for update in updates.read() {
        let Some(entity) = process_index.by_process.get(&update.process_id).copied() else {
            continue;
        };
        let Ok(mut pipe) = pipes.get_mut(entity) else {
            continue;
        };
        if pipe.saw_raw_output {
            continue;
        }
        let mut lines = update.patch.changed_lines.clone();
        lines.sort_by_key(|(row, _)| *row);
        let mut batch = Vec::new();
        for (row, line) in lines {
            let text: String = line.spans.iter().map(|span| span.text.as_str()).collect();
            let trimmed = text.trim_end();
            if trimmed.is_empty() {
                continue;
            }
            if pipe.written_rows.get(&row).map(String::as_str) == Some(trimmed) {
                continue;
            }
            pipe.written_rows.insert(row, trimmed.to_string());
            batch.extend_from_slice(trimmed.as_bytes());
            batch.push(b'\n');
        }
        if !batch.is_empty() {
            let _ = pipe.sender.send(batch);
        }
    }
}

fn collect_completion(
    done: Query<(Entity, &PipePaneSink), With<PipePaneDone>>,
    failed: Query<(Entity, &PipePaneSink, &TaskError<PipePaneDone>)>,
    pipes: Query<&PipePaneState, With<Terminal>>,
    mut notifications: MessageWriter<OsNotify>,
    mut commands: Commands,
) {
    for (sink_entity, sink) in &done {
        if pipes
            .get(sink.terminal)
            .is_ok_and(|pipe| pipe.sink == sink_entity)
        {
            commands.entity(sink.terminal).remove::<PipePaneState>();
        }
        commands.entity(sink_entity).despawn();
    }
    for (sink_entity, sink, error) in &failed {
        let reason = error
            .error()
            .cloned()
            .unwrap_or_else(|| "pipe task panicked".to_string());
        bevy_log::warn!(
            "pipe_pane write failed for {}: {reason}",
            sink.path.display()
        );
        notifications.write(OsNotify {
            title: "Pipe Pane Stopped".to_string(),
            body: format!("{}: {reason}", sink.path.display()),
        });
        if pipes
            .get(sink.terminal)
            .is_ok_and(|pipe| pipe.sink == sink_entity)
        {
            commands.entity(sink.terminal).remove::<PipePaneState>();
        }
        commands.entity(sink_entity).despawn();
    }
}

fn cleanup(
    trigger: On<Remove<Terminal>>,
    sinks: Query<(Entity, &PipePaneSink)>,
    mut commands: Commands,
) {
    let terminal = trigger.event_target();
    for (sink_entity, sink) in &sinks {
        if sink.terminal == terminal {
            commands.entity(sink_entity).try_despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;
    use crate::host::input_queue::InputQueuePlugin;
    use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle};
    use vmux_test::{Driver, TempDir};

    fn pipe_pane_app() -> (App, Entity, ProcessId) {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
            PipePanePlugin,
        ))
        .add_message::<TerminalProcessOutput>()
        .add_message::<TerminalViewportUpdate>();

        let stack = app.world_mut().spawn_empty().id();
        let pid = ProcessId::default();
        let terminal = app.world_mut().spawn((Terminal, pid, ChildOf(stack))).id();
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                tab: None,
                pane: None,
                stack: Some(stack),
            }));
        app.update();
        (app, terminal, pid)
    }

    #[test]
    fn pipe_pane_streams_output_to_file_and_closes_on_toggle_off() {
        let dir = TempDir::new("vmux-pipe-pane").unwrap();
        let file_path = dir.join("pane.log");
        let (mut app, terminal, pid) = pipe_pane_app();

        app.world_mut().write_message(PipePaneRequest {
            path: Some(file_path.to_string_lossy().into_owned()),
        });
        app.update();
        assert!(app.world().get::<PipePaneState>(terminal).is_some());

        app.world_mut().write_message(TerminalProcessOutput {
            process_id: pid,
            data: b"hello pipe\n".to_vec(),
        });
        app.update();

        Driver(&mut app)
            .drive_until(Duration::from_secs(2), |_| {
                fs::read_to_string(&file_path)
                    .map(|s| s.contains("hello pipe"))
                    .unwrap_or(false)
            })
            .expect("pipe output should flush to log file");
        assert_eq!(fs::read_to_string(&file_path).unwrap(), "hello pipe\n");

        app.world_mut()
            .write_message(PipePaneRequest { path: None });
        app.update();
        assert!(app.world().get::<PipePaneState>(terminal).is_none());
    }

    #[test]
    fn pipe_pane_cleans_up_and_notifies_on_io_error() {
        let dir = TempDir::new("vmux-pipe-pane-err").unwrap();
        let invalid_path = dir.join("missing-parent").join("pane.log");
        let (mut app, terminal, _) = pipe_pane_app();

        app.world_mut().write_message(PipePaneRequest {
            path: Some(invalid_path.to_string_lossy().into_owned()),
        });
        app.update();

        Driver(&mut app)
            .drive_until(Duration::from_secs(2), |world| {
                world.get::<PipePaneState>(terminal).is_none()
                    && world
                        .get_resource::<Messages<OsNotify>>()
                        .is_some_and(|messages| !messages.is_empty())
            })
            .expect("pipe IO error should notify and clean up");
        assert!(!Driver(&mut app).drain_messages::<OsNotify>().is_empty());
        assert!(app.world().get::<PipePaneState>(terminal).is_none());
    }
}
