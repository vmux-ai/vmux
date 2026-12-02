use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::prelude::*;

fn main() {
    // Run a single-frame headless mobile shell projection using ECS + Dioxus SSR.
    App::new().add_plugins(MobileClientPlugin).run();
}

// Registers the mobile shell UI contract and renders the initial SSR frame.
struct MobileClientPlugin;

impl Plugin for MobileClientPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MinimalPlugins,
            UiPlugin::<MobileShellUiState, SelectMobileTab>::default(),
        ))
        .init_resource::<LastRenderedHtml>()
        .add_systems(Startup, spawn_mobile_screen)
        .add_observer(handle_tab_select)
        .add_systems(PostUpdate, render_mobile_ui.after(UiStateFlushSet));
    }
}

#[component]
fn MobileShellView(state: MobileShellUiState) -> Element {
    let heading = match state.active_tab {
        MobileTab::Home => "Home",
        MobileTab::Sessions => "Sessions",
        MobileTab::Settings => "Settings",
    };
    rsx! {
        section { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans flex flex-col justify-between",
            header { class: "flex items-center justify-between border-b border-zinc-800 bg-zinc-900 px-4 py-3",
                h1 { class: "text-lg font-semibold tracking-tight", "{heading}" }
                span { class: "text-xs font-mono text-zinc-400", "{state.connected_host}" }
            }
            main { class: "flex-1 p-4",
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 text-sm text-zinc-200",
                    match state.active_tab {
                        MobileTab::Home => rsx! { p { "Connected to {state.connected_host} ({state.session_count} live sessions)" } },
                        MobileTab::Sessions => rsx! { p { "Showing {state.session_count} active remote sessions" } },
                        MobileTab::Settings => rsx! { p { "Paired host: {state.connected_host}" } },
                    }
                }
            }
            nav { class: "grid grid-cols-3 border-t border-zinc-800 bg-zinc-900 py-3 text-center text-xs font-medium text-zinc-300",
                span { "Home" }
                span { "Sessions" }
                span { "Settings" }
            }
        }
    }
}

// Spawns the mobile surface entity and seeds its initial UI snapshot.
fn spawn_mobile_screen(mut writer: UiStateWriter<MobileShellUiState>, mut commands: Commands) {
    let screen = commands
        .spawn((
            MobileScreen,
            MobileModel {
                active_tab: MobileTab::Home,
                connected_host: String::from("workstation.local"),
                session_count: 3,
            },
            UiSurface::new(
                "mobile://shell/",
                "Mobile Shell",
                &[MobileShellUiState::PERMISSION, SelectMobileTab::PERMISSION],
            )
            .owning_subtree(),
        ))
        .id();
    writer.push(
        screen,
        MobileShellUiState {
            active_tab: MobileTab::Home,
            connected_host: String::from("workstation.local"),
            session_count: 3,
        },
    );
}

fn handle_tab_select(
    trigger: On<UiEvent<SelectMobileTab>>,
    mut screens: Query<&mut MobileModel>,
    mut writer: UiStateWriter<MobileShellUiState>,
) {
    let page = trigger.event().page;
    let Ok(mut model) = screens.get_mut(page) else {
        return;
    };
    model.active_tab = trigger.event().tab;
    writer.push(
        page,
        MobileShellUiState {
            active_tab: model.active_tab,
            connected_host: model.connected_host.clone(),
            session_count: model.session_count,
        },
    );
}

// Renders the current ECS model to HTML for inspection or native mobile webview embedding.
fn render_mobile_ui(
    screens: Query<&MobileModel, With<MobileScreen>>,
    mut rendered: ResMut<LastRenderedHtml>,
) {
    let Ok(model) = screens.single() else {
        return;
    };
    let state = MobileShellUiState {
        active_tab: model.active_tab,
        connected_host: model.connected_host.clone(),
        session_count: model.session_count,
    };
    rendered.0 = dioxus_ssr::render_element(rsx! {
        MobileShellView { state }
    });
    println!("{}", rendered.0);
}

#[contract(Copy, Default, Eq)]
enum MobileTab {
    #[default]
    Home,
    Sessions,
    Settings,
}

#[ui_state(Default, Eq)]
struct MobileShellUiState {
    active_tab: MobileTab,
    connected_host: String,
    session_count: u32,
}

#[ui_event(Eq)]
struct SelectMobileTab {
    tab: MobileTab,
}

#[derive(Component)]
struct MobileScreen;

#[derive(Component)]
struct MobileModel {
    active_tab: MobileTab,
    connected_host: String,
    session_count: u32,
}

#[derive(Resource, Default)]
struct LastRenderedHtml(String);
