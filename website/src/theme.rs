#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub const ALL: &'static [Self] = &[Self::System, Self::Light, Self::Dark];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn from_str_opt(raw: &str) -> Option<Self> {
        match raw.trim() {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreset {
    #[default]
    Default,
    Paper,
    Latte,
    Sakura,
    Ocean,
    StudioDusk,
}

impl ThemePreset {
    pub const ALL: &'static [Self] = &[
        Self::Default,
        Self::Paper,
        Self::Latte,
        Self::Sakura,
        Self::Ocean,
        Self::StudioDusk,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Paper => "paper",
            Self::Latte => "latte",
            Self::Sakura => "sakura",
            Self::Ocean => "ocean",
            Self::StudioDusk => "studio-dusk",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Paper => "Paper",
            Self::Latte => "Latte",
            Self::Sakura => "Sakura",
            Self::Ocean => "Ocean",
            Self::StudioDusk => "Studio Dusk",
        }
    }

    pub const fn swatch_hex(self) -> &'static str {
        match self {
            Self::Default => "#6366f1",
            Self::Paper => "#d97706",
            Self::Latte => "#7c3aed",
            Self::Sakura => "#e11d48",
            Self::Ocean => "#0284c7",
            Self::StudioDusk => "#a855f7",
        }
    }

    pub fn from_str_opt(raw: &str) -> Option<Self> {
        match raw.trim() {
            "default" => Some(Self::Default),
            "paper" => Some(Self::Paper),
            "latte" => Some(Self::Latte),
            "sakura" => Some(Self::Sakura),
            "ocean" => Some(Self::Ocean),
            "studio-dusk" => Some(Self::StudioDusk),
            _ => None,
        }
    }
}

#[component]
pub fn ThemePicker() -> Element {
    let mut mode = use_signal(|| ThemeMode::System);
    let mut preset = use_signal(|| ThemePreset::Default);
    let popup = crate::hooks::use_popup("theme-picker-root");

    #[cfg(target_arch = "wasm32")]
    let media_guard = use_hook(|| Rc::new(RefCell::new(None::<wasm::MediaGuard>)));
    #[cfg(target_arch = "wasm32")]
    {
        let drop_guard = media_guard.clone();
        use_drop(move || {
            let _ = drop_guard.borrow_mut().take();
        });
    }

    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        {
            *media_guard.borrow_mut() = wasm::init_theme(mode, preset);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (mode, preset);
        }
    });

    let current_mode = mode();
    let current_preset = preset();

    rsx! {
        div {
            id: "theme-picker-root",
            class: "relative inline-flex items-center",
            onkeydown: move |event| {
                if event.key() == Key::Escape {
                    popup.close();
                }
            },
            button {
                r#type: "button",
                aria_label: "Theme",
                aria_expanded: if popup.is_open() { "true" } else { "false" },
                title: "{current_preset.label()} · {current_mode.label()}",
                class: "action-spring inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-full text-text-muted hover:bg-text/[0.08] hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40 active:scale-[0.95]",
                onclick: move |_| popup.toggle(),
                svg {
                    class: "h-4 w-4",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.8",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    "aria-hidden": "true",
                    circle { cx: "13.5", cy: "6.5", r: ".5", fill: "currentColor" }
                    circle { cx: "17.5", cy: "10.5", r: ".5", fill: "currentColor" }
                    circle { cx: "8.5", cy: "7.5", r: ".5", fill: "currentColor" }
                    circle { cx: "6.5", cy: "12.5", r: ".5", fill: "currentColor" }
                    path { d: "M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z" }
                }
            }

            if popup.is_open() {
                div { class: "animate-panel-reveal absolute right-0 top-10 z-50 w-56 rounded-xl border border-border-strong bg-surface/95 p-3 shadow-2xl backdrop-blur-xl",
                    p { class: "px-1 font-mono text-[10px] uppercase tracking-[0.14em] text-text-faint",
                        "Appearance"
                    }
                    div { class: "mt-1.5 grid grid-cols-3 gap-1 rounded-lg border border-border bg-bg/60 p-0.5",
                        for item in ThemeMode::ALL {
                            button {
                                r#type: "button",
                                aria_pressed: if *item == current_mode { "true" } else { "false" },
                                class: if *item == current_mode {
                                    "cursor-pointer rounded-md bg-surface px-2 py-1 text-xs font-medium text-text shadow-sm"
                                } else {
                                    "cursor-pointer rounded-md px-2 py-1 text-xs text-text-muted hover:text-text"
                                },
                                onclick: move |_| {
                                    mode.set(*item);
                                    apply_theme(*item, preset());
                                },
                                "{item.label()}"
                            }
                        }
                    }

                    p { class: "mt-3 px-1 font-mono text-[10px] uppercase tracking-[0.14em] text-text-faint",
                        "Theme"
                    }
                    div { class: "mt-1.5 grid grid-cols-2 gap-1",
                        for item in ThemePreset::ALL {
                            button {
                                r#type: "button",
                                aria_pressed: if *item == current_preset { "true" } else { "false" },
                                class: if *item == current_preset {
                                    "flex cursor-pointer items-center gap-2 rounded-lg border border-border-strong bg-bg/80 px-2.5 py-1.5 text-left text-xs font-medium text-text"
                                } else {
                                    "flex cursor-pointer items-center gap-2 rounded-lg border border-transparent px-2.5 py-1.5 text-left text-xs text-text-muted hover:bg-bg/50 hover:text-text"
                                },
                                onclick: move |_| {
                                    preset.set(*item);
                                    apply_theme(mode(), *item);
                                },
                                span {
                                    class: "h-2.5 w-2.5 shrink-0 rounded-full border border-white/20",
                                    style: "background: {item.swatch_hex()}",
                                }
                                span { class: "truncate", "{item.label()}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn apply_theme(mode: ThemeMode, preset: ThemePreset) {
    #[cfg(target_arch = "wasm32")]
    wasm::apply(mode, preset);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (mode, preset);
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::Cell;
    use std::rc::Rc;

    use dioxus::prelude::{ReadableExt, Signal, WritableExt};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    use super::{ThemeMode, ThemePreset};

    const MODE_KEY: &str = "vmux-website-mode";
    const PRESET_KEY: &str = "vmux-website-preset";

    fn prefers_dark(window: &web_sys::Window) -> bool {
        window
            .match_media("(prefers-color-scheme: dark)")
            .ok()
            .flatten()
            .is_none_or(|mq| mq.matches())
    }

    pub(super) struct MediaGuard {
        target: web_sys::MediaQueryList,
        alive: Rc<Cell<bool>>,
        callback: Closure<dyn FnMut()>,
    }

    impl Drop for MediaGuard {
        fn drop(&mut self) {
            self.alive.set(false);
            let _ = self.target.remove_event_listener_with_callback(
                "change",
                self.callback.as_ref().unchecked_ref(),
            );
        }
    }

    pub(super) fn init_theme(
        mut mode: Signal<ThemeMode>,
        mut preset: Signal<ThemePreset>,
    ) -> Option<MediaGuard> {
        let window = web_sys::window()?;
        let storage = window.local_storage().ok().flatten();
        let saved_mode = storage
            .as_ref()
            .and_then(|s| s.get_item(MODE_KEY).ok().flatten())
            .and_then(|raw| ThemeMode::from_str_opt(&raw))
            .unwrap_or(ThemeMode::System);
        let saved_preset = storage
            .as_ref()
            .and_then(|s| s.get_item(PRESET_KEY).ok().flatten())
            .and_then(|raw| ThemePreset::from_str_opt(&raw))
            .unwrap_or(ThemePreset::Default);

        mode.set(saved_mode);
        preset.set(saved_preset);
        apply(saved_mode, saved_preset);

        if let Ok(Some(mq)) = window.match_media("(prefers-color-scheme: dark)") {
            let alive = Rc::new(Cell::new(true));
            let alive_cb = alive.clone();
            let on_change = Closure::<dyn FnMut()>::new(move || {
                if !alive_cb.get() {
                    return;
                }
                if *mode.peek() == ThemeMode::System {
                    apply(ThemeMode::System, *preset.peek());
                }
            });
            let _ =
                mq.add_event_listener_with_callback("change", on_change.as_ref().unchecked_ref());
            return Some(MediaGuard {
                target: mq,
                alive,
                callback: on_change,
            });
        }
        None
    }

    pub(super) fn apply(mode: ThemeMode, preset: ThemePreset) {
        let Some(window) = web_sys::window() else {
            return;
        };
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(MODE_KEY, mode.as_str());
            let _ = storage.set_item(PRESET_KEY, preset.as_str());
        }
        let resolved = match mode {
            ThemeMode::System => {
                if prefers_dark(&window) {
                    "dark"
                } else {
                    "light"
                }
            }
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        if let Some(root) = window.document().and_then(|d| d.document_element()) {
            let _ = root.set_attribute("data-theme", resolved);
            if preset == ThemePreset::Default {
                let _ = root.remove_attribute("data-preset");
            } else {
                let _ = root.set_attribute("data-preset", preset.as_str());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_all_modes_and_vmux_desktop_theme_presets() {
        for mode in ThemeMode::ALL {
            assert_eq!(ThemeMode::from_str_opt(mode.as_str()), Some(*mode));
        }
        assert_eq!(ThemePreset::ALL.len(), 6);
        for preset in ThemePreset::ALL {
            assert_eq!(ThemePreset::from_str_opt(preset.as_str()), Some(*preset));
            assert!(preset.swatch_hex().starts_with('#'));
        }
        let css = include_str!("../tailwind.input.css");
        assert!(css.contains("--color-link: var(--info);"));
        assert!(!css.contains("--color-link: var(--primary-action-foreground)"));
    }
}
