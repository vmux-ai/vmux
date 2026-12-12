use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Locale {
    #[default]
    EnUs,
    Ja,
    De,
    Es,
    Fr,
    It,
    Ko,
    Nl,
    Pl,
    PtBr,
    Ru,
    Uk,
    Ar,
    ZhHans,
    ZhHant,
}

impl Locale {
    pub const ALL: &'static [Self] = &[
        Self::EnUs,
        Self::Ja,
        Self::De,
        Self::Es,
        Self::Fr,
        Self::It,
        Self::Ko,
        Self::Nl,
        Self::Pl,
        Self::PtBr,
        Self::Ru,
        Self::Uk,
        Self::Ar,
        Self::ZhHans,
        Self::ZhHant,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::Ja => "ja",
            Self::De => "de",
            Self::Es => "es",
            Self::Fr => "fr",
            Self::It => "it",
            Self::Ko => "ko",
            Self::Nl => "nl",
            Self::Pl => "pl",
            Self::PtBr => "pt-BR",
            Self::Ru => "ru",
            Self::Uk => "uk",
            Self::Ar => "ar",
            Self::ZhHans => "zh-Hans",
            Self::ZhHant => "zh-Hant",
        }
    }

    pub const fn native_name(self) -> &'static str {
        match self {
            Self::EnUs => "English",
            Self::Ja => "日本語",
            Self::De => "Deutsch",
            Self::Es => "Español",
            Self::Fr => "Français",
            Self::It => "Italiano",
            Self::Ko => "한국어",
            Self::Nl => "Nederlands",
            Self::Pl => "Polski",
            Self::PtBr => "Português (BR)",
            Self::Ru => "Русский",
            Self::Uk => "Українська",
            Self::Ar => "العربية",
            Self::ZhHans => "简体中文",
            Self::ZhHant => "繁體中文",
        }
    }

    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::Ar)
    }

    pub const fn url_prefix(self) -> Option<&'static str> {
        match self {
            Self::EnUs => None,
            Self::Ja => Some("ja"),
            Self::De => Some("de"),
            Self::Es => Some("es"),
            Self::Fr => Some("fr"),
            Self::It => Some("it"),
            Self::Ko => Some("ko"),
            Self::Nl => Some("nl"),
            Self::Pl => Some("pl"),
            Self::PtBr => Some("pt-br"),
            Self::Ru => Some("ru"),
            Self::Uk => Some("uk"),
            Self::Ar => Some("ar"),
            Self::ZhHans => Some("zh-hans"),
            Self::ZhHant => Some("zh-hant"),
        }
    }

    pub fn from_url_prefix(seg: &str) -> Option<Self> {
        let lower = seg.trim().to_ascii_lowercase();
        Self::ALL
            .iter()
            .copied()
            .find(|loc| loc.url_prefix() == Some(lower.as_str()))
    }

    pub fn localized_path(self, base_path: &str) -> String {
        let Some(prefix) = self.url_prefix() else {
            return base_path.to_string();
        };
        if base_path == "/" {
            format!("/{prefix}")
        } else if let Some(rest) = base_path.strip_prefix('/') {
            format!("/{prefix}/{rest}")
        } else {
            format!("/{prefix}/{base_path}")
        }
    }

    pub fn canonical_url(self, base_path: &str) -> String {
        let path = self.localized_path(base_path);
        if path == "/" {
            "https://vmux.ai/".to_string()
        } else {
            format!("https://vmux.ai{path}")
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        let normalized = tag.trim().to_ascii_lowercase().replace('_', "-");
        if normalized.is_empty() {
            return None;
        }
        if normalized == "zh-tw"
            || normalized == "zh-hk"
            || normalized == "zh-mo"
            || normalized.starts_with("zh-hant")
        {
            return Some(Self::ZhHant);
        }
        if normalized.starts_with("zh") {
            return Some(Self::ZhHans);
        }
        if normalized.starts_with("pt") {
            return Some(Self::PtBr);
        }
        match normalized.split('-').next()? {
            "en" => Some(Self::EnUs),
            "ja" => Some(Self::Ja),
            "de" => Some(Self::De),
            "es" => Some(Self::Es),
            "fr" => Some(Self::Fr),
            "it" => Some(Self::It),
            "ko" => Some(Self::Ko),
            "nl" => Some(Self::Nl),
            "pl" => Some(Self::Pl),
            "ru" => Some(Self::Ru),
            "uk" => Some(Self::Uk),
            "ar" => Some(Self::Ar),
            _ => None,
        }
    }

    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::EnUs => include_str!("../locales/en-US.ftl"),
            Self::Ja => include_str!("../locales/ja.ftl"),
            Self::De => include_str!("../locales/de.ftl"),
            Self::Es => include_str!("../locales/es.ftl"),
            Self::Fr => include_str!("../locales/fr.ftl"),
            Self::It => include_str!("../locales/it.ftl"),
            Self::Ko => include_str!("../locales/ko.ftl"),
            Self::Nl => include_str!("../locales/nl.ftl"),
            Self::Pl => include_str!("../locales/pl.ftl"),
            Self::PtBr => include_str!("../locales/pt-BR.ftl"),
            Self::Ru => include_str!("../locales/ru.ftl"),
            Self::Uk => include_str!("../locales/uk.ftl"),
            Self::Ar => include_str!("../locales/ar.ftl"),
            Self::ZhHans => include_str!("../locales/zh-Hans.ftl"),
            Self::ZhHant => include_str!("../locales/zh-Hant.ftl"),
        }
    }

    pub fn lookup(self, key: &str) -> &'static str {
        lookup_in(self.source(), key)
            .or_else(|| lookup_in(Self::EnUs.source(), key))
            .unwrap_or("")
    }

    pub fn lookup_opt(self, key: &str) -> Option<&'static str> {
        lookup_in(self.source(), key).or_else(|| lookup_in(Self::EnUs.source(), key))
    }
}

fn lookup_in(source: &'static str, key: &str) -> Option<&'static str> {
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        if lhs.trim() == key {
            return Some(rhs.trim());
        }
    }
    None
}

pub fn provide_locale() -> Signal<Locale> {
    let initial = use_signal(|| Locale::EnUs);
    let locale = use_context_provider(move || initial);
    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        wasm::init_locale(locale);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = locale;
        }
    });
    locale
}

pub fn use_locale() -> Signal<Locale> {
    use_context::<Signal<Locale>>()
}

pub fn set_locale(mut locale: Signal<Locale>, next: Locale) {
    vmux_ui::i18n::Locale::from(next.code()).make_current();
    if *locale.peek() != next {
        locale.set(next);
    }
    #[cfg(target_arch = "wasm32")]
    wasm::persist_locale(next);
}

pub fn sync_route_locale(next: Locale) {
    vmux_ui::i18n::Locale::from(next.code()).make_current();
    if let Some(mut locale) = try_use_context::<Signal<Locale>>()
        && *locale.peek() != next
    {
        locale.set(next);
    }
    #[cfg(target_arch = "wasm32")]
    wasm::apply_document_attributes(next);
}

pub fn current_locale() -> Locale {
    try_use_context::<Signal<Locale>>()
        .map(|signal| signal())
        .unwrap_or(Locale::EnUs)
}

pub fn localize_href(href: &str) -> String {
    let locale = current_locale();
    if locale == Locale::EnUs {
        return href.to_string();
    }
    if href == "/"
        || href.starts_with("/features")
        || href.starts_with("/framework")
        || href.starts_with("/sdk")
        || href.starts_with("/ui")
        || href.starts_with("/use-cases")
        || href.starts_with("/products")
        || href.starts_with("/privacy")
        || href.starts_with("/support")
    {
        locale.localized_path(href)
    } else {
        href.to_string()
    }
}

pub fn current_url_hash() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|win| win.location().hash().ok())
            .filter(|hash| !hash.is_empty())
            .unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        String::new()
    }
}

pub fn t(key: &str) -> &'static str {
    let locale = try_use_context::<Signal<Locale>>()
        .map(|signal| signal())
        .unwrap_or(Locale::EnUs);
    locale.lookup(key)
}

pub fn t_or(key: &str, fallback: &str) -> String {
    let locale = try_use_context::<Signal<Locale>>()
        .map(|signal| signal())
        .unwrap_or(Locale::EnUs);
    locale
        .lookup_opt(key)
        .map(str::to_owned)
        .unwrap_or_else(|| fallback.to_owned())
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use dioxus::prelude::{Signal, WritableExt};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    use super::Locale;

    const STORAGE_KEY: &str = "vmux-website-locale";

    pub(super) fn init_locale(mut locale: Signal<Locale>) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let path_locale = window
            .location()
            .pathname()
            .ok()
            .and_then(|path| {
                path.trim_start_matches('/')
                    .split('/')
                    .next()
                    .and_then(Locale::from_url_prefix)
            })
            .unwrap_or(Locale::EnUs);
        vmux_ui::i18n::Locale::from(path_locale.code()).make_current();
        locale.set(path_locale);
        apply_document_attributes(path_locale);
        let clear = Closure::once(move || {
            if let Some(win) = web_sys::window()
                && let Some(doc) = win.document()
                && let Some(root) = doc.document_element()
            {
                let _ = root.class_list().remove_1("i18n-pending");
            }
        });
        let _ = window.request_animation_frame(clear.as_ref().unchecked_ref());
        clear.forget();
    }

    pub(super) fn persist_locale(next: Locale) {
        if let Some(window) = web_sys::window()
            && let Ok(Some(storage)) = window.local_storage()
        {
            let _ = storage.set_item(STORAGE_KEY, next.code());
        }
        apply_document_attributes(next);
    }

    pub(super) fn apply_document_attributes(locale: Locale) {
        if let Some(window) = web_sys::window()
            && let Some(document) = window.document()
            && let Some(root) = document.document_element()
        {
            let _ = root.set_attribute("lang", locale.code());
            let _ = root.set_attribute("dir", if locale.is_rtl() { "rtl" } else { "ltr" });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn keys(source: &str) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (lhs, rhs) = trimmed.split_once('=').expect("valid ftl entry");
            assert!(!rhs.trim().is_empty(), "empty value for key {lhs}");
            assert!(
                set.insert(lhs.trim().to_owned()),
                "duplicate key {}",
                lhs.trim()
            );
        }
        set
    }

    #[test]
    fn every_website_locale_matches_canonical_english_keys() {
        let canonical = keys(Locale::EnUs.source());
        assert!(!canonical.is_empty());
        for locale in Locale::ALL {
            let current = keys(locale.source());
            assert_eq!(
                current,
                canonical,
                "locale {} key set differs from en-US",
                locale.code()
            );
        }
    }

    #[test]
    fn every_locale_preserves_backticked_code_spans_from_english() {
        fn extract_code_spans(val: &str) -> Vec<String> {
            let mut spans = Vec::new();
            let mut rest = val;
            while let Some(start) = rest.find('`') {
                let after = &rest[start + 1..];
                let Some(end) = after.find('`') else {
                    break;
                };
                spans.push(after[..end].to_string());
                rest = &after[end + 1..];
            }
            spans.sort();
            spans
        }

        fn entries(source: &str) -> std::collections::BTreeMap<String, String> {
            let mut map = std::collections::BTreeMap::new();
            for line in source.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if let Some((lhs, rhs)) = trimmed.split_once('=') {
                    map.insert(lhs.trim().to_owned(), rhs.trim().to_owned());
                }
            }
            map
        }

        let en = entries(Locale::EnUs.source());
        for locale in Locale::ALL {
            if *locale == Locale::EnUs {
                continue;
            }
            let current = entries(locale.source());
            for (key, en_val) in &en {
                let en_spans = extract_code_spans(en_val);
                if en_spans.is_empty() {
                    continue;
                }
                let loc_val = current.get(key).expect("missing key");
                let loc_spans = extract_code_spans(loc_val);
                assert_eq!(
                    loc_spans,
                    en_spans,
                    "locale {} key '{key}' modified or dropped inline code spans (expected {en_spans:?}, got {loc_spans:?})",
                    locale.code()
                );
            }
        }
    }

    #[test]
    fn japanese_locale_uses_consistent_terminal_and_device_terms() {
        let ja = Locale::Ja.source();
        for line in ja.lines() {
            let trimmed = line.trim();
            assert!(
                !trimmed.contains("ローカル端末") && !trimmed.contains("ネイティブ端末"),
                "use ターミナル (not 端末) for terminal in ja.ftl: {trimmed}"
            );
            assert!(
                !trimmed.contains("端末どうし")
                    && !trimmed.contains("使わなくなった端末")
                    && !trimmed.contains("手元の端末"),
                "use デバイス (not 端末) for device in ja.ftl: {trimmed}"
            );
        }
    }

    #[test]
    fn resolves_bcp47_tags_and_rtl_flag() {
        assert_eq!(Locale::from_tag("ja-JP"), Some(Locale::Ja));
        assert_eq!(Locale::from_tag("zh-TW"), Some(Locale::ZhHant));
        assert_eq!(Locale::from_tag("zh-CN"), Some(Locale::ZhHans));
        assert_eq!(Locale::from_tag("pt-BR"), Some(Locale::PtBr));
        assert_eq!(Locale::from_tag("ar-SA"), Some(Locale::Ar));
        assert!(Locale::Ar.is_rtl());
        assert!(!Locale::Ja.is_rtl());
        assert_eq!(Locale::EnUs.url_prefix(), None);
        assert_eq!(Locale::Ja.url_prefix(), Some("ja"));
        assert_eq!(Locale::PtBr.url_prefix(), Some("pt-br"));
        assert_eq!(Locale::ZhHans.url_prefix(), Some("zh-hans"));
        assert_eq!(Locale::from_url_prefix("ja"), Some(Locale::Ja));
        assert_eq!(Locale::from_url_prefix("pt-br"), Some(Locale::PtBr));
        assert_eq!(Locale::from_url_prefix("features"), None);
        assert_eq!(Locale::EnUs.localized_path("/framework"), "/framework");
        assert_eq!(Locale::Ja.localized_path("/"), "/ja");
        assert_eq!(
            Locale::Ja.localized_path("/framework#host"),
            "/ja/framework#host"
        );
        assert_eq!(
            Locale::Ja.canonical_url("/framework"),
            "https://vmux.ai/ja/framework"
        );
    }
}
