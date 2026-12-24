use super::waiting::{SimulatorFrame, SimulatorScreenSkeleton};
use super::{CanvasStream, PointerSession, SimulatorKeyEvent};
use crate::event::{
    HardwareButton, SimulatorInputHardwareButtonRequest, SimulatorRecordToggleRequest,
    SimulatorSaveBaselineRequest, SimulatorSoftwareKeyboard, SimulatorToggleLogsRequest,
    SimulatorTouch, SimulatorVisualDiffRequest,
};
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use std::rc::Rc;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::platform::Platform;
use vmux_ui::script::PageScript;

#[component]
pub(super) fn Mirror(
    port: u16,
    capability: String,
    device_name: String,
    frame_width: u32,
    frame_height: u32,
    recording: bool,
    has_baseline: bool,
    diff_ratio_bps: Option<u32>,
    diff_status: String,
    logs_open: bool,
) -> Element {
    let mut press = use_signal(|| None::<PointerSession>);
    let mut image_size = use_signal(|| None::<(f64, f64)>);
    let mut home_progress = use_signal(|| 0.0f32);
    let mut surface = use_signal(|| None::<Rc<MountedData>>);
    let progress = home_progress();
    let scale = 1.0 - progress * 0.12;
    let offset = -progress * 18.0;
    let radius = progress * 28.0;
    let transition = if press().is_some_and(PointerSession::is_home) {
        "none"
    } else {
        "transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1), border-radius 180ms ease-out"
    };
    let image_style = format!(
        "transform:translateY({offset:.2}px) scale({scale:.4});border-radius:{radius:.2}px;transition:{transition};"
    );
    let frame = SimulatorFrame::new(frame_width, frame_height);
    let phone_style = frame.phone_style();
    let screen_style = frame.screen_style();
    let stream = CanvasStream::new(port, capability, frame_width, frame_height);
    let stream_start = stream.clone();
    let stream_stop = stream.clone();
    use_drop(move || {
        PageScript::run(stream_stop.stop_script());
    });
    rsx! {
        div {
            class: "relative flex h-full w-full items-center justify-center overflow-hidden bg-background p-8 outline-none",
            tabindex: 0,
            onmounted: move |event: Event<MountedData>| {
                let target = event.data();
                surface.set(Some(target.clone()));
                spawn(async move {
                    if let Err(error) = target.set_focus(true).await {
                        tracing::warn!("focusing the simulator failed: {error:?}");
                    }
                });
            },
            onpointerdown: move |_| {
                let Some(target) = surface.peek().clone() else {
                    return;
                };
                spawn(async move {
                    if let Err(error) = target.set_focus(true).await {
                        tracing::warn!("focusing the simulator failed: {error:?}");
                    }
                });
            },
            onkeydown: move |event| {
                let key_event = SimulatorKeyEvent::from(&event);
                if key_event.is_software_keyboard_shortcut() {
                    event.prevent_default();
                    let _ = send(&SimulatorSoftwareKeyboard);
                    return;
                }
                if key_event.send_clipboard() {
                    event.prevent_default();
                    return;
                }
                if !key_event.send_keystroke() {
                    return;
                }
                event.prevent_default();
            },
            onpointermove: move |event: Event<PointerData>| {
                let Some(current) = press() else {
                    return;
                };
                event.prevent_default();
                if !event.held_buttons().contains(MouseButton::Primary) {
                    press.set(None);
                    current
                        .release_at(event.client_coordinates())
                        .dispatch(home_progress);
                    return;
                }
                let Some((next, touch)) = current.move_to(event.client_coordinates()) else {
                    return;
                };
                press.set(Some(next));
                home_progress.set(next.home_progress());
                if let Some(touch) = touch {
                    let _ = send(&touch);
                }
            },
            onpointerup: move |event: Event<PointerData>| {
                let Some(current) = press.take() else {
                    return;
                };
                event.prevent_default();
                current
                    .release_at(event.client_coordinates())
                    .dispatch(home_progress);
            },
            onpointercancel: move |_| {
                let Some(current) = press.take() else {
                    return;
                };
                current.cancel().dispatch(home_progress);
            },
            div {
                id: stream.device_label_id.clone(),
                class: "pointer-events-none absolute left-5 top-4 text-sm font-medium text-muted-foreground opacity-0 transition-opacity",
                "{device_name}"
            }
            div { class: "absolute right-4 top-3 z-20 flex flex-wrap items-center gap-1.5",
                if let Some(bps) = diff_ratio_bps {
                    Badge {
                        {format!("{:.2}%", f64::from(bps) / 100.0)}
                    }
                } else if !diff_status.is_empty() {
                    Badge { "{diff_status}" }
                }
                Button {
                    variant: if recording { ButtonVariant::Destructive } else { ButtonVariant::Secondary },
                    size: ButtonSize::Xs,
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        let _ = send(&SimulatorRecordToggleRequest);
                    },
                    if recording {
                        {translate("simulator-stop-recording")}
                    } else {
                        {translate("simulator-record-video")}
                    }
                }
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Xs,
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        let _ = send(&SimulatorSaveBaselineRequest);
                    },
                    {translate("simulator-save-baseline")}
                }
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Xs,
                    disabled: !has_baseline,
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        let _ = send(&SimulatorVisualDiffRequest);
                    },
                    {translate("simulator-visual-diff")}
                }
                Button {
                    variant: if logs_open { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Xs,
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        let _ = send(&SimulatorToggleLogsRequest);
                    },
                    {translate("simulator-console-logs")}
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
                    SimulatorScreenSkeleton { id: stream.loader_id.clone() }
                    canvas {
                        id: "{stream.canvas_id}",
                        width: "{frame_width}",
                        height: "{frame_height}",
                        class: "block h-auto w-full cursor-grab touch-none select-none opacity-0 transition-opacity active:cursor-grabbing",
                        style: image_style,
                        onmounted: move |event: Event<MountedData>| {
                            PageScript::run(stream_start.start_script());
                            let target = event.data();
                            spawn(async move {
                                let Ok(rect) = target.get_client_rect().await else {
                                    return;
                                };
                                image_size.set(Some((rect.size.width, rect.size.height)));
                            });
                        },
                        onresize: move |event: Event<ResizeData>| {
                            let Ok(size) = event.get_border_box_size() else {
                                return;
                            };
                            image_size.set(Some((size.width, size.height)));
                        },
                        onpointerdown: move |event: Event<PointerData>| {
                            if event
                                .trigger_button()
                                .is_some_and(|button| button != MouseButton::Primary)
                            {
                                return;
                            }
                            let Some(size) = image_size() else {
                                return;
                            };
                            event.prevent_default();
                            let Some((session, touch)) = PointerSession::start(&event, size) else {
                                return;
                            };
                            press.set(Some(session));
                            home_progress.set(0.0);
                            if let Some(touch) = touch {
                                let _ = send(&touch);
                            }
                        },
                    }
                }
            }
        }
    }
}

pub(super) struct PointerRelease {
    pub(super) touch: Option<SimulatorTouch>,
    home: bool,
}

impl PointerRelease {
    pub(super) fn touch(touch: SimulatorTouch) -> Self {
        Self {
            touch: Some(touch),
            home: false,
        }
    }

    pub(super) fn home() -> Self {
        Self {
            touch: None,
            home: true,
        }
    }

    pub(super) fn none() -> Self {
        Self {
            touch: None,
            home: false,
        }
    }

    pub(super) fn dispatch(self, mut home_progress: Signal<f32>) {
        if let Some(touch) = self.touch {
            home_progress.set(0.0);
            let _ = send(&touch);
            return;
        }
        if self.home {
            home_progress.set(1.0);
            let _ = send(&SimulatorInputHardwareButtonRequest {
                button: HardwareButton::Home,
            });
            spawn(async move {
                Platform::sleep(300).await;
                home_progress.set(0.0);
            });
            return;
        }
        home_progress.set(0.0);
    }
}
