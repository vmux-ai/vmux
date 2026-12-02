use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use serde::Serialize;
use vmux_app::http::HttpServerBound;
use vmux_app::prelude::*;

fn main() {
    // Bind an ephemeral port in headless smoke mode; serve on :3030 otherwise.
    let headless = std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some();
    let addr: SocketAddr = if headless {
        "127.0.0.1:0".parse().unwrap()
    } else {
        std::env::var("VMUX_WEB_ADDR")
            .unwrap_or_else(|_| "127.0.0.1:3030".to_string())
            .parse()
            .unwrap()
    };
    let runner = if headless {
        HeadlessRunnerPlugin::headless()
    } else {
        HeadlessRunnerPlugin::default()
    };

    // WebPagePlugin binds the HTTP server, wraps Dioxus SSR in an HTML5 shell with
    // Tailwind CSS, dispatches typed WebRequest events, and handles 404 fallbacks.
    App::new()
        .insert_resource(HeadlessMode(headless))
        .init_resource::<WebCounter>()
        .add_plugins((
            ServerPlugins.set(runner),
            WebPagePlugin::bind(addr)
                .title("Vmux Web Client")
                .stylesheet(vmux_examples::STYLESHEET),
        ))
        .add_observer(handle_request)
        .add_systems(Update, log_or_exit_on_bind)
        .run();
}

// Handles HTML page routes and JSON API endpoints directly from canonical ECS state.
fn handle_request(
    trigger: On<WebRequest>,
    mut counter: ResMut<WebCounter>,
    mut responder: WebResponder,
) {
    let request = trigger.event();
    if request.is_get("/") {
        counter.requests += 1;
        responder.page(
            request.entity,
            rsx! { WebAppPage { count: counter.count, requests: counter.requests } },
        );
    } else if request.is_post("/inc") {
        counter.count += 1;
        counter.requests += 1;
        responder.page(
            request.entity,
            rsx! { WebAppPage { count: counter.count, requests: counter.requests } },
        );
    } else if request.is_post("/dec") {
        counter.count -= 1;
        counter.requests += 1;
        responder.page(
            request.entity,
            rsx! { WebAppPage { count: counter.count, requests: counter.requests } },
        );
    } else if request.is_get("/api/state") {
        counter.requests += 1;
        responder.json(request.entity, &*counter);
    }
}

#[component]
fn WebAppPage(count: i64, requests: u64) -> Element {
    rsx! {
        main { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans flex items-center justify-center p-6",
            div { class: "w-full max-w-md rounded-xl border border-zinc-800 bg-zinc-900 p-6 space-y-4",
                h1 { class: "text-xl font-semibold tracking-tight", "Vmux Framework Web App" }
                div { class: "space-y-1 text-sm text-zinc-300",
                    p { "Canonical ECS count: {count}" }
                    p { class: "text-zinc-400", "Total HTTP requests served: {requests}" }
                }
                div { class: "flex gap-2 pt-2",
                    form { method: "post", action: "/inc",
                        button {
                            class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                            r#type: "submit",
                            "+1"
                        }
                    }
                    form { method: "post", action: "/dec",
                        button {
                            class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-4 py-2 text-sm font-medium text-zinc-100 cursor-pointer",
                            r#type: "submit",
                            "-1"
                        }
                    }
                }
            }
        }
    }
}

// Prints the bound URL interactively, or exits cleanly once bound in headless smoke mode.
fn log_or_exit_on_bind(
    servers: Query<&HttpServerBound, Added<HttpServerBound>>,
    headless: Res<HeadlessMode>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    for bound in &servers {
        println!("Vmux Web Client listening on http://{}", bound.addr());
        if headless.0 {
            shutdown.write(ShutdownRequest::new(AppExit::Success));
        }
    }
}

#[derive(Resource, Default, Serialize)]
struct WebCounter {
    count: i64,
    requests: u64,
}

#[derive(Resource, Clone, Copy)]
struct HeadlessMode(bool);
