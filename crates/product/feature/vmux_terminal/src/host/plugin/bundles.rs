use std::path::{Path, PathBuf};

use crate::settings::{TerminalSettings, TerminalTheme};
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_transform::prelude::*;
use vmux_api::PageIcon;
use vmux_api::protocol::{CommandLifecycleKind, ProcessId};
use vmux_cef::prelude::{WebviewSize, WebviewWindowed};
use vmux_contract::layout::CloseRequiresConfirmation;
use vmux_contract::layout::surface::Browser;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::{BindsEditingChords, HostsPage};
use vmux_flex::prelude::*;

use super::TerminalPlugin;
use crate::Terminal;
use crate::host::process_control::TerminalGridSize;
use crate::launch::TerminalLaunch;
pub use vmux_contract::terminal::SavedTerminalProcess;

#[derive(EntityEvent, Clone)]
pub(in crate::host) struct SpawnPlacedTerminal {
    #[event_target]
    pub(in crate::host) stack: Entity,
    pub(in crate::host) request: TerminalStackSpawnRequest,
}

#[derive(Event)]
pub struct RestartPty {
    pub entity: Entity,
}

#[derive(Message, Clone)]
pub struct TerminalStackSpawnRequest {
    pub pane: Entity,
    pub cwd: Option<PathBuf>,
    pub shell: Option<String>,
    pub agent_run: bool,
    pub pending_input: Option<Vec<u8>>,
    pub process_id: Option<ProcessId>,
    pub activate: bool,
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct TerminalStackSpawnSet;

#[derive(Bundle)]
pub struct TerminalBundle {
    terminal: Terminal,
    browser: Browser,
    close_confirmation: CloseRequiresConfirmation,
    process_id: ProcessId,
    launch: TerminalLaunch,
    pending_create: PendingServiceCreate,
    metadata: PageMetadata,
    webview: WebviewWindowed,
    page_host: HostsPage,
    editing_chords: BindsEditingChords,
    size: WebviewSize,
    grid_size: TerminalGridSize,
    transform: Transform,
    node: Node,
    visibility: Visibility,
}

impl TerminalBundle {
    pub(super) fn default_shell(settings: &TerminalSettings) -> String {
        TerminalTheme::resolve_from(settings, &settings.default_theme).shell
    }

    pub fn new(settings: &TerminalSettings) -> Self {
        Self::with_cwd(settings, None)
    }

    pub fn with_cwd(settings: &TerminalSettings, cwd: Option<&Path>) -> Self {
        Self::with_shell(settings, cwd, None)
    }

    pub(super) fn with_shell(
        settings: &TerminalSettings,
        cwd: Option<&Path>,
        shell: Option<&str>,
    ) -> Self {
        let shell = shell
            .map(str::to_string)
            .unwrap_or_else(|| Self::default_shell(settings));
        let cwd = cwd
            .filter(|directory| !directory.to_string_lossy().contains("://"))
            .map(|directory| directory.to_string_lossy().to_string())
            .unwrap_or_default();
        let process_id = ProcessId::default();
        Self {
            terminal: Terminal,
            browser: Browser,
            close_confirmation: CloseRequiresConfirmation,
            process_id,
            launch: TerminalLaunch {
                command: shell,
                args: Vec::new(),
                cwd,
                env: Vec::new(),
            },
            pending_create: PendingServiceCreate,
            metadata: PageMetadata {
                title: {
                    let id = process_id.to_string();
                    format!("Terminal ({})", id.get(..8).unwrap_or(&id))
                },
                url: TerminalPlugin::url().to_string(),
                icon: PageIcon::None,
                bg_color: None,
            },
            webview: WebviewWindowed,
            page_host: HostsPage,
            editing_chords: BindsEditingChords,
            size: WebviewSize(Vec2::new(1280.0, 720.0)),
            grid_size: TerminalGridSize::default(),
            transform: Transform::default(),
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..Default::default()
            },
            visibility: Visibility::Visible,
        }
    }
}

#[derive(Bundle)]
pub struct ReattachedTerminalBundle {
    terminal: Terminal,
    browser: Browser,
    close_confirmation: CloseRequiresConfirmation,
    process_id: ProcessId,
    pending_attach: PendingServiceAttach,
    metadata: PageMetadata,
    webview: WebviewWindowed,
    page_host: HostsPage,
    editing_chords: BindsEditingChords,
    size: WebviewSize,
    grid_size: TerminalGridSize,
    transform: Transform,
    node: Node,
    visibility: Visibility,
}

impl ReattachedTerminalBundle {
    pub fn new(process_id: ProcessId) -> Self {
        Self {
            terminal: Terminal,
            browser: Browser,
            close_confirmation: CloseRequiresConfirmation,
            process_id,
            pending_attach: PendingServiceAttach,
            metadata: PageMetadata {
                title: {
                    let id = process_id.to_string();
                    format!("Terminal ({})", id.get(..8).unwrap_or(&id))
                },
                url: TerminalPlugin::url().to_string(),
                icon: PageIcon::None,
                bg_color: None,
            },
            webview: WebviewWindowed,
            page_host: HostsPage,
            editing_chords: BindsEditingChords,
            size: WebviewSize(Vec2::new(1280.0, 720.0)),
            grid_size: TerminalGridSize::default(),
            transform: Transform::default(),
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..Default::default()
            },
            visibility: Visibility::Visible,
        }
    }
}

#[derive(Component)]
pub struct PendingServiceCreate;

impl PendingServiceCreate {
    pub(super) const MAX_CONCURRENT: usize = 8;
}

#[derive(Component)]
pub struct DetachOnRemove;

#[derive(Component)]
pub(super) struct PendingServiceAttach;

#[derive(Component)]
pub(crate) struct ShellOutputSeen;

pub(super) struct ShellOutputCheck {
    pub(super) has_content: bool,
    pub(super) cursor_col: u16,
}

impl ShellOutputCheck {
    pub(super) fn is_ready(&self) -> bool {
        self.has_content && self.cursor_col > 0
    }
}

#[derive(Component)]
pub struct AwaitingProcessCreated;

#[derive(EntityEvent)]
pub struct TerminalRestartRequest {
    #[event_target]
    pub terminal: Entity,
}

#[derive(Message, Debug, Clone)]
pub struct ProcessExitedEvent {
    pub process_id: ProcessId,
}

#[derive(Message, Debug, Clone)]
pub struct CommandLifecycleEvent {
    pub process_id: ProcessId,
    pub kind: CommandLifecycleKind,
}

#[derive(Message, Debug, Clone)]
pub struct TerminalReinputRequest {
    pub process_id: ProcessId,
    pub data: Vec<u8>,
}

#[derive(Message, Debug, Clone)]
pub struct OscTitleChanged {
    pub process_id: ProcessId,
    pub title: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::prelude::*;
    use bevy_ecs::message::Messages;
    use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle};

    use super::super::tests::process_id;
    use crate::host::input_queue::{InputQueuePlugin, PendingInputProbe, QueueTerminalInput};
    use crate::host::request::TerminalRequestPlugin;

    #[test]
    fn terminal_reinput_preserves_existing_queued_input() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ));
        let pid = process_id(7);
        let terminal = app.world_mut().spawn((Terminal, pid)).id();
        app.world_mut().write_message(QueueTerminalInput {
            terminal,
            data: b"initial\r".to_vec(),
        });
        app.world_mut().write_message(TerminalReinputRequest {
            process_id: pid,
            data: b"next\r".to_vec(),
        });
        app.update();

        assert_eq!(
            PendingInputProbe::pending_input(app.world_mut(), terminal),
            [b"initial\r".to_vec(), b"next\r".to_vec()]
        );
    }

    #[test]
    fn terminal_reinput_preserves_multiple_messages_in_order() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ));
        let pid = process_id(8);
        let terminal = app.world_mut().spawn((Terminal, pid)).id();

        app.world_mut()
            .resource_mut::<Messages<TerminalReinputRequest>>()
            .write(TerminalReinputRequest {
                process_id: pid,
                data: b"one\r".to_vec(),
            });
        app.world_mut()
            .resource_mut::<Messages<TerminalReinputRequest>>()
            .write(TerminalReinputRequest {
                process_id: pid,
                data: b"two\r".to_vec(),
            });
        app.update();

        assert_eq!(
            PendingInputProbe::pending_input(app.world_mut(), terminal),
            [b"one\r".to_vec(), b"two\r".to_vec()]
        );
    }

    #[test]
    fn terminal_send_resolves_target_by_process_id_uuid() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TerminalRequestPlugin,
        ));
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack::default()));

        let parent = app.world_mut().spawn_empty().id();
        let pid = process_id(7);
        let terminal = app
            .world_mut()
            .spawn((Terminal, pid))
            .insert(ChildOf(parent))
            .id();

        app.world_mut()
            .resource_mut::<Messages<crate::TerminalSendRequest>>()
            .write(crate::TerminalSendRequest {
                text: "hi".to_string(),
                terminal: Some(pid.to_string()),
                raw_bytes: None,
            });
        app.update();

        assert_eq!(
            PendingInputProbe::pending_input(app.world_mut(), terminal),
            [b"hi".to_vec()]
        );
    }

    #[test]
    fn shell_prompt_ready_only_once_cursor_is_past_column_zero() {
        assert!(
            !ShellOutputCheck {
                has_content: false,
                cursor_col: 0
            }
            .is_ready(),
            "no output yet"
        );
        assert!(
            !ShellOutputCheck {
                has_content: true,
                cursor_col: 0
            }
            .is_ready(),
            "banner line ends in a newline (cursor at column 0)"
        );
        assert!(
            ShellOutputCheck {
                has_content: true,
                cursor_col: 3
            }
            .is_ready(),
            "drawn prompt leaves the cursor after the prompt string"
        );
    }
}
