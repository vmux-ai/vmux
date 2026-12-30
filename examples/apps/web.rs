use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use dioxus::prelude::{component, *};
use serde::Serialize;
use vmux_sdk::http::{Method, Responder, Response, ServerBound, StatusCode};
use vmux_sdk::prelude::*;

fn main() {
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
        RunnerPlugin::headless()
    } else {
        RunnerPlugin::default()
    };

    App::new()
        .insert_resource(HeadlessMode(headless))
        .init_resource::<WebCounter>()
        .add_plugins((
            ServerPlugins.set(runner),
            WebPlugin::bind(addr)
                .title("Vmux Web Client")
                .stylesheet(vmux_examples::STYLESHEET),
        ))
        .add_observer(handle_request)
        .add_systems(Update, log_or_exit_on_bind)
        .run();
}

fn handle_request(
    trigger: On<WebRequest>,
    mut counter: ResMut<WebCounter>,
    config: Single<&WebConfig>,
    mut responders: Query<&mut Responder>,
) {
    let request = trigger.event();
    let Ok(mut responder) = responders.get_mut(request.entity) else {
        return;
    };
    if responder.tx.is_none() {
        return;
    }
    let response = match (&request.method, request.path.as_str()) {
        (&Method::GET, "/") => {
            counter.requests += 1;
            Response::from(WebDocument::from((
                *config,
                rsx! { WebAppPage { count: counter.count, requests: counter.requests } },
            )))
        }
        (&Method::POST, "/inc") => {
            counter.count += 1;
            counter.requests += 1;
            Response::from(WebDocument::from((
                *config,
                rsx! { WebAppPage { count: counter.count, requests: counter.requests } },
            )))
        }
        (&Method::POST, "/dec") => {
            counter.count -= 1;
            counter.requests += 1;
            Response::from(WebDocument::from((
                *config,
                rsx! { WebAppPage { count: counter.count, requests: counter.requests } },
            )))
        }
        (&Method::GET, "/api/state") => {
            counter.requests += 1;
            serde_json::to_vec(&*counter)
                .map(|bytes| Response::from((StatusCode::OK, "application/json", bytes)))
                .unwrap_or_else(|error| {
                    Response::from((StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))
                })
        }
        _ => return,
    };
    if let Some(tx) = responder.tx.take() {
        let _ = tx.send(response);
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

fn log_or_exit_on_bind(
    servers: Query<&ServerBound, Added<ServerBound>>,
    headless: Res<HeadlessMode>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    for bound in &servers {
        println!("Vmux Web Client listening on http://{}", bound.0);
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
