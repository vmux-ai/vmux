use super::use_ui_state;
use crate::i18n::{CatalogRegistered, CurrentLocale, Locale};
use crate::surface::{Renderer, use_renderer};
use crate::theme::ThemeUiState;
use crate::transport::HostEffect;
use dioxus::prelude::*;
use unic_langid::CharacterDirection;

pub fn use_theme() -> Signal<String> {
    let renderer = use_renderer();
    let state = use_ui_state::<ThemeUiState>().state;
    let mut locale = use_signal(|| String::from(Locale::default()));
    let _ = CurrentLocale::from(&Locale::from(locale().as_str()));
    use_effect(move || {
        let data = state();
        if data.locale.is_empty() {
            return;
        }
        let is_html = renderer == Renderer::Html;
        if is_html && data.radius.is_finite() {
            let clamped = data.radius.max(0.0);
            let _ = bool::from(HostEffect::RunScript {
                script: format!(
                    "document.documentElement.style.setProperty('--radius','{clamped}px');"
                ),
            });
        }
        if is_html {
            let scheme = <&str>::from(data.scheme);
            let preset = data.preset.as_ref();
            let _ = bool::from(HostEffect::RunScript {
                script: format!(
                    "document.documentElement.dataset.theme='{scheme}';document.documentElement.dataset.preset='{preset}';document.documentElement.style.colorScheme='{scheme}';"
                ),
            });
        }
        let resolved = Locale::from(data.locale.as_str());
        if let Some(catalog) = data.catalog.as_deref() {
            let _ = CatalogRegistered::try_from((&resolved, catalog));
        }
        let _ = CurrentLocale::from(&resolved);
        if is_html {
            let direction = match CharacterDirection::from(&resolved) {
                CharacterDirection::RTL => "rtl",
                CharacterDirection::LTR => "ltr",
                CharacterDirection::TTB => "auto",
            };
            if let (Ok(lang), Ok(dir)) = (
                serde_json::to_string(resolved.as_ref()),
                serde_json::to_string(direction),
            ) {
                let _ = bool::from(HostEffect::RunScript {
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
