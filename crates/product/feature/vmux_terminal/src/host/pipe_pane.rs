use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use vmux_api::protocol::ProcessId;
use vmux_ecs::notify::OsNotify;
use vmux_ecs::service::ServiceMessageSet;
use vmux_ecs::{DomainSet, IoTask, IoTaskPlugin, PipelinePlugin, TaskError};
use vmux_layout::stack::FocusedStack;

use super::command::PipePaneRequest;
use super::input_queue::{ProcessIndexLookup, TerminalProcessIndex};
use super::service::{TerminalProcessOutput, TerminalViewportUpdate};
use crate::Terminal;

pub(super) struct PipePanePlugin;

impl Plugin for PipePanePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, IoTaskPlugin::<(PipePaneDone,)>::default()))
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

struct PipePathSpec<'a>(Option<&'a str>);

impl PipePathSpec<'_> {
    fn resolve(self, process_id: ProcessId) -> PathBuf {
        let Some(raw) = self.0.map(str::trim).filter(|s| !s.is_empty()) else {
            let id = process_id.to_string();
            let short = id.get(..8).unwrap_or(&id);
            return std::env::temp_dir().join(format!("vmux-pipe-{short}.log"));
        };
        if let Some(rest) = raw.strip_prefix("~/")
            && let Ok(home) = std::env::var("HOME")
        {
            return PathBuf::from(home).join(rest);
        }
        PathBuf::from(raw)
    }
}

fn toggle(
    mut requests: MessageReader<PipePaneRequest>,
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
                .is_none_or(|raw| PipePathSpec(Some(raw)).resolve(*process_id) == *current_path);
            if same_or_toggle_off {
                continue;
            }
        }
        let path = PipePathSpec(request.path.as_deref()).resolve(*process_id);
        let (sender, mut receiver) = unbounded_channel::<Vec<u8>>();
        let sink_path = path.clone();
        let task = IoTask::<PipePaneDone>::spawn(async move {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&sink_path)
                .map_err(|err| err.to_string())?;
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
    mut output: MessageReader<TerminalProcessOutput>,
    process_index: Single<&TerminalProcessIndex>,
    mut pipes: Query<&mut PipePaneState, With<Terminal>>,
) {
    for message in output.read() {
        let Some(entity) = ProcessIndexLookup(&process_index).get(&message.process_id) else {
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
    mut updates: MessageReader<TerminalViewportUpdate>,
    process_index: Single<&TerminalProcessIndex>,
    mut pipes: Query<&mut PipePaneState, With<Terminal>>,
) {
    for update in updates.read() {
        let Some(entity) = ProcessIndexLookup(&process_index).get(&update.process_id) else {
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
        bevy::log::warn!(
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
    use std::time::{Duration, Instant};

    use super::*;
    use crate::host::input_queue::InputQueuePlugin;
    use vmux_layout::active_pane::ActiveStack;

    #[test]
    fn pipe_pane_streams_output_to_file_and_closes_on_toggle_off() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("pane.log");
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputQueuePlugin, PipePanePlugin))
            .add_message::<TerminalProcessOutput>()
            .add_message::<TerminalViewportUpdate>();

        let stack = app.world_mut().spawn_empty().id();
        let pid = ProcessId::new();
        let terminal = app.world_mut().spawn((Terminal, pid, ChildOf(stack))).id();
        app.world_mut().spawn(
            ActiveStack {
                tab: None,
                pane: None,
                stack: Some(stack),
            }
            .local_bundle(),
        );
        app.update();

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

        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if std::fs::read_to_string(&file_path)
                .map(|s| s.contains("hello pipe"))
                .unwrap_or(false)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(std::fs::read_to_string(&file_path).unwrap(), "hello pipe\n");

        app.world_mut()
            .write_message(PipePaneRequest { path: None });
        app.update();
        assert!(app.world().get::<PipePaneState>(terminal).is_none());
    }

    #[test]
    fn pipe_pane_cleans_up_and_notifies_on_io_error() {
        let dir = tempfile::tempdir().unwrap();
        let invalid_path = dir.path().join("missing-parent").join("pane.log");
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputQueuePlugin, PipePanePlugin))
            .add_message::<TerminalProcessOutput>()
            .add_message::<TerminalViewportUpdate>();

        let stack = app.world_mut().spawn_empty().id();
        let pid = ProcessId::new();
        let terminal = app.world_mut().spawn((Terminal, pid, ChildOf(stack))).id();
        app.world_mut().spawn(
            ActiveStack {
                tab: None,
                pane: None,
                stack: Some(stack),
            }
            .local_bundle(),
        );
        app.update();

        app.world_mut().write_message(PipePaneRequest {
            path: Some(invalid_path.to_string_lossy().into_owned()),
        });
        app.update();

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut notified = false;
        while Instant::now() < deadline {
            app.update();
            if app
                .world_mut()
                .resource_mut::<Messages<OsNotify>>()
                .drain()
                .next()
                .is_some()
            {
                notified = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(notified);
        assert!(app.world().get::<PipePaneState>(terminal).is_none());
    }
}
