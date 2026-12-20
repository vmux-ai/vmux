use bevy::prelude::*;
use bevy::window::WindowCloseRequested;
#[cfg(target_os = "macos")]
use vmux_browser::HostFocusIntent;
use vmux_browser::OpenRequest;
#[cfg(target_os = "macos")]
use vmux_command::ReadCommandRequests;
use vmux_command::{
    CommandDefinition, CommandInvocation, DispatchCommandInvocations, WriteCommandRequests,
};
#[cfg(target_os = "macos")]
use vmux_ecs::page::BindsEditingChords;
use vmux_ecs::team::User;
use vmux_layout::stack::CloseRequest;
use vmux_layout::tab::TabClosed;
use vmux_menu::{Entry, MenuPlugin, MenuSet, MenuWake, NativeMenuPlugin, Selection};
use vmux_runner::WinitWake;
use vmux_ui::i18n::Locale;

use entries::OsMenuEntriesPlugin;
#[cfg(target_os = "macos")]
use macos::EditMenuHandles;

mod entries;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(test)]
mod tests;

pub struct OsMenuPlugin;

impl Plugin for OsMenuPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<MenuPlugin>() {
            app.add_plugins(MenuPlugin);
        }
        if !app.is_plugin_added::<NativeMenuPlugin>() {
            app.add_plugins(NativeMenuPlugin);
        }
        app.add_plugins(OsMenuEntriesPlugin)
            .add_systems(PreStartup, spawn_state)
            .add_systems(PreUpdate, sync_wake)
            .add_message::<WindowCloseRequested>()
            .add_message::<crate::runtime::HideAllWindowsRequest>()
            .add_message::<crate::window::CloseVmuxWindow>()
            .add_message::<CloseRequest>()
            .add_message::<OpenRequest>()
            .add_observer(remember_tab_close)
            .configure_sets(
                Update,
                (MenuSet::Forward, MenuSet::Dispatch, MenuSet::Cleanup)
                    .chain()
                    .in_set(WriteCommandRequests),
            )
            .add_systems(
                Update,
                (
                    remember_stack_close_commands.after(DispatchCommandInvocations),
                    remember_page_open.after(DispatchCommandInvocations),
                    hide_window_on_close_request
                        .in_set(crate::window::CloseWindowSet)
                        .after(remember_selection)
                        .after(remember_stack_close_commands)
                        .after(remember_page_open),
                    sync_close_item.after(hide_window_on_close_request),
                ),
            )
            .add_systems(
                Update,
                (
                    remember_selection,
                    dispatch_command_selection,
                    hide_windows_from_selection,
                )
                    .in_set(MenuSet::Dispatch),
            );
        #[cfg(feature = "tray")]
        app.add_message::<crate::runtime::QuitRequest>()
            .add_systems(Update, quit_app_from_selection.in_set(MenuSet::Dispatch));
        #[cfg(target_os = "macos")]
        app.init_non_send::<EditMenuHandles>()
            .init_resource::<EditMenuEnabled>()
            .add_systems(Update, sync_edit_items.after(ReadCommandRequests));
        #[cfg(target_os = "windows")]
        app.add_systems(Update, attach_windows_menu_bar);
    }
}

#[cfg(target_os = "windows")]
fn attach_windows_menu_bar(
    _main_thread: bevy::ecs::system::NonSendMarker,
    primary: Query<Entity, With<bevy::window::PrimaryWindow>>,
    bars: Query<
        Entity,
        (
            With<vmux_menu::MenuBar>,
            Without<vmux_menu::NativeMenuWindow>,
        ),
    >,
    mut commands: Commands,
) {
    if bars.is_empty() {
        return;
    }
    let Ok(window_entity) = primary.single() else {
        return;
    };
    let hwnd = bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
        let window = windows.get_window(window_entity)?;
        let handle = raw_window_handle::HasWindowHandle::window_handle(&**window).ok()?;
        match handle.as_raw() {
            raw_window_handle::RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        }
    });
    let Some(hwnd) = hwnd else {
        return;
    };
    for bar in &bars {
        commands
            .entity(bar)
            .try_insert(vmux_menu::NativeMenuWindow(hwnd));
    }
}

#[derive(Component)]
struct OsMenuState {
    locale: Locale,
    last_menu_command_at: Option<std::time::Instant>,
    last_stack_close_at: Option<std::time::Instant>,
    last_tab_close_at: Option<std::time::Instant>,
    last_hosted_page_open_at: Option<std::time::Instant>,
    close_item_enabled: bool,
}

impl Default for OsMenuState {
    fn default() -> Self {
        Self {
            locale: Locale::preferred(),
            last_menu_command_at: None,
            last_stack_close_at: None,
            last_tab_close_at: None,
            last_hosted_page_open_at: None,
            close_item_enabled: true,
        }
    }
}

impl OsMenuState {
    const WINDOW_CLOSE_SUPPRESSION: std::time::Duration = std::time::Duration::from_millis(300);
    const HOSTED_PAGE_OPEN_SUPPRESSION: std::time::Duration =
        std::time::Duration::from_millis(1500);
}

#[derive(Component)]
struct HideWindowsMenuEntry;

#[cfg(feature = "tray")]
#[derive(Component)]
struct QuitAppMenuEntry;

#[derive(Component)]
struct CommandMenuEntry(Entity);

fn spawn_state(mut commands: Commands) {
    commands.spawn((Name::new("OS menu runtime"), OsMenuState::default()));
}

fn sync_wake(
    job_wake: Option<Res<vmux_ecs::JobWake>>,
    proxy: Option<Res<bevy::winit::EventLoopProxyWrapper>>,
    menu_wake: Option<Res<MenuWake>>,
    mut commands: Commands,
) {
    let waker = if let Some(job_wake) = job_wake {
        Some(job_wake.0.clone())
    } else {
        WinitWake::optional_waker(proxy.as_deref().map(|proxy| (**proxy).clone()))
    };
    let Some(waker) = waker else {
        return;
    };
    if menu_wake
        .as_ref()
        .is_some_and(|current| current.0.will_wake(&waker))
    {
        return;
    }
    commands.insert_resource(MenuWake(waker));
}

#[cfg(target_os = "macos")]
#[derive(Resource, Default)]
struct EditMenuEnabled(Option<bool>);

#[cfg(target_os = "macos")]
fn sync_edit_items(
    mut handles: NonSendMut<EditMenuHandles>,
    mut last_enabled: ResMut<EditMenuEnabled>,
    intent: Query<&HostFocusIntent>,
    chord_panes: Query<(), With<BindsEditingChords>>,
) {
    let Ok(intent) = intent.single() else {
        return;
    };
    let current = EditMenuHandles::current_main_menu();
    let same_menu = handles.main_menu.as_deref().map(std::ptr::from_ref)
        == current.as_deref().map(std::ptr::from_ref);
    let refreshed = if !same_menu || handles.items.is_empty() {
        handles.main_menu = current;
        handles.items = handles
            .main_menu
            .as_deref()
            .map(EditMenuHandles::collect)
            .unwrap_or_default();
        last_enabled.0 = None;
        !handles.items.is_empty()
    } else {
        false
    };
    if handles.items.is_empty() {
        return;
    }
    let binds_chords = vmux_browser::HostFocusIntentOps(intent)
        .hosted_pane_entity()
        .is_some_and(|pane| chord_panes.contains(pane));
    let enabled = EditMenuHandles::items_enabled(*intent, binds_chords);
    if !refreshed && last_enabled.0 == Some(enabled) {
        return;
    }
    last_enabled.0 = Some(enabled);
    for item in &handles.items {
        item.setEnabled(enabled);
    }
}

fn sync_close_item(
    windows: Query<&Window, Without<vmux_ecs::TuiWindow>>,
    mut state: Single<&mut OsMenuState>,
    mut close_entries: Query<&mut Entry, With<HideWindowsMenuEntry>>,
) {
    let any_visible = windows.iter().any(|w| w.visible);
    if state.close_item_enabled == any_visible {
        return;
    }
    state.close_item_enabled = any_visible;
    for mut entry in &mut close_entries {
        entry.enabled = any_visible;
    }
}

fn remember_selection(
    mut selections: MessageReader<Selection>,
    mut state: Single<&mut OsMenuState>,
) {
    if selections.read().next().is_some() {
        state.last_menu_command_at = Some(std::time::Instant::now());
    }
}

fn dispatch_command_selection(
    mut selections: MessageReader<Selection>,
    command_entries: Query<&CommandMenuEntry>,
    definitions: Query<&CommandDefinition>,
    users: Query<Entity, With<User>>,
    mut invocations: MessageWriter<CommandInvocation>,
) {
    let caller = users.iter().next().unwrap_or(Entity::PLACEHOLDER);
    for selection in selections.read() {
        let target = command_entries
            .get(selection.0)
            .map(|entry| entry.0)
            .unwrap_or(selection.0);
        let Ok(definition) = definitions.get(target) else {
            continue;
        };
        invocations.write(CommandInvocation::new(caller, definition.id.clone()));
    }
}

fn hide_windows_from_selection(
    mut selections: MessageReader<Selection>,
    menu_items: Query<(), With<HideWindowsMenuEntry>>,
    mut hide_windows: MessageWriter<crate::runtime::HideAllWindowsRequest>,
) {
    for selection in selections.read() {
        if menu_items.contains(selection.0) {
            hide_windows.write(crate::runtime::HideAllWindowsRequest);
        }
    }
}

#[cfg(feature = "tray")]
fn quit_app_from_selection(
    mut selections: MessageReader<Selection>,
    menu_items: Query<(), With<QuitAppMenuEntry>>,
    mut quit_requests: MessageWriter<crate::runtime::QuitRequest>,
) {
    for selection in selections.read() {
        if menu_items.contains(selection.0) {
            quit_requests.write(crate::runtime::QuitRequest);
        }
    }
}

fn remember_stack_close_commands(
    mut reader: MessageReader<CloseRequest>,
    mut state: Single<&mut OsMenuState>,
) {
    for _ in reader.read() {
        state.last_stack_close_at = Some(std::time::Instant::now());
    }
}

fn remember_tab_close(_trigger: On<TabClosed>, mut state: Single<&mut OsMenuState>) {
    state.last_tab_close_at = Some(std::time::Instant::now());
}

fn remember_page_open(mut reader: MessageReader<OpenRequest>, mut state: Single<&mut OsMenuState>) {
    for request in reader.read() {
        if request
            .url
            .as_deref()
            .is_some_and(|url| url.starts_with("vmux://"))
        {
            state.last_hosted_page_open_at = Some(std::time::Instant::now());
        }
    }
}

fn hide_window_on_close_request(
    mut closed: MessageReader<WindowCloseRequested>,
    mut windows: Query<&mut Window, Without<vmux_ecs::TuiWindow>>,
    mut close_windows: MessageWriter<crate::window::CloseVmuxWindow>,
    mut hide_windows: MessageWriter<crate::runtime::HideAllWindowsRequest>,
    state: Single<&OsMenuState>,
) {
    let from_menu_key_equivalent = state
        .last_menu_command_at
        .is_some_and(|t| t.elapsed() < OsMenuState::WINDOW_CLOSE_SUPPRESSION);
    let from_tab_close = state
        .last_tab_close_at
        .is_some_and(|t| t.elapsed() < OsMenuState::WINDOW_CLOSE_SUPPRESSION);
    let from_stack_close = state
        .last_stack_close_at
        .is_some_and(|t| t.elapsed() < OsMenuState::WINDOW_CLOSE_SUPPRESSION);
    let from_hosted_page_open = state
        .last_hosted_page_open_at
        .is_some_and(|t| t.elapsed() < OsMenuState::HOSTED_PAGE_OPEN_SUPPRESSION);
    let window_count = windows.iter().count();
    for event in closed.read() {
        if from_menu_key_equivalent || from_stack_close || from_tab_close || from_hosted_page_open {
            info!(
                target: "vmux_desktop::window_close",
                window = ?event.window,
                from_menu_key_equivalent,
                from_stack_close,
                from_tab_close,
                from_hosted_page_open,
                "suppressed WindowCloseRequested"
            );
            continue;
        }
        if !windows.contains(event.window) {
            continue;
        }
        if window_count > 1 {
            close_windows.write(crate::window::CloseVmuxWindow(event.window));
            continue;
        }
        if let Ok(mut window) = windows.get_mut(event.window) {
            window.visible = false;
        }
        hide_windows.write(crate::runtime::HideAllWindowsRequest);
    }
}
