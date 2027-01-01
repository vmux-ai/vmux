use crate::host::editor::{EditReadOnly, FileView};
use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{
    Children, Commands, Entity, Message, MessageWriter, On, PopulatedMessageReader, Query, With,
};
use vmux_api::command_bar::{CommandBarPick, CommandBarPicker, PickRequest};
use vmux_contract::event::{
    ExplorerFindInFilesRequest, ExplorerGoto, ExplorerRevealRequest, ExplorerToggleRequest,
    FileEncoding, FileEncodingReopenRequest, FileEncodingSaveRequest, FileIndent, FileLineEnding,
    FileShapeSet, FileStatusPickerOpen,
};
use vmux_contract::layout::stack::FocusedStack;
use vmux_ecs::{DomainSet, PipelinePlugin, UiEvent, UiIpcEventPlugin};
use vmux_manifest::command::{
    CommandBarDismiss, CommandBarOpenRequest, CommandBindingPlugin, CommandDispatch,
    CommandMessagePlugin, ResolvedLocale,
};
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;

use crate::host::editing::FileFindOpenRequest;
use crate::host::panel::{
    FilePanelChooseRequest, FilePanelDismissRequest, FilePanelNextRequest, FilePanelPreviousRequest,
};
use crate::host::picker::EditorPicks;
use crate::host::shape::BufferShape;
use crate::picker::{EditorPicker, EditorPickerId};
use vmux_i18n::Locale;

pub(crate) struct KeyPlugin;

impl Plugin for KeyPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        app.add_plugins((
            PipelinePlugin,
            UiIpcEventPlugin::<(FileStatusPickerOpen,)>::default(),
            UiIpcEventPlugin::<(PickRequest,)>::default(),
            CommandBindingPlugin {
                registrations: &[
                    FileToggleExplorerBinding::COMMAND_BINDING,
                    FileRevealInExplorerBinding::COMMAND_BINDING,
                    FileFindBinding::COMMAND_BINDING,
                    FileFindInFilesBinding::COMMAND_BINDING,
                    FilePanelNextBinding::COMMAND_BINDING,
                    FilePanelPreviousBinding::COMMAND_BINDING,
                    FilePanelChooseBinding::COMMAND_BINDING,
                    FilePanelDismissBinding::COMMAND_BINDING,
                ],
            },
            CommandMessagePlugin {
                registrations: &[OpenStatusPickerRequest::COMMAND_MESSAGE],
            },
        ))
        .add_message::<CommandBarOpenRequest>()
        .add_message::<FileStatusPicked>()
        .add_message::<OpenStatusPickerRequest>()
        .add_systems(Update, open_bound_status_picker.in_set(DomainSet::Domain))
        .add_systems(Update, apply_status_picks)
        .add_observer(toggle_explorer)
        .add_observer(reveal_in_explorer)
        .add_observer(open_find)
        .add_observer(open_find_in_files)
        .add_observer(move_panel_next)
        .add_observer(move_panel_previous)
        .add_observer(choose_panel_item)
        .add_observer(dismiss_panel)
        .add_observer(open_status_picker)
        .add_observer(pick_status);
    }
}

#[vmux_manifest::command::command]
struct FileToggleExplorerBinding;

#[vmux_manifest::command::command]
struct FileRevealInExplorerBinding;

#[vmux_manifest::command::command]
struct FileFindBinding;

#[vmux_manifest::command::command]
struct FileFindInFilesBinding;

#[vmux_manifest::command::command]
struct FilePanelNextBinding;

#[vmux_manifest::command::command]
struct FilePanelPreviousBinding;

#[vmux_manifest::command::command]
struct FilePanelChooseBinding;

#[vmux_manifest::command::command]
struct FilePanelDismissBinding;

#[vmux_manifest::command::command(
    EditorPicker::ENCODING => Self(CommandBarPicker::new(EditorPicker::ENCODING)),
    EditorPicker::ENCODING_REOPEN => Self(CommandBarPicker::new(EditorPicker::ENCODING_REOPEN)),
    EditorPicker::ENCODING_SAVE => Self(CommandBarPicker::new(EditorPicker::ENCODING_SAVE)),
    EditorPicker::GOTO_LINE => Self(CommandBarPicker::new(EditorPicker::GOTO_LINE)),
    EditorPicker::INDENT => Self(CommandBarPicker::new(EditorPicker::INDENT)),
    EditorPicker::LINE_ENDING => Self(CommandBarPicker::new(EditorPicker::LINE_ENDING)),
)]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
struct OpenStatusPickerRequest(CommandBarPicker);

#[derive(Message, Clone)]
struct FileStatusPicked {
    stack: Option<Entity>,
    pick: CommandBarPick,
}

fn open_bound_status_picker(
    mut requests: PopulatedMessageReader<OpenStatusPickerRequest>,
    locales: Query<&ResolvedLocale>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    if let Some(request) = requests.read().last() {
        let locale = locales
            .iter()
            .next()
            .map(|locale| locale.0.clone())
            .unwrap_or_else(Locale::preferred);
        open.write(CommandBarOpenRequest::from(EditorPicks {
            picker: request.0.clone(),
            locale: &locale,
        }));
    }
}

fn toggle_explorer(
    trigger: On<CommandDispatch>,
    keys: Query<(), With<FileToggleExplorerBinding>>,
    mut commands: Commands,
) {
    if !keys.contains(trigger.event().command) {
        return;
    }
    commands.trigger(ExplorerToggleRequest {
        entity: trigger.event().invocation.caller,
    });
}

fn reveal_in_explorer(
    trigger: On<CommandDispatch>,
    keys: Query<(), With<FileRevealInExplorerBinding>>,
    mut commands: Commands,
) {
    if !keys.contains(trigger.event().command) {
        return;
    }
    commands.trigger(ExplorerRevealRequest {
        entity: trigger.event().invocation.caller,
    });
}

fn open_find(
    trigger: On<CommandDispatch>,
    keys: Query<(), With<FileFindBinding>>,
    mut commands: Commands,
) {
    if !keys.contains(trigger.event().command) {
        return;
    }
    commands.trigger(FileFindOpenRequest {
        entity: trigger.event().invocation.caller,
        forward: true,
    });
}

fn open_find_in_files(
    trigger: On<CommandDispatch>,
    keys: Query<(), With<FileFindInFilesBinding>>,
    mut commands: Commands,
) {
    if !keys.contains(trigger.event().command) {
        return;
    }
    commands.trigger(ExplorerFindInFilesRequest {
        entity: trigger.event().invocation.caller,
    });
}

fn move_panel_next(
    trigger: On<CommandDispatch>,
    keys: Query<(), With<FilePanelNextBinding>>,
    mut commands: Commands,
) {
    if !keys.contains(trigger.event().command) {
        return;
    }
    commands.trigger(FilePanelNextRequest {
        entity: trigger.event().invocation.caller,
    });
}

fn move_panel_previous(
    trigger: On<CommandDispatch>,
    keys: Query<(), With<FilePanelPreviousBinding>>,
    mut commands: Commands,
) {
    if !keys.contains(trigger.event().command) {
        return;
    }
    commands.trigger(FilePanelPreviousRequest {
        entity: trigger.event().invocation.caller,
    });
}

fn choose_panel_item(
    trigger: On<CommandDispatch>,
    keys: Query<(), With<FilePanelChooseBinding>>,
    mut commands: Commands,
) {
    if !keys.contains(trigger.event().command) {
        return;
    }
    commands.trigger(FilePanelChooseRequest {
        entity: trigger.event().invocation.caller,
        index: None,
    });
}

fn dismiss_panel(
    trigger: On<CommandDispatch>,
    keys: Query<(), With<FilePanelDismissBinding>>,
    mut commands: Commands,
) {
    if !keys.contains(trigger.event().command) {
        return;
    }
    commands.trigger(FilePanelDismissRequest {
        entity: trigger.event().invocation.caller,
    });
}

fn open_status_picker(
    trigger: On<UiEvent<FileStatusPickerOpen>>,
    views: Query<(), With<FileView>>,
    locales: Query<&ResolvedLocale>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    if !views.contains(trigger.event_target()) {
        return;
    }
    let picker = &trigger.event().payload.picker;
    if !bool::from(EditorPickerId(&picker.0)) {
        return;
    }
    let locale = locales
        .iter()
        .next()
        .map(|locale| locale.0.clone())
        .unwrap_or_else(Locale::preferred);
    open.write(CommandBarOpenRequest::from(EditorPicks {
        picker: picker.clone(),
        locale: &locale,
    }));
}

fn pick_status(
    trigger: On<UiEvent<PickRequest>>,
    focus: FocusedStack,
    locales: Query<&ResolvedLocale>,
    mut picked: MessageWriter<FileStatusPicked>,
    mut open: MessageWriter<CommandBarOpenRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    match &trigger.event().payload.pick {
        CommandBarPick::Picker(next) => {
            let locale = locales
                .iter()
                .next()
                .map(|locale| locale.0.clone())
                .unwrap_or_else(Locale::preferred);
            open.write(CommandBarOpenRequest::from(EditorPicks {
                picker: next.clone(),
                locale: &locale,
            }));
        }
        pick => {
            picked.write(FileStatusPicked {
                stack: focus.stack,
                pick: pick.clone(),
            });
        }
    }
    commands.trigger(CommandBarDismiss {
        webview,
        restore_keyboard: true,
    });
}

fn apply_status_picks(
    mut picked: PopulatedMessageReader<FileStatusPicked>,
    children: Query<&Children>,
    editors: Query<(), With<FileView>>,
    shapes: Query<EditReadOnly>,
    mut commands: Commands,
) {
    for message in picked.read() {
        let Some(stack) = message.stack else {
            continue;
        };
        let Ok(kids) = children.get(stack) else {
            continue;
        };
        let Some(entity) = kids.iter().find(|child| editors.contains(*child)) else {
            continue;
        };
        match &message.pick {
            CommandBarPick::Picker(_) => {}
            CommandBarPick::Typed { picker, value }
                if picker.as_str() == EditorPicker::GOTO_LINE =>
            {
                let digits = value
                    .split_once(':')
                    .map_or(value.trim(), |(line, _)| line.trim());
                let Ok(line) = digits.parse::<u32>() else {
                    continue;
                };
                commands.trigger(UiEvent {
                    page: entity,
                    payload: ExplorerGoto {
                        path: String::new(),
                        line: line.saturating_sub(1),
                    },
                });
            }
            CommandBarPick::Typed { picker, value } if picker.as_str() == EditorPicker::INDENT => {
                let Some((kind, width)) = value.split_once(':') else {
                    continue;
                };
                let Ok(width) = width.parse::<u16>() else {
                    continue;
                };
                let spaces = match kind {
                    "spaces" => true,
                    "tabs" => false,
                    _ => continue,
                };
                let Ok(edit) = shapes.get(entity) else {
                    continue;
                };
                let shape = BufferShape::from(&edit.core.buffer.rope);
                commands.trigger(UiEvent {
                    page: entity,
                    payload: FileShapeSet {
                        indent: FileIndent { spaces, width },
                        line_ending: shape.line_ending,
                    },
                });
            }
            CommandBarPick::Typed { picker, value }
                if picker.as_str() == EditorPicker::LINE_ENDING =>
            {
                let Ok(edit) = shapes.get(entity) else {
                    continue;
                };
                let shape = BufferShape::from(&edit.core.buffer.rope);
                let line_ending = match value.as_str() {
                    "crlf" => FileLineEnding::Crlf,
                    "lf" => FileLineEnding::Lf,
                    _ => continue,
                };
                commands.trigger(UiEvent {
                    page: entity,
                    payload: FileShapeSet {
                        indent: shape.indent,
                        line_ending,
                    },
                });
            }
            CommandBarPick::Typed { picker, value }
                if picker.as_str() == EditorPicker::ENCODING_REOPEN
                    || picker.as_str() == EditorPicker::ENCODING_SAVE =>
            {
                let Ok(encoding) = FileEncoding::try_from(value.as_str()) else {
                    continue;
                };
                if picker.as_str() == EditorPicker::ENCODING_SAVE {
                    commands.trigger(UiEvent {
                        page: entity,
                        payload: FileEncodingSaveRequest { encoding },
                    });
                } else {
                    commands.trigger(UiEvent {
                        page: entity,
                        payload: FileEncodingReopenRequest { encoding },
                    });
                }
            }
            CommandBarPick::Typed { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use vmux_manifest::command::{CommandInvocation, CommandRuntimePlugin};

    struct Echo {
        app: App,
        find: Arc<Mutex<Vec<Entity>>>,
        panel: Arc<Mutex<Vec<Entity>>>,
    }

    impl Echo {
        fn new() -> Self {
            let find = Arc::new(Mutex::new(Vec::new()));
            let panel = Arc::new(Mutex::new(Vec::new()));
            let find_sink = find.clone();
            let panel_sink = panel.clone();
            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                CommandRuntimePlugin,
            ))
            .add_plugins(KeyPlugin)
            .add_message::<FileStatusPicked>()
            .add_observer(move |trigger: On<FileFindOpenRequest>| {
                find_sink.lock().unwrap().push(trigger.event_target());
            })
            .add_observer(move |trigger: On<FilePanelChooseRequest>| {
                panel_sink.lock().unwrap().push(trigger.event_target());
            });
            Self { app, find, panel }
        }

        fn issue(&mut self, caller: Entity, id: &str) {
            self.app
                .world_mut()
                .resource_mut::<Messages<CommandInvocation>>()
                .write(CommandInvocation::from((caller, id)));
            self.app.update();
        }
    }

    #[test]
    fn a_panel_key_reaches_host_ecs_for_only_the_page_that_sent_it() {
        let mut echo = Echo::new();
        let pressed = echo.app.world_mut().spawn_empty().id();
        let other = echo.app.world_mut().spawn_empty().id();

        echo.issue(pressed, "file_panel_choose");

        assert_eq!(*echo.panel.lock().unwrap(), vec![pressed]);
        assert!(echo.find.lock().unwrap().is_empty());
        assert!(!echo.panel.lock().unwrap().contains(&other));
    }

    #[test]
    fn a_find_key_dispatches_a_targeted_ecs_request() {
        let mut echo = Echo::new();
        let pressed = echo.app.world_mut().spawn_empty().id();

        echo.issue(pressed, "file_find");

        assert_eq!(*echo.find.lock().unwrap(), vec![pressed]);
    }

    struct Picks {
        app: App,
        reopened: Arc<Mutex<Vec<(Entity, FileEncoding)>>>,
    }

    impl Picks {
        fn new() -> Self {
            let reopened = Arc::new(Mutex::new(Vec::new()));
            let sink = reopened.clone();
            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                CommandRuntimePlugin,
            ))
            .add_plugins(KeyPlugin)
            .add_message::<FileStatusPicked>()
            .add_observer(move |trigger: On<UiEvent<FileEncodingReopenRequest>>| {
                sink.lock()
                    .unwrap()
                    .push((trigger.event_target(), trigger.event().payload.encoding));
            });
            Self { app, reopened }
        }

        fn stack_with_editor(&mut self) -> (Entity, Entity) {
            let editor = self
                .app
                .world_mut()
                .spawn(FileView {
                    path: PathBuf::from("/tmp/a.txt"),
                })
                .id();
            let stack = self
                .app
                .world_mut()
                .spawn(children![])
                .add_child(editor)
                .id();
            (stack, editor)
        }

        fn submit(&mut self, stack: Option<Entity>, pick: CommandBarPick) {
            self.app
                .world_mut()
                .resource_mut::<Messages<FileStatusPicked>>()
                .write(FileStatusPicked { stack, pick });
            self.app.update();
        }
    }

    #[test]
    fn an_encoding_pick_reaches_the_editor_under_the_focused_stack() {
        let mut picks = Picks::new();
        let (stack, editor) = picks.stack_with_editor();

        picks.submit(
            Some(stack),
            CommandBarPick::Typed {
                picker: CommandBarPicker::new(EditorPicker::ENCODING_REOPEN),
                value: "Shift_JIS".to_string(),
            },
        );

        assert_eq!(
            *picks.reopened.lock().unwrap(),
            vec![(editor, FileEncoding::ShiftJis)],
            "the stack itself must not be asked to reopen"
        );
    }

    #[test]
    fn a_pick_with_no_focused_editor_asks_nothing_to_reopen() {
        let mut picks = Picks::new();
        let empty = picks.app.world_mut().spawn(children![]).id();

        for stack in [None, Some(empty)] {
            picks.submit(
                stack,
                CommandBarPick::Typed {
                    picker: CommandBarPicker::new(EditorPicker::ENCODING_REOPEN),
                    value: "Shift_JIS".to_string(),
                },
            );
        }

        assert!(picks.reopened.lock().unwrap().is_empty());
    }

    #[test]
    fn an_unknown_encoding_label_is_refused_rather_than_guessed() {
        let mut picks = Picks::new();
        let (stack, _) = picks.stack_with_editor();

        picks.submit(
            Some(stack),
            CommandBarPick::Typed {
                picker: CommandBarPicker::new(EditorPicker::ENCODING_REOPEN),
                value: "Klingon".to_string(),
            },
        );

        assert!(picks.reopened.lock().unwrap().is_empty());
    }
}
