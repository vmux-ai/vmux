use super::use_ui_state;
use crate::i18n::Locale;
use crate::surface::{Renderer, use_renderer};
use crate::theme::ThemeUiState;
use crate::transport::{HostBinding, HostEffect};
use dioxus::prelude::*;
use unic_langid::CharacterDirection;

pub fn use_theme() -> Signal<String> {
    let renderer = use_renderer();
    let state = use_ui_state::<ThemeUiState>().state;
    let mut locale = use_signal(|| String::from(Locale::preferred()));
    Locale::from(locale().as_str()).make_current();
    use_effect(move || {
        let data = state();
        if data.locale.is_empty() {
            return;
        }
        let is_html = renderer == Renderer::Html;
        if is_html && data.radius.is_finite() {
            let clamped = data.radius.max(0.0);
            HostBinding::emit_effect(HostEffect::RunScript {
                script: format!(
                    "document.documentElement.style.setProperty('--radius','{clamped}px');"
                ),
            });
        }
        if is_html {
            let scheme = <&str>::from(data.scheme);
            let preset = data.preset.as_str();
            HostBinding::emit_effect(HostEffect::RunScript {
                script: format!(
                    "document.documentElement.dataset.theme='{scheme}';document.documentElement.dataset.preset='{preset}';document.documentElement.style.colorScheme='{scheme}';"
                ),
            });
        }
        let resolved = Locale::from(data.locale.as_str());
        if let Some(catalog) = data.catalog.as_deref() {
            let _ = resolved.register_catalog(catalog);
        }
        resolved.make_current();
        if is_html {
            let direction = match resolved.direction() {
                CharacterDirection::RTL => "rtl",
                CharacterDirection::LTR => "ltr",
                CharacterDirection::TTB => "auto",
            };
            if let (Ok(lang), Ok(dir)) = (
                serde_json::to_string(resolved.as_str()),
                serde_json::to_string(direction),
            ) {
                HostBinding::emit_effect(HostEffect::RunScript {
                    script: format!(
                        "document.documentElement.lang={lang};document.documentElement.dir={dir};"
                    ),
                });
            }
        }
        locale.set(data.locale);
    });
    locale
}
