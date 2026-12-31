#![allow(non_snake_case)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Wake, Waker};

use bevy_app::{App as BevyApp, Plugin, PreUpdate};
use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::name::Name;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::Commands;
use dioxus::mobile::launch::launch_virtual_dom;
use dioxus::mobile::tao::event::Event;
use dioxus::mobile::tao::window::Window;
use dioxus::mobile::{self, Config};
use dioxus::prelude::*;
#[cfg(target_os = "ios")]
use objc2_ui_kit::{UITraitCollection, UIUserInterfaceStyle};
use vmux_api::inspect::RuntimeKind;
use vmux_app::host::Product;
use vmux_ecs::JobWake;
use vmux_ecs::channel::{ChannelSet, ChannelWake};
use vmux_page::bridge::BridgePlugin;
use vmux_profile::RemoteAppPaths;
use vmux_profile::driver::logging::{PanicHook, PanicLogResolver, RollingLog, SubscriberInstalled};
use vmux_remote::client::{
    CloseTeam, DisconnectRequest, LeaveScreen, MobileAuthStage, MobileConnectionUiState,
    MobileHost, MobileScreenRoute, MobileSessionUiState, MountLease, OpenTeam, PairLinkChanged,
    PairRequest, RemoteClientDomainPlugin, RemoteClientIoPlugin, RestartSession, RuntimeHandle,
    ScanRequest,
};
use vmux_ui::back::{BackButton, PageBack};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::start_hero::{START_BACKDROP_CLASS, StartBackdrop, StartHero};
use vmux_ui::hooks::transport::HostBinding;
use vmux_ui::hooks::use_ui_state;
use vmux_ui::i18n::translate;

use crate::lifecycle::LifecycleGuard;
use crate::pair_card::PairCard;
use crate::qr_scanner::{MobileQrInstall, MobileQrPlugin};
use crate::transition::{MobileSheetInstall, MobileTransitionPlugin};

mod lifecycle;
mod pair_card;
mod platform;
mod qr;
mod qr_scanner;
mod transition;

const TAILWIND_CSS: Asset = asset!("/assets/tailwind.out.css");

fn main() {
    if let Ok(paths) = RemoteAppPaths::try_from(()) {
        let log = RollingLog {
            dir: paths.root.join("logs"),
            prefix: "vmux-mobile".to_string(),
            ..RollingLog::default()
        };
        let _ = SubscriberInstalled::from((&log, "info", true));
        let _ = PanicHook::from(PanicLogResolver(Box::new(|| {
            RemoteAppPaths::try_from(())
                .ok()
                .map(|paths| paths.root.join("logs").join("vmux-mobile-panic.log"))
        })));
    }
    BevyApp::new()
        .add_plugins((vmux_app::MobileAppPlugins, MobilePlugin))
        .run();
}

struct MobilePlugin;

impl Plugin for MobilePlugin {
    fn build(&self, app: &mut BevyApp) {
        app.world_mut().spawn((
            Name::new("Mobile runtime"),
            vmux_inspect::RuntimeIdentity::from(RuntimeKind::Mobile),
            vmux_inspect::MobileInspectOptIn { enabled: false },
        ));
        app.add_message::<InstallWindowWake>()
            .add_plugins((
                vmux_ecs::ErrorHandlerPlugin::default(),
                vmux_inspect::InspectProbePlugin,
                BridgePlugin,
                RemoteClientDomainPlugin,
                RemoteClientIoPlugin,
                MobileQrPlugin,
                MobileTransitionPlugin,
            ))
            .add_systems(PreUpdate, install_window_wake.before(ChannelSet::BindWake))
            .set_runner(|app| {
                #[cfg(target_os = "ios")]
                let background = {
                    let style =
                        unsafe { UITraitCollection::currentTraitCollection().userInterfaceStyle() };
                    if style == UIUserInterfaceStyle::Dark {
                        DARK_BACKGROUND
                    } else {
                        LIGHT_BACKGROUND
                    }
                };
                #[cfg(not(target_os = "ios"))]
                let background = LIGHT_BACKGROUND;
                let runtime = RuntimeHandle::from(app);
                let _lifecycle = LifecycleGuard::from(&runtime);
                let event_runtime = runtime.clone();
                let config = Config::new()
                    .with_background_color(background)
                    .with_custom_event_handler(move |event, _| match event {
                        Event::Opened { urls } => {
                            for url in urls {
                                if url.scheme() == "vmux" && url.host_str() == Some("pair") {
                                    let _ = RuntimeHandle::from((
                                        &event_runtime,
                                        PairRequest(url.to_string()),
                                    ));
                                }
                            }
                        }
                        Event::Resumed => {
                            let _ = RuntimeHandle::from((&event_runtime, RestartSession));
                        }
                        Event::MainEventsCleared => {
                            let () = (&event_runtime).into();
                        }
                        _ => {}
                    });
                let mut virtual_dom = VirtualDom::new(AppBody);
                virtual_dom.insert_any_root_context(Box::new(runtime));
                launch_virtual_dom(virtual_dom, config)
            });
    }
}

#[derive(Message, Clone)]
struct InstallWindowWake(Waker);

struct MobileWindowWake(Arc<Window>);

impl Wake for MobileWindowWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.request_redraw();
    }
}

fn install_window_wake(mut events: MessageReader<InstallWindowWake>, mut commands: Commands) {
    for event in events.read() {
        commands.insert_resource(JobWake(event.0.clone()));
        commands.insert_resource(ChannelWake(event.0.clone()));
    }
}

const LIGHT_BACKGROUND: (u8, u8, u8, u8) = (215, 215, 215, 255);
#[cfg(target_os = "ios")]
const DARK_BACKGROUND: (u8, u8, u8, u8) = (10, 10, 10, 255);

#[component]
fn AppBody() -> Element {
    let runtime = use_context::<RuntimeHandle>();
    use_hook({
        let runtime = runtime.clone();
        move || {
            let window = mobile::window();
            let waker = Waker::from(Arc::new(MobileWindowWake(window.window.clone())));
            let _ = RuntimeHandle::from((&runtime, InstallWindowWake(waker)));
            let _ = MobileSheetInstall::from((&runtime, &window));
            let _ = MobileQrInstall::from((&runtime, &window));
        }
    });
    let lease = use_hook({
        let runtime = runtime.clone();
        move || {
            let host = MobileHost::from(runtime);
            let binding = HostBinding::from(host.clone());
            let lease = MountLease::from(host);
            provide_context(binding);
            Rc::new(RefCell::new(Some(lease)))
        }
    });
    use_drop(move || {
        let _ = lease.borrow_mut().take();
    });
    let connection = use_ui_state::<MobileConnectionUiState>();
    let session = use_ui_state::<MobileSessionUiState>();
    let page_back_runtime = runtime.clone();
    use_context_provider(|| {
        PageBack(EventHandler::new(move |()| {
            let _ = RuntimeHandle::from((&page_back_runtime, LeaveScreen));
        }))
    });

    let connection_view = connection.state.read().clone();
    let session_view = session.state.read().clone();

    let content = match connection_view.auth {
        MobileAuthStage::Loading => rsx! {
            div { class: "flex h-dvh items-center justify-center bg-background text-foreground",
                div { class: "h-8 w-8 animate-spin rounded-full border-2 border-muted-foreground/30 border-t-foreground" }
            }
        },
        MobileAuthStage::Unpaired => {
            let value_runtime = runtime.clone();
            let pair_runtime = runtime.clone();
            let scan_runtime = runtime.clone();
            let pair_url = connection_view.pair_url.clone();
            rsx! {
                PairScreen {
                    value: connection_view.pair_url,
                    error: connection_view.error,
                    pairing: connection_view.pairing,
                    on_value: move |value| {
                        let _ = RuntimeHandle::from((&value_runtime, PairLinkChanged(value)));
                    },
                    on_pair: move |_| {
                        let _ = RuntimeHandle::from((&pair_runtime, PairRequest(pair_url.clone())));
                    },
                    on_scan: move |_| {
                        let _ = RuntimeHandle::from((&scan_runtime, ScanRequest));
                    },
                }
            }
        }
        MobileAuthStage::Paired => match session_view.route {
            MobileScreenRoute::Team => {
                let back_runtime = runtime.clone();
                rsx! {
                    TeamScreen {
                        on_back: move |_| {
                            let _ = RuntimeHandle::from((&back_runtime, CloseTeam));
                        },
                    }
                }
            }
            MobileScreenRoute::Session => rsx! {
                vmux_session::ui::Page {}
            },
            MobileScreenRoute::Start => {
                let team_runtime = runtime.clone();
                let disconnect_runtime = runtime.clone();
                rsx! {
                    StartScreen {
                        reachable: connection_view.reachable,
                        on_team: move |_| {
                            let _ = RuntimeHandle::from((&team_runtime, OpenTeam));
                        },
                        on_disconnect: move |_| {
                            let _ = RuntimeHandle::from((&disconnect_runtime, DisconnectRequest));
                        },
                    }
                }
            }
        },
    };
    rsx! {
        document::Title { {Product::NAME} }
        document::Meta { name: "viewport", content: "width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover" }
        document::Meta { name: "color-scheme", content: "light dark" }
        document::Stylesheet { href: TAILWIND_CSS }
        {content}
    }
}

#[component]
fn TeamScreen(on_back: EventHandler<()>) -> Element {
    use_context_provider(move || PageBack(on_back));
    rsx! {
        div { class: "flex h-dvh flex-col bg-background text-foreground",
            div { class: "flex items-center gap-1 border-b border-border px-2 py-1 pt-[env(safe-area-inset-top)]",
                BackButton {}
            }
            div { class: "min-h-0 flex-1", vmux_team::ui::Page {} }
        }
    }
}

#[component]
fn StartScreen(
    reachable: bool,
    on_team: EventHandler<()>,
    on_disconnect: EventHandler<()>,
) -> Element {
    let (dot, pill, label) = if reachable {
        (
            "h-1.5 w-1.5 rounded-full bg-success",
            "gap-1.5 rounded-full border border-success/20 bg-success/[0.08] px-2.5 py-1 text-[10px] font-medium text-success",
            translate("mobile-status-connected"),
        )
    } else {
        (
            "h-1.5 w-1.5 rounded-full bg-muted-foreground",
            "gap-1.5 rounded-full border border-border bg-muted px-2.5 py-1 text-[10px] font-medium text-muted-foreground",
            translate("mobile-status-reaching"),
        )
    };
    rsx! {
        div { class: "relative h-dvh bg-background",
            div { class: "flex h-full flex-col py-[calc(3rem+env(safe-area-inset-top))]",
                vmux_start::ui::Page {}
            }
            header { class: "pointer-events-none absolute inset-x-0 top-0 z-20 flex items-center gap-2 px-4 pb-3 pt-[calc(0.75rem+env(safe-area-inset-top))] sm:px-6",
                span { class: "text-sm font-semibold tracking-tight text-foreground", {Product::NAME} }
                Badge { class: "pointer-events-auto ml-auto {pill}",
                    span { class: "{dot}" }
                    {label}
                }
                button {
                    class: "pointer-events-auto ml-2 rounded-lg px-2 py-1 text-xs text-muted-foreground active:bg-accent",
                    r#type: "button",
                    onclick: move |_| on_team.call(()),
                    {translate("mobile-start-team")}
                }
                button {
                    class: "pointer-events-auto rounded-lg px-2 py-1 text-xs text-muted-foreground active:bg-accent",
                    r#type: "button",
                    onclick: move |_| on_disconnect.call(()),
                    {translate("mobile-pair-disconnect")}
                }
            }
        }
    }
}

#[component]
fn PairScreen(
    value: String,
    error: String,
    pairing: bool,
    on_value: EventHandler<String>,
    on_pair: EventHandler<()>,
    on_scan: EventHandler<()>,
) -> Element {
    rsx! {
        div {
            class: "relative isolate flex h-dvh min-h-0 flex-col overflow-hidden bg-background text-foreground {START_BACKDROP_CLASS}",
            StartBackdrop {}
            main { class: "min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 pb-[calc(2rem+env(safe-area-inset-bottom))] pt-[calc(3.5rem+env(safe-area-inset-top))] sm:px-6 md:pt-20",
                StartHero {
                    mark: rsx! {
                        div { class: "flex h-11 w-11 items-center justify-center rounded-2xl border border-border bg-gradient-to-br from-violet-500/80 to-cyan-400/80 text-sm font-bold text-white shadow-lg shadow-violet-950/40", "V" }
                    },
                    PairCard { value, error, pairing, on_value, on_pair, on_scan }
                }
            }
        }
    }
}
