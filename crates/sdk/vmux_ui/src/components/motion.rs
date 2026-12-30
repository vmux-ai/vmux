use crate::platform::Platform;
use crate::transport::HostEffect;
use dioxus::core::Task;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Presence {
    pub mounted: bool,
    pub state: &'static str,
}

pub fn use_presence(open: bool, exit_ms: u32) -> Presence {
    let mut mounted = use_signal(|| open);
    let mut exit_task = use_signal(|| None::<Task>);
    use_drop(move || {
        if let Some(task) = exit_task.write().take() {
            task.cancel();
        }
    });
    use_effect(use_reactive!(|(open, exit_ms)| {
        if let Some(task) = exit_task.write().take() {
            task.cancel();
        }
        if open {
            if !*mounted.peek() {
                mounted.set(true);
            }
        } else if *mounted.peek() {
            if exit_ms == 0 {
                mounted.set(false);
            } else {
                exit_task.set(Some(spawn(async move {
                    Platform::sleep(exit_ms).await;
                    mounted.set(false);
                })));
            }
        }
    }));
    Presence {
        mounted: open || mounted(),
        state: if open { "open" } else { "closed" },
    }
}

#[component]
pub fn ContentTransition(#[props(default)] class: String, children: Element) -> Element {
    let duration = crate::motion::Motion::CONTENT_MS;
    rsx! {
        div { class: "vmux-content-enter {class}", style: "--vmux-content-motion-ms:{duration}ms;", {children} }
    }
}

#[component]
pub fn Collapse(leaving: bool, #[props(default)] class: String, children: Element) -> Element {
    rsx! {
        Collapsible { expanded: !leaving, class, {children} }
    }
}

#[component]
pub fn Collapsible(
    expanded: bool,
    #[props(default)] class: String,
    #[props(default)] content_class: String,
    children: Element,
) -> Element {
    let duration = crate::motion::Motion::LAYOUT_MS;
    let state = if expanded {
        "grid-rows-[1fr] opacity-100"
    } else {
        "grid-rows-[0fr] opacity-0"
    };
    rsx! {
        div {
            style: "--vmux-motion-ms:{duration}ms;",
            class: "grid min-w-0 {state} transition-[grid-template-rows,opacity] duration-[var(--vmux-motion-ms)] ease-out motion-reduce:transition-none {class}",
            div { class: "min-h-0 min-w-0 overflow-hidden {content_class}", {children} }
        }
    }
}

pub struct Disclosure {
    duration_ms: u32,
}

impl Default for Disclosure {
    fn default() -> Self {
        Self {
            duration_ms: crate::motion::Motion::CONTENT_MS,
        }
    }
}

impl From<Disclosure> for String {
    fn from(disclosure: Disclosure) -> Self {
        Disclosure::RUNTIME.replace(
            "__VMUX_DISCLOSURE_MS__",
            &disclosure.duration_ms.to_string(),
        )
    }
}

impl Disclosure {
    const RUNTIME: &str = include_str!("disclosure.js");
}

impl From<Disclosure> for HostEffect {
    fn from(disclosure: Disclosure) -> Self {
        Self::RunScript {
            script: String::from(disclosure),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;
    use std::io::Write;
    use std::process::{Command, Stdio};

    struct Probe;

    impl Probe {
        fn run() {
            let mut child = Command::new("node")
                .args(["-e", include_str!("motion_disclosure_test.js")])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("Node is required for disclosure behavior tests");
            child
                .stdin
                .take()
                .unwrap()
                .write_all(String::from(Disclosure::default()).as_bytes())
                .unwrap();
            let result = child.wait_with_output().unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }

    #[test]
    fn disclosure_animates_both_directions_handles_reversal_and_respects_reduced_motion() {
        Probe::run();
    }

    #[component]
    fn PresenceProbe(open: bool) -> Element {
        let presence = use_presence(open, 150);
        if !presence.mounted {
            return rsx! {};
        }
        rsx! { div { "data-state": presence.state, "visible" } }
    }

    #[test]
    fn presence_mounts_when_open_and_stays_unmounted_when_initially_closed() {
        let mut closed_dom =
            VirtualDom::new_with_props(PresenceProbe, PresenceProbeProps { open: false });
        closed_dom.rebuild_in_place();
        assert!(!dioxus_ssr::render(&closed_dom).contains("visible"));

        let mut open_dom =
            VirtualDom::new_with_props(PresenceProbe, PresenceProbeProps { open: true });
        open_dom.rebuild_in_place();
        let html = dioxus_ssr::render(&open_dom);
        assert!(html.contains("data-state=\"open\""), "{html}");
        assert!(html.contains("visible"), "{html}");
    }
}
