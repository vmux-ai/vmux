use crate::url::SimulatorRoute;
use dioxus::prelude::*;
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

#[component]
pub(super) fn Waiting(route: Option<SimulatorRoute>, status: String, error: String) -> Element {
    let (phone_style, screen_style) = <(String, String)>::from(SimulatorFrame::default());
    let target = match route.as_ref().and_then(|route| {
        route
            .version
            .as_ref()
            .map(|version| (version, route.device_name.as_deref()))
    }) {
        Some((version, Some(device))) => translate_with(
            "simulator-waiting-device",
            &[
                ("device", TranslationValue::String(device)),
                ("version", TranslationValue::String(version.as_ref())),
            ],
        ),
        Some((version, None)) => translate_with(
            "simulator-waiting-version",
            &[("version", TranslationValue::String(version.as_ref()))],
        ),
        _ => translate("simulator-title"),
    };
    let failed = status == "errored";
    let progress = match status.as_str() {
        "booting" => 2,
        "connecting" => 3,
        "streaming" => 4,
        _ => 1,
    };
    let phase = if failed {
        translate("common-error")
    } else {
        translate("composer-status-starting")
    };
    rsx! {
        div { class: "relative flex h-full w-full items-center justify-center overflow-hidden bg-background p-8",
            div { class: "absolute left-5 top-5 z-20 flex max-w-[calc(100%-2.5rem)] items-center gap-2 rounded-full bg-foreground/[0.055] px-3 py-1.5 text-xs text-muted-foreground",
                span { class: if failed { "size-2 shrink-0 rounded-full bg-destructive" } else { "size-2 shrink-0 animate-pulse rounded-full bg-primary motion-reduce:animate-none" } }
                span { class: "truncate font-medium text-foreground", "{target}" }
                span { class: "shrink-0", "· {phase}" }
                if !failed {
                    span { class: "shrink-0 tabular-nums text-muted-foreground/75", "· {progress}/4" }
                }
            }
            if failed && !error.is_empty() {
                div {
                    class: "absolute bottom-5 left-1/2 z-20 max-w-[min(36rem,calc(100%-2.5rem))] -translate-x-1/2 truncate rounded-md bg-destructive/10 px-3 py-2 text-xs text-destructive",
                    title: "{error}",
                    "{error}"
                }
            }
            div {
                class: "relative bg-gradient-to-b from-zinc-700 via-zinc-950 to-black p-[7px] shadow-[0_28px_80px_rgba(0,0,0,0.65)] ring-1 ring-white/20",
                style: phone_style,
                div { class: "absolute -left-[3px] top-28 h-16 w-[3px] rounded-l bg-zinc-700" }
                div { class: "absolute -left-[3px] top-48 h-24 w-[3px] rounded-l bg-zinc-700" }
                div { class: "absolute -right-[3px] top-36 h-24 w-[3px] rounded-r bg-zinc-700" }
                div {
                    class: "relative overflow-hidden bg-zinc-950 ring-1 ring-foreground/10",
                    style: screen_style,
                    SimulatorScreenSkeleton { progress }
                }
            }
        }
    }
}

#[component]
pub(super) fn SimulatorScreenSkeleton(
    #[props(default)] id: String,
    #[props(default = 0)] progress: u8,
) -> Element {
    rsx! {
        div {
            id,
            class: "absolute inset-0 z-10 flex flex-col overflow-hidden bg-zinc-950 p-[5%]",
            role: "status",
            aria_label: translate("simulator-title"),
            div { class: "flex items-center justify-between",
                Skeleton { class: "h-2.5 w-[18%] rounded-full bg-white/[0.08]" }
                div { class: "flex gap-1.5",
                    Skeleton { class: "size-2.5 rounded-full bg-white/[0.08]" }
                    Skeleton { class: "h-2.5 w-5 rounded-full bg-white/[0.08]" }
                }
            }
            Skeleton { class: "mt-[8%] h-[5%] w-[44%] rounded-full bg-white/[0.07]" }
            Skeleton { class: "mt-[4%] h-[18%] w-full rounded-[8%] bg-white/[0.055]" }
            div { class: "mt-[5%] grid grid-cols-2 gap-[4%]",
                Skeleton { class: "aspect-square rounded-[10%] bg-white/[0.045]" }
                Skeleton { class: "aspect-square rounded-[10%] bg-white/[0.045]" }
            }
            Skeleton { class: "mt-[6%] h-[4%] w-[32%] rounded-full bg-white/[0.07]" }
            div { class: "mt-[4%] flex flex-col gap-3",
                Skeleton { class: "h-10 w-full rounded-xl bg-white/[0.045]" }
                Skeleton { class: "h-10 w-full rounded-xl bg-white/[0.045]" }
                Skeleton { class: "h-10 w-full rounded-xl bg-white/[0.045]" }
            }
            if progress > 0 {
                div { class: "mt-auto flex gap-1.5 pb-[2%]",
                    for step in 1..=4 {
                        div {
                            class: if step <= progress {
                                "h-1 flex-1 rounded-full bg-primary transition-colors"
                            } else {
                                "h-1 flex-1 rounded-full bg-white/[0.09] transition-colors"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SimulatorFrame {
    pub(super) width: u32,
    pub(super) height: u32,
}

impl Default for SimulatorFrame {
    fn default() -> Self {
        Self {
            width: 603,
            height: 1311,
        }
    }
}

impl From<SimulatorFrame> for (String, String) {
    fn from(frame: SimulatorFrame) -> Self {
        let ratio = f64::from(frame.width) / f64::from(frame.height.max(1));
        let phone = format!(
            "width:min({}px,calc((100vh - 5rem) * {ratio:.8}),calc(100vw - 5rem));border-radius:14.5% / 6.7%;",
            frame.width,
        );
        let screen = format!(
            "aspect-ratio:{} / {};border-radius:13% / 6%;",
            frame.width, frame.height,
        );
        (phone, screen)
    }
}
