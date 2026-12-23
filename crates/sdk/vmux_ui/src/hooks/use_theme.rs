use super::use_ui_state;
use crate::i18n::Locale;
use crate::theme::ThemeUiState;
use crate::transport::HostBinding;
use dioxus::prelude::*;

pub fn use_theme() -> Signal<String> {
    let state = use_ui_state::<ThemeUiState>().state;
    let mut locale = use_signal(|| String::from(Locale::preferred()));
    Locale::from(locale().as_str()).make_current();
    use_effect(move || {
        let data = state();
        if data.locale.is_empty() {
            return;
        }
        if data.radius.is_finite() {
            let clamped = data.radius.max(0.0);
            HostBinding::run_script(format!(
                "document.documentElement.style.setProperty('--radius','{clamped}px');"
            ));
        }
        let scheme = data.scheme.as_str();
        let preset = data.preset.as_str();
        HostBinding::run_script(format!(
            "document.documentElement.dataset.theme='{scheme}';document.documentElement.dataset.preset='{preset}';document.documentElement.style.colorScheme='{scheme}';"
        ));
        let resolved = Locale::from(data.locale.as_str());
        if let Some(catalog) = data.catalog.as_deref() {
            let _ = resolved.register_catalog(catalog);
        }
        resolved.make_current();
        let direction = match resolved.direction() {
            unic_langid::CharacterDirection::RTL => "rtl",
            unic_langid::CharacterDirection::LTR => "ltr",
            unic_langid::CharacterDirection::TTB => "auto",
        };
        if let (Ok(lang), Ok(dir)) = (
            serde_json::to_string(resolved.as_str()),
            serde_json::to_string(direction),
        ) {
            HostBinding::run_script(format!(
                "document.documentElement.lang={lang};document.documentElement.dir={dir};"
            ));
        }
        locale.set(data.locale);
    });
    locale
}
