use std::collections::BTreeSet;
use std::path::Path;
use std::{env, fs, process};
use unic_langid::CharacterDirection;

use crate::candidates::{BuiltBundle, ExactEmbeddedCatalog};
use crate::catalog::{EMBEDDED_CATALOGS, GlobalCatalog, ResolvedTag};
use crate::{
    Autonym, AvailableLocales, CatalogRegistered, CurrentLocale, DEFAULT_LOCALE, FormattedText,
    HumanizedText, Locale, LocalizedText, OverridesLoaded, TranslationValue, translate,
};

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
    let english = ExactEmbeddedCatalog::from(DEFAULT_LOCALE).0.unwrap();
    let disk_locales: BTreeSet<String> =
        fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("locales"))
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
        BuiltBundle::try_from((locale, None))
            .unwrap_or_else(|error| panic!("invalid {locale} Fluent catalog: {error}"));
        assert_eq!(
            message_ids(english),
            message_ids(source),
            "message IDs differ for {locale}"
        );
    }
}

#[test]
fn bundled_locales_expose_native_names() {
    for locale in AvailableLocales.into_iter() {
        assert_ne!(
            Autonym::from(&locale).0,
            locale.as_ref(),
            "missing autonym for {locale}"
        );
    }
    assert_eq!(Autonym::from(&Locale::from("en-US")).0, "English (US)");
    assert_eq!(Autonym::from(&Locale::from("ja")).0, "日本語");
    assert_eq!(Autonym::from(&Locale::from("fr")).0, "français");
    assert_eq!(Autonym::from(&Locale::from("ar")).0, "العربية");
}

#[test]
fn resolves_chinese_and_portuguese_regional_tags_to_bundled_catalogs() {
    let state = GlobalCatalog::default().0;
    assert_eq!(ResolvedTag::from((state, "zh-CN", 0)).0, "zh-Hans");
    assert_eq!(ResolvedTag::from((state, "zh-SG", 0)).0, "zh-Hans");
    assert_eq!(ResolvedTag::from((state, "zh-Hans-CN", 0)).0, "zh-Hans");
    assert_eq!(ResolvedTag::from((state, "zh", 0)).0, "zh-Hans");
    assert_eq!(ResolvedTag::from((state, "zh-TW", 0)).0, "zh-Hant");
    assert_eq!(ResolvedTag::from((state, "zh-HK", 0)).0, "zh-Hant");
    assert_eq!(ResolvedTag::from((state, "zh-MO", 0)).0, "zh-Hant");
    assert_eq!(ResolvedTag::from((state, "zh-Hant-TW", 0)).0, "zh-Hant");
    assert_eq!(ResolvedTag::from((state, "pt", 0)).0, "pt-BR");
    assert_eq!(ResolvedTag::from((state, "pt-PT", 0)).0, "pt-BR");
}

#[test]
fn resolves_region_variants_to_language_catalog() {
    assert_eq!(
        String::from(LocalizedText(&Locale::from("ja-JP"), "common-open")),
        "開く"
    );
    assert_eq!(
        String::from(LocalizedText(&Locale::from("en-GB"), "common-open")),
        "Open"
    );
}

#[test]
fn missing_dynamic_labels_are_humanized() {
    let english = Locale::from("en-US");

    assert_eq!(
        String::from(HumanizedText(&english, "session-stage-in-progress")),
        "In progress"
    );
    assert_eq!(
        String::from(HumanizedText(&english, "in_progress")),
        "In progress"
    );
    assert_eq!(
        String::from(HumanizedText(&english, "needs-review")),
        "Needs review"
    );
}

#[test]
fn falls_back_to_english_for_unknown_locale_and_missing_message() {
    assert_eq!(
        String::from(LocalizedText(&Locale::from("zz-ZZ"), "common-open")),
        "Open"
    );
    CatalogRegistered::try_from((&Locale::from("da"), "common-open = Åbn")).unwrap();
    assert_eq!(
        String::from(LocalizedText(&Locale::from("da"), "common-close")),
        "Close"
    );
}

#[test]
fn formats_variables_and_plurals() {
    let visible = |value: String| value.replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(
        visible(String::from(FormattedText(
            &Locale::from("en-US"),
            "common-items",
            &[("count", TranslationValue::Number(2))]
        ))),
        "2 items"
    );
    assert_eq!(
        visible(String::from(FormattedText(
            &Locale::from("ja"),
            "common-items",
            &[("count", TranslationValue::Number(2))]
        ))),
        "2 件"
    );
}

#[test]
fn reports_script_direction() {
    assert_eq!(
        CharacterDirection::from(&Locale::from("en-US")),
        CharacterDirection::LTR
    );
    assert_eq!(
        CharacterDirection::from(&Locale::from("ar")),
        CharacterDirection::RTL
    );
}

#[test]
fn converts_locale_into_string() {
    assert_eq!(String::from(Locale::from("ja-JP")), "ja-JP");
}

#[test]
fn registered_catalog_overrides_english_and_keeps_fallback() {
    CatalogRegistered::try_from((&Locale::from("nb"), "common-open = Åpne")).unwrap();
    assert_eq!(
        String::from(LocalizedText(&Locale::from("nb-NO"), "common-open")),
        "Åpne"
    );
    assert_eq!(
        String::from(LocalizedText(&Locale::from("nb-NO"), "common-close")),
        "Close"
    );
}

#[test]
fn current_locale_translation_invalidates_cache_on_switch_and_registration() {
    let previous = Locale::from(CurrentLocale);
    let _ = CurrentLocale::from(&Locale::from("sv-SE"));
    assert_eq!(translate("common-open"), "Open");
    CatalogRegistered::try_from((&Locale::from("sv"), "common-open = Öppna")).unwrap();
    assert_eq!(translate("common-open"), "Öppna");
    assert_eq!(translate("common-close"), "Close");
    let _ = CurrentLocale::from(&Locale::from("en-US"));
    assert_eq!(translate("common-open"), "Open");
    let _ = CurrentLocale::from(&previous);
}

#[test]
fn load_overrides_applies_language_then_region_and_preserves_valid_catalogs_on_error() {
    let dir = env::temp_dir().join(format!("vmux-i18n-overrides-{}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("pt.ftl"), "common-open = Abrir PT\n").unwrap();
    fs::write(dir.join("pt-PT.ftl"), "common-open = Abrir PT-PT\n").unwrap();

    let locale = Locale::from("pt-PT");
    let _ = OverridesLoaded::from((&locale, &dir));
    assert_eq!(
        String::from(LocalizedText(&locale, "common-open")),
        "Abrir PT-PT"
    );
    assert_eq!(
        String::from(LocalizedText(&Locale::from("pt"), "common-open")),
        "Abrir PT"
    );

    fs::write(dir.join("pt-PT.ftl"), "not valid = { $unterminated\n").unwrap();
    let _ = OverridesLoaded::from((&locale, &dir));
    assert_eq!(
        String::from(LocalizedText(&locale, "common-open")),
        "Abrir PT-PT"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn slash_command_description_keys_localize_across_catalogs() {
    let english = Locale::from("en-US");
    assert_eq!(
        String::from(LocalizedText(&english, "slash-command-upload-description")),
        "Attach files"
    );
    assert_eq!(
        String::from(LocalizedText(&english, "slash-command-resume-description")),
        "Resume a past session"
    );
    assert_eq!(
        String::from(LocalizedText(&english, "connectors-command-description")),
        "Choose connectors for this conversation"
    );

    let japanese = Locale::from("ja");
    assert_eq!(
        String::from(LocalizedText(&japanese, "slash-command-upload-description")),
        "ファイルを添付"
    );
    assert_eq!(
        String::from(LocalizedText(&japanese, "slash-command-model-description")),
        "モデルを選択"
    );
}
