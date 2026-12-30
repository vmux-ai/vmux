use std::future::ready;

use crate::motion::Motion;
use crate::transport::{DismissWatch, HostBinding};
use dioxus::core::Task;
use dioxus::prelude::*;

#[derive(Clone, Copy)]
pub enum Surface {
    Context,
    Dropdown,
    Select,
}

impl Surface {
    pub const ENTER: &str = "animate-[vmux-popup-in_var(--vmux-motion-ms)_ease-out_forwards] motion-reduce:animate-none";
    pub const SELECT: &str = "data-[state=closed]:pointer-events-none data-[state=closed]:opacity-0 data-[state=open]:pointer-events-auto data-[state=open]:opacity-100 data-[state=open]:animate-[vmux-popup-in_var(--vmux-motion-ms)_ease-out_forwards] motion-reduce:animate-none";

    const RUNTIME: &str = include_str!("popup_presentation.js");
}

impl From<Surface> for &'static str {
    fn from(surface: Surface) -> Self {
        match surface {
            Surface::Context => "context",
            Surface::Dropdown => "dropdown",
            Surface::Select => "select",
        }
    }
}

pub struct SurfaceStyle;

impl From<SurfaceStyle> for String {
    fn from(_: SurfaceStyle) -> Self {
        format!("--vmux-motion-ms:{}ms;", Motion::CONTENT_MS)
    }
}

pub struct SurfaceRuntime;

impl From<SurfaceRuntime> for String {
    fn from(_: SurfaceRuntime) -> Self {
        Surface::RUNTIME.replace("__VMUX_POPUP_EXIT_MS__", &Motion::FEEDBACK_MS.to_string())
    }
}

pub enum Dismissal {}

impl Dismissal {
    pub fn use_listener(open: bool, on_dismiss: EventHandler<()>) {
        let mut task = use_signal(|| None::<Task>);
        let dismiss = use_callback(move |()| on_dismiss.call(()));
        use_effect(use_reactive!(|open| {
            if let Some(task) = task.write().take() {
                task.cancel();
            }
            if !open {
                return;
            }
            task.set(Some(spawn(async move {
                loop {
                    let answer = HostBinding::current()
                        .and_then(|binding| {
                            binding
                                .0
                                .watch_dismiss
                                .as_ref()
                                .map(|handler| handler(DismissWatch::Window))
                        })
                        .unwrap_or_else(|| Box::pin(ready(false)));
                    if !answer.await {
                        break;
                    }
                    dismiss.call(());
                }
            })));
        }));
        use_drop(move || {
            if let Some(task) = task.write().take() {
                task.cancel();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    struct PopupProbe;

    impl PopupProbe {
        fn verify(script: &str, source: &str) {
            let mut child = Command::new("node")
                .args(["-e", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("Node is required for the popup runtime test");
            child
                .stdin
                .take()
                .unwrap()
                .write_all(source.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        fn verify_state() {
            Self::verify(
                include_str!("popup_state_test.js"),
                &String::from(SurfaceRuntime),
            );
        }
    }

    #[test]
    fn native_popup_close_updates_the_trigger_before_the_host_round_trip() {
        PopupProbe::verify_state();
    }
}
