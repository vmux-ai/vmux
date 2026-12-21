#[cfg(feature = "product")]
use std::collections::BTreeSet;
use unic_langid::CharacterDirection;

#[cfg(feature = "product")]
use crate::candidates::{FluentCatalog, LocaleCandidates};
#[cfg(feature = "product")]
use crate::catalog::{CatalogState, EMBEDDED_CATALOGS};
use crate::{DEFAULT_LOCALE, Locale, TranslationValue, translate};

fn seed_defaults() {
    if cfg!(not(feature = "product")) {
        Locale::from(DEFAULT_LOCALE)
            .register_catalog(
                "locale-name = English (US)\ncommon-open = Open\ncommon-close = Close\ncommon-items = { $count } items\nsession-stage-in-progress = In progress\n",
            )
            .unwrap();
        Locale::from("ja")
            .register_catalog(
                "locale-name = 日本語\ncommon-open = 開く\ncommon-items = { $count } 件\n",
            )
            .unwrap();
    }
}

#[cfg(feature = "product")]
#[test]
fn bundled_catalogs_parse_and_have_identical_message_ids() {
    let message_ids = |source: &'static str| -> BTreeSet<&'static str> {
        source
            .lines()
            .filter(|line| {
                !line.chars().next().is_some_and(char::is_whitespace) && !line.starts_with('#')
            })
            .filter_map(|line| line.split_once('=').map(|(id, _)| id.trim()))
            .collect()
    };
    let english = LocaleCandidates(DEFAULT_LOCALE).exact_embedded().unwrap();
    let disk_locales: BTreeSet<String> =
        std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales"))
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "ftl"))
            .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
    let embedded_locales: BTreeSet<String> = EMBEDDED_CATALOGS
        .iter()
        .map(|(locale, _)| (*locale).to_string())
        .collect();
    assert_eq!(disk_locales, embedded_locales);
    for &(locale, source) in EMBEDDED_CATALOGS {
        FluentCatalog(locale)
            .build_bundle(None)
            .unwrap_or_else(|error| panic!("invalid {locale} Fluent catalog: {error}"));
        assert_eq!(
            message_ids(english),
            message_ids(source),
            "message IDs differ for {locale}"
        );
    }
}

#[cfg(feature = "product")]
#[test]
fn bundled_locales_expose_native_names() {
    for locale in Locale::available() {
        assert_ne!(
            locale.name(),
            locale.as_str(),
            "missing autonym for {locale}"
        );
    }
    assert_eq!(Locale::from("en-US").name(), "English (US)");
    assert_eq!(Locale::from("ja").name(), "日本語");
    assert_eq!(Locale::from("fr").name(), "français");
    assert_eq!(Locale::from("ar").name(), "العربية");
}

#[cfg(feature = "product")]
#[test]
fn resolves_chinese_and_portuguese_regional_tags_to_bundled_catalogs() {
    let state = CatalogState::global();
    assert_eq!(state.resolve_tag("zh-CN", 0), "zh-Hans");
    assert_eq!(state.resolve_tag("zh-SG", 0), "zh-Hans");
    assert_eq!(state.resolve_tag("zh-Hans-CN", 0), "zh-Hans");
    assert_eq!(state.resolve_tag("zh", 0), "zh-Hans");
    assert_eq!(state.resolve_tag("zh-TW", 0), "zh-Hant");
    assert_eq!(state.resolve_tag("zh-HK", 0), "zh-Hant");
    assert_eq!(state.resolve_tag("zh-MO", 0), "zh-Hant");
    assert_eq!(state.resolve_tag("zh-Hant-TW", 0), "zh-Hant");
    assert_eq!(state.resolve_tag("pt", 0), "pt-BR");
    assert_eq!(state.resolve_tag("pt-PT", 0), "pt-BR");
}

#[test]
fn resolves_region_variants_to_language_catalog() {
    seed_defaults();
    assert_eq!(Locale::from("ja-JP").translate("common-open"), "開く");
    assert_eq!(Locale::from("en-GB").translate("common-open"), "Open");
}

#[test]
fn missing_dynamic_labels_are_humanized() {
    seed_defaults();
    let english = Locale::from("en-US");

    assert_eq!(
        english.translate_humanized("session-stage-in-progress"),
        "In progress"
    );
    assert_eq!(english.translate_humanized("in_progress"), "In progress");
    assert_eq!(english.translate_humanized("needs-review"), "Needs review");
}

#[test]
fn falls_back_to_english_for_unknown_locale_and_missing_message() {
    seed_defaults();
    assert_eq!(Locale::from("zz-ZZ").translate("common-open"), "Open");
    Locale::from("da")
        .register_catalog("common-open = Åbn")
        .unwrap();
    assert_eq!(Locale::from("da").translate("common-close"), "Close");
}

#[test]
fn formats_variables_and_plurals() {
    seed_defaults();
    let visible = |value: String| value.replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(
        visible(
            Locale::from("en-US")
                .translate_with("common-items", &[("count", TranslationValue::Number(2))])
        ),
        "2 items"
    );
    assert_eq!(
        visible(
            Locale::from("ja")
                .translate_with("common-items", &[("count", TranslationValue::Number(2))])
        ),
        "2 件"
    );
}

#[test]
fn reports_script_direction() {
    assert_eq!(Locale::from("en-US").direction(), CharacterDirection::LTR);
    assert_eq!(Locale::from("ar").direction(), CharacterDirection::RTL);
}

#[test]
fn converts_locale_into_string() {
    assert_eq!(String::from(Locale::from("ja-JP")), "ja-JP");
}

#[test]
fn registered_catalog_overrides_english_and_keeps_fallback() {
    seed_defaults();
    Locale::from("nb")
        .register_catalog("common-open = Åpne")
        .unwrap();
    assert_eq!(Locale::from("nb-NO").translate("common-open"), "Åpne");
    assert_eq!(Locale::from("nb-NO").translate("common-close"), "Close");
}

#[test]
fn current_locale_translation_invalidates_cache_on_switch_and_registration() {
    seed_defaults();
    let previous = Locale::current();
    Locale::from("sv-SE").make_current();
    assert_eq!(translate("common-open"), "Open");
    Locale::from("sv")
        .register_catalog("common-open = Öppna")
        .unwrap();
    assert_eq!(translate("common-open"), "Öppna");
    assert_eq!(translate("common-close"), "Close");
    Locale::from("en-US").make_current();
    assert_eq!(translate("common-open"), "Open");
    previous.make_current();
}

#[test]
fn load_overrides_applies_language_then_region_and_preserves_valid_catalogs_on_error() {
    let dir = std::env::temp_dir().join(format!("vmux-i18n-overrides-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("pt.ftl"), "common-open = Abrir PT\n").unwrap();
    std::fs::write(dir.join("pt-PT.ftl"), "common-open = Abrir PT-PT\n").unwrap();

    let locale = Locale::from("pt-PT");
    locale.load_overrides(&dir);
    assert_eq!(locale.translate("common-open"), "Abrir PT-PT");
    assert_eq!(Locale::from("pt").translate("common-open"), "Abrir PT");

    std::fs::write(dir.join("pt-PT.ftl"), "not valid = { $unterminated\n").unwrap();
    locale.load_overrides(&dir);
    assert_eq!(locale.translate("common-open"), "Abrir PT-PT");

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "product")]
#[test]
fn slash_command_description_keys_localize_across_catalogs() {
    let english = Locale::from("en-US");
    assert_eq!(
        english.translate("slash-command-upload-description"),
        "Attach files"
    );
    assert_eq!(
        english.translate("slash-command-resume-description"),
        "Resume a past session"
    );
    assert_eq!(
        english.translate("connectors-command-description"),
        "Choose connectors for this conversation"
    );

    let japanese = Locale::from("ja");
    assert_eq!(
        japanese.translate("slash-command-upload-description"),
        "ファイルを添付"
    );
    assert_eq!(
        japanese.translate("slash-command-model-description"),
        "モデルを選択"
    );
}
