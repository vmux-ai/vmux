use std::collections::HashSet;

use bevy_app::{App, AppExit, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, IntoScheduleConfigs, Message, MessageReader,
    MessageWriter, Name, Query, Single, With,
};
use bevy_ecs::schedule::ApplyDeferred;
use bevy_window::{
    CompositeAlphaMode, ExitCondition, MonitorSelection, PrimaryWindow, Window, WindowPlugin,
    WindowPosition, WindowResolution,
};
use vmux_ecs::{FilePath, ShutdownPlugin, ShutdownRequest};
use vmux_page::{
    AttachHostedPage, HostedPage, Page, PageAppearance, PageHostPlugin, PageRoot, PageStylesheet,
};

#[cfg(feature = "native")]
pub use backdrop::WindowBackdropPlugin;
pub use backdrop::{
    BackdropEnvConfig, BackdropOutcome, DetectedSystemAppearance, SurfaceRgb, SystemAppearance,
    WindowBackdropConfig, WindowBackdropState, WindowCornerStyle, WindowGlassStyle,
};
#[cfg(feature = "diagnostics")]
pub use diagnostics::{DiagnosticsConfig, DiagnosticsPlugin};
pub use display::DisplayRelocationPlugin;
pub use file_drop::{
    FileDragCancelled, FileDragDropped, FileDragHovered, FileDragOutCompleted,
    FileDragOutDispatched, FileDropPosition, PendingFileDragOut, StartFileDragOutRequest,
    WindowFileDropPlugin, WindowFileDropSet, WindowFileHoverState,
};
#[cfg(feature = "mobile")]
pub use mobile::{MobileConfig, MobilePlugin, MobileRuntime};
pub use persistence::{
    DisplayWorkArea, LoadWindowStatesRequest, PersistedWindowGeometry, RecordWindowGeometryRequest,
    SaveWindowStatesRequest, WindowGeometryClamp, WindowGeometryError, WindowPersistenceKey,
    WindowStateIoFailed, WindowStatePlugin, WindowStateSet, WindowStateStore, WindowStatesLoaded,
    WindowStatesSaved,
};
#[cfg(feature = "macos-glass")]
pub use platform::macos_glass;
#[cfg(feature = "shutdown-signal")]
pub use shutdown_signal::ShutdownSignalPlugin;
#[cfg(feature = "winit")]
pub use wake::ReactiveWakePlugin;
pub use wake::{ReactiveWakeMode, ReactiveWakePolicy, ReactiveWakeRequest};

#[cfg(all(feature = "native", feature = "menu-native"))]
use platform::{Host, WindowPlatform};

pub mod backdrop;
#[cfg(feature = "diagnostics")]
pub mod diagnostics;
#[cfg(feature = "dialog")]
pub mod dialog;
mod display;
pub mod file_drop;
#[cfg(feature = "mobile")]
pub mod mobile;
#[cfg(feature = "notify")]
pub mod notify;
pub mod persistence;
#[cfg(any(
    feature = "diagnostics",
    feature = "dialog",
    feature = "macos-glass",
    feature = "native",
    feature = "notify",
    feature = "relaunch",
    feature = "shutdown-signal",
    feature = "tray",
    test,
))]
mod platform;
#[cfg(feature = "relaunch")]
pub mod relaunch;
#[cfg(feature = "shutdown-signal")]
mod shutdown_signal;
#[cfg(feature = "tray")]
pub mod tray;
#[cfg(feature = "update")]
pub mod update;
mod wake;

#[derive(Component, Clone)]
pub struct DesktopConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub transparent: bool,
    pub ime_enabled: bool,
    pub exit_on_last_window_close: bool,
    pub startup_page: Option<&'static Page>,
    pub appearance: PageAppearance,
    pub stylesheet: Option<String>,
    pub asset_directory: Option<FilePath>,
    pub headless: bool,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            title: String::from("Vmux App"),
            width: 1280,
            height: 800,
            transparent: false,
            ime_enabled: true,
            exit_on_last_window_close: true,
            startup_page: None,
            appearance: PageAppearance::Dark,
            stylesheet: None,
            asset_directory: None,
            headless: false,
        }
    }
}

impl DesktopConfig {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Default::default()
        }
    }

    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    pub fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }

    pub fn exit_on_last_window_close(mut self, exit: bool) -> Self {
        self.exit_on_last_window_close = exit;
        self
    }

    pub fn page(mut self, page: &'static Page) -> Self {
        self.startup_page = Some(page);
        self
    }

    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.appearance = appearance;
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.stylesheet = Some(css.into());
        self
    }

    pub fn asset_directory(mut self, directory: impl Into<FilePath>) -> Self {
        self.asset_directory = Some(directory.into());
        self
    }

    pub fn headless(mut self) -> Self {
        self.headless = true;
        self
    }
}

pub struct WindowSpec<'a>(pub &'a DesktopConfig);

impl From<WindowSpec<'_>> for Window {
    fn from(spec: WindowSpec<'_>) -> Self {
        Self {
            title: spec.0.title.clone(),
            transparent: spec.0.transparent,
            composite_alpha_mode: if spec.0.transparent {
                CompositeAlphaMode::PostMultiplied
            } else {
                CompositeAlphaMode::Auto
            },
            decorations: true,
            resizable: true,
            ime_enabled: spec.0.ime_enabled,
            position: WindowPosition::Centered(MonitorSelection::Primary),
            resolution: WindowResolution::new(spec.0.width, spec.0.height),
            ..Default::default()
        }
    }
}

#[derive(Default)]
pub struct DesktopPlugin {
    config: DesktopConfig,
}

impl DesktopPlugin {
    pub fn new(config: DesktopConfig) -> Self {
        Self { config }
    }

    pub fn titled(title: impl Into<String>) -> Self {
        Self {
            config: DesktopConfig::new(title),
        }
    }

    pub fn headless(title: impl Into<String>) -> Self {
        Self {
            config: DesktopConfig::new(title).headless(),
        }
    }

    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.config = self.config.size(width, height);
        self
    }

    pub fn transparent(mut self, transparent: bool) -> Self {
        self.config = self.config.transparent(transparent);
        self
    }

    pub fn exit_on_last_window_close(mut self, exit: bool) -> Self {
        self.config = self.config.exit_on_last_window_close(exit);
        self
    }

    pub fn page(mut self, page: &'static Page) -> Self {
        self.config = self.config.page(page);
        self
    }

    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.config = self.config.appearance(appearance);
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.config = self.config.stylesheet(css);
        self
    }

    pub fn asset_directory(mut self, directory: impl Into<FilePath>) -> Self {
        self.config = self.config.asset_directory(directory);
        self
    }

    fn window_plugin(&self) -> WindowPlugin {
        WindowPlugin {
            primary_window: Some(Window::from(WindowSpec(&self.config))),
            close_when_requested: true,
            exit_condition: if self.config.exit_on_last_window_close {
                ExitCondition::OnAllClosed
            } else {
                ExitCondition::DontExit
            },
            ..Default::default()
        }
    }
}

impl Plugin for DesktopPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(self.window_plugin());
        #[cfg(feature = "native")]
        if !self.config.headless {
            app.add_plugins((
                ReactiveWakePlugin,
                bevy_input::InputPlugin,
                bevy_winit::WinitPlugin::default(),
                vmux_runner::WinitWakePlugin,
            ));
        }
        let page_host = if self.config.headless {
            PageHostPlugin::headless()
        } else {
            PageHostPlugin::default()
        };
        app.add_plugins((page_host, DisplayRelocationPlugin))
            .add_message::<OpenWindowRequest>()
            .add_message::<CloseWindowRequest>()
            .add_message::<HideAllWindowsRequest>()
            .add_message::<ShowAllWindowsRequest>()
            .add_systems(Startup, attach_startup_page)
            .add_systems(
                Update,
                (open, close, ApplyDeferred, check_exit, hide_all, show_all).chain(),
            );
        let existing_config = app
            .world_mut()
            .query_filtered::<Entity, With<DesktopConfig>>()
            .iter(app.world())
            .next();
        if let Some(entity) = existing_config {
            if let Some(mut config) = app.world_mut().get_mut::<DesktopConfig>(entity) {
                *config = self.config.clone();
            }
        } else {
            app.world_mut()
                .spawn((Name::new("Desktop config"), self.config.clone()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<ClosedWindowsThisFrame>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Closed windows this frame"),
                ClosedWindowsThisFrame::default(),
            ));
        }
        if let Some(page) = self.config.startup_page {
            page.register_contract(app);
        }
        #[cfg(all(feature = "native", feature = "menu-native"))]
        if !self.config.headless && Host::needs_native_menu_window() {
            app.add_systems(Update, attach_native_menu);
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<ShutdownPlugin>(),
            "DesktopPlugin requires ShutdownPlugin"
        );
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostWindow;

#[derive(Message, Clone)]
pub struct OpenWindowRequest {
    pub title: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub page: Option<&'static Page>,
}

impl OpenWindowRequest {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            width: None,
            height: None,
            page: None,
        }
    }

    pub fn with_page(mut self, page: &'static Page) -> Self {
        self.page = Some(page);
        self
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub struct CloseWindowRequest(pub Entity);

#[derive(Message, Clone, Copy, Debug)]
pub struct HideAllWindowsRequest;

#[derive(Message, Clone, Copy, Debug)]
pub struct ShowAllWindowsRequest;

fn attach_startup_page(
    config: Single<&DesktopConfig>,
    primary: Query<Entity, With<PrimaryWindow>>,
    mut commands: Commands,
) {
    let Ok(window) = primary.single() else {
        return;
    };
    commands.entity(window).insert(HostWindow);
    let Some(page) = config.startup_page else {
        return;
    };
    let mut page_entity = commands.spawn((
        HostedPage::new(page),
        PageRoot,
        config.appearance,
        ChildOf(window),
    ));
    if let Some(css) = &config.stylesheet {
        page_entity.insert(PageStylesheet(css.clone()));
    }
    if let Some(directory) = &config.asset_directory {
        page_entity.insert(directory.clone());
    }
    let page_id = page_entity.id();
    commands.queue(AttachHostedPage {
        entity: page_id,
        page,
    });
}

#[derive(Component, Default)]
struct ClosedWindowsThisFrame(bool);

fn open(
    mut requests: MessageReader<OpenWindowRequest>,
    config: Single<&DesktopConfig>,
    mut commands: Commands,
) {
    let config = *config;
    for request in requests.read() {
        let mut window = Window::from(WindowSpec(config));
        window.title.clone_from(&request.title);
        window.position = WindowPosition::Automatic;
        if request.width.is_some() || request.height.is_some() {
            let width = request.width.unwrap_or(config.width);
            let height = request.height.unwrap_or(config.height);
            window.resolution = WindowResolution::new(width, height);
        }
        let entity = commands.spawn((window, HostWindow)).id();
        if let Some(page) = request.page {
            let mut page_entity = commands.spawn((
                HostedPage::new(page),
                PageRoot,
                config.appearance,
                ChildOf(entity),
            ));
            if let Some(css) = &config.stylesheet {
                page_entity.insert(PageStylesheet(css.clone()));
            }
            if let Some(directory) = &config.asset_directory {
                page_entity.insert(directory.clone());
            }
            let page_id = page_entity.id();
            commands.queue(AttachHostedPage {
                entity: page_id,
                page,
            });
        }
    }
}

fn close(
    mut requests: MessageReader<CloseWindowRequest>,
    windows: Query<Entity, With<Window>>,
    mut closed_this_frame: Single<&mut ClosedWindowsThisFrame>,
    mut commands: Commands,
) {
    let mut targets = HashSet::new();
    for request in requests.read() {
        if windows.contains(request.0) && targets.insert(request.0) {
            commands.entity(request.0).despawn();
        }
    }
    if !targets.is_empty() {
        closed_this_frame.0 = true;
    }
}

fn check_exit(
    mut closed_this_frame: Single<&mut ClosedWindowsThisFrame>,
    windows: Query<Entity, With<Window>>,
    config: Single<&DesktopConfig>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    if !closed_this_frame.0 {
        return;
    }
    closed_this_frame.0 = false;
    if config.exit_on_last_window_close && windows.is_empty() {
        shutdown.write(ShutdownRequest {
            exit: AppExit::Success,
        });
    }
}

fn hide_all(mut requests: MessageReader<HideAllWindowsRequest>, mut windows: Query<&mut Window>) {
    if requests.read().count() == 0 {
        return;
    }
    for mut window in &mut windows {
        window.visible = false;
    }
}

fn show_all(mut requests: MessageReader<ShowAllWindowsRequest>, mut windows: Query<&mut Window>) {
    if requests.read().count() == 0 {
        return;
    }
    for mut window in &mut windows {
        window.visible = true;
    }
}

#[cfg(all(feature = "native", feature = "menu-native"))]
fn attach_native_menu(
    _main_thread: bevy_ecs::system::NonSendMarker,
    primary: Query<Entity, With<PrimaryWindow>>,
    bars: bevy_ecs::prelude::Populated<
        Entity,
        (
            With<vmux_menu::MenuBar>,
            bevy_ecs::prelude::Without<vmux_menu::NativeMenuWindow>,
        ),
    >,
    mut commands: Commands,
) {
    let Ok(window_entity) = primary.single() else {
        return;
    };
    let Some(hwnd) = Host::native_menu_window_handle(window_entity) else {
        return;
    };
    for bar in &bars {
        commands
            .entity(bar)
            .try_insert(vmux_menu::NativeMenuWindow(hwnd));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use dioxus::prelude::*;
    use vmux_ecs::UiIpcReady;
    use vmux_page::PageBounds;
    use vmux_test::{TestCorePlugins, TestDriver};

    #[component]
    fn DemoView() -> Element {
        rsx! { div { "demo" } }
    }

    static DEMO_PAGE: Page = Page::pane("app://demo/", DemoView).titled("Demo");

    #[test]
    fn startup_page_mounts_as_child_of_primary_window_with_bounds() {
        let mut app = App::new();
        app.add_plugins((
            TestCorePlugins,
            DesktopPlugin::new(
                DesktopConfig::new("Demo App")
                    .size(1024, 720)
                    .page(&DEMO_PAGE)
                    .headless(),
            ),
        ));
        app.update();

        let world = app.world_mut();
        let (page, bounds, parent) = world
            .query_filtered::<(Entity, &PageBounds, &ChildOf), With<UiIpcReady>>()
            .single(world)
            .unwrap();
        assert_eq!(bounds.width, 1024.0);
        assert_eq!(bounds.height, 720.0);
        assert!(world.get::<PrimaryWindow>(parent.parent()).is_some());
        assert!(world.get::<HostWindow>(parent.parent()).is_some());
        assert!(world.get::<HostedPage>(page).is_some());
    }

    #[test]
    fn open_close_and_hide_window_requests_manage_windows() {
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, DesktopPlugin::headless("Main")));
        app.update();

        app.world_mut()
            .write_message(OpenWindowRequest::new("Secondary").with_page(&DEMO_PAGE));
        TestDriver(&mut app).update_n(2);

        let world = app.world_mut();
        assert_eq!(world.query::<&Window>().iter(world).count(), 2);
        assert_eq!(world.query::<&HostedPage>().iter(world).count(), 1);

        app.world_mut().write_message(HideAllWindowsRequest);
        app.update();
        let world = app.world_mut();
        assert!(world.query::<&Window>().iter(world).all(|w| !w.visible));

        app.world_mut().write_message(ShowAllWindowsRequest);
        app.update();
        let world = app.world_mut();
        assert!(world.query::<&Window>().iter(world).all(|w| w.visible));

        let primary = world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)
            .unwrap();
        app.world_mut().write_message(CloseWindowRequest(primary));
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&Window>().iter(world).count(), 1);
    }

    #[test]
    fn open_applies_optional_dimensions_independently() {
        let mut app = App::new();
        app.add_plugins((
            TestCorePlugins,
            DesktopPlugin::new(DesktopConfig::new("Main").size(1280, 800).headless()),
        ));
        app.update();

        app.world_mut().write_message(OpenWindowRequest {
            title: "Narrow".into(),
            width: Some(640),
            height: None,
            page: None,
        });
        app.world_mut().write_message(OpenWindowRequest {
            title: "Tall".into(),
            width: None,
            height: Some(900),
            page: None,
        });
        app.update();

        let world = app.world_mut();
        let mut sizes: Vec<(String, u32, u32)> = world
            .query::<&Window>()
            .iter(world)
            .map(|w| {
                (
                    w.title.clone(),
                    w.resolution.physical_width(),
                    w.resolution.physical_height(),
                )
            })
            .collect();
        sizes.sort();
        assert!(sizes.contains(&("Narrow".into(), 640, 800)));
        assert!(sizes.contains(&("Tall".into(), 1280, 900)));
    }

    #[test]
    fn duplicate_close_and_simultaneous_open_do_not_exit_prematurely() {
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, DesktopPlugin::headless("First")));
        app.update();

        let first = app
            .world_mut()
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(app.world())
            .unwrap();
        app.world_mut()
            .write_message(OpenWindowRequest::new("Second"));
        app.world_mut().write_message(CloseWindowRequest(first));
        app.update();

        assert_eq!(
            app.world_mut().query::<&Window>().iter(app.world()).count(),
            1
        );
        assert!(app.world().resource::<Messages<AppExit>>().is_empty());

        app.world_mut()
            .write_message(OpenWindowRequest::new("Third"));
        app.update();
        let remaining: Vec<Entity> = app
            .world_mut()
            .query_filtered::<Entity, With<Window>>()
            .iter(app.world())
            .collect();
        assert_eq!(remaining.len(), 2);

        app.world_mut()
            .write_message(CloseWindowRequest(remaining[0]));
        app.world_mut()
            .write_message(CloseWindowRequest(remaining[0]));
        app.update();

        assert_eq!(
            app.world_mut().query::<&Window>().iter(app.world()).count(),
            1
        );
        assert!(app.world().resource::<Messages<AppExit>>().is_empty());

        app.world_mut()
            .write_message(CloseWindowRequest(remaining[1]));
        app.update();
        assert_eq!(
            app.world_mut().query::<&Window>().iter(app.world()).count(),
            0
        );
        assert!(!app.world().resource::<Messages<AppExit>>().is_empty());
    }

    #[cfg(feature = "native")]
    #[test]
    fn window_host_never_uses_continuous_update_mode() {
        let policy = ReactiveWakePolicy::default();
        for settings in [
            bevy_winit::WinitSettings::from(ReactiveWakeRequest {
                policy,
                mode: ReactiveWakeMode::FOREGROUND,
            }),
            bevy_winit::WinitSettings::from(ReactiveWakeRequest {
                policy,
                mode: ReactiveWakeMode::Foreground {
                    live_resize: true,
                    pointer_inside_windowed_page: false,
                },
            }),
            bevy_winit::WinitSettings::from(ReactiveWakeRequest {
                policy,
                mode: ReactiveWakeMode::Foreground {
                    live_resize: false,
                    pointer_inside_windowed_page: true,
                },
            }),
            bevy_winit::WinitSettings::from(ReactiveWakeRequest {
                policy,
                mode: ReactiveWakeMode::Hidden,
            }),
        ] {
            assert!(matches!(
                settings.focused_mode,
                bevy_winit::UpdateMode::Reactive { .. }
            ));
            assert!(matches!(
                settings.unfocused_mode,
                bevy_winit::UpdateMode::Reactive { .. }
            ));
        }
    }
}
