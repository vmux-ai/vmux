use super::*;
use vmux_feature::manifest::{FeatureManifest, FeatureManifestOps};

pub(super) use settings::base_settings;

mod persistence;
mod settings;

impl AppSettings {
    const TEST_MANIFESTS: [&'static str; 9] = [
        include_str!("../../feature.ron"),
        include_str!("../../../../vmux_acp/src/feature.ron"),
        include_str!("../../../../vmux_editor/src/feature.ron"),
        include_str!("../../../../vmux_input/src/feature.ron"),
        include_str!("../../../../vmux_layout/src/feature.ron"),
        include_str!("../../../../vmux_shortcut/src/feature.ron"),
        include_str!("../../../../vmux_space/src/feature.ron"),
        include_str!("../../../../vmux_terminal/src/feature.ron"),
        include_str!("../../../../../vmux_browser/src/feature.ron"),
    ];

    pub(super) fn test_embedded_defaults() -> AppSettings {
        let mut settings = AppSettings::default();
        let mut bookmarks = Vec::new();
        for source in Self::TEST_MANIFESTS {
            let feature = FeatureManifest::parse(source);
            if let Some(manifest) = FeatureManifestOps(&feature)
                .settings::<SettingsManifest>()
                .unwrap()
            {
                manifest.defaults.apply_to(&mut settings);
            }
            for page in feature.pages {
                if let Some(order) = page.bookmark {
                    bookmarks.push((order, page.url));
                }
            }
        }
        bookmarks.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        settings.browser.bookmarks = bookmarks.into_iter().map(|(_, url)| url).collect();
        settings
    }

    fn test_parse(text: &str) -> Result<AppSettings, ron::error::SpannedError> {
        Self::parse_with_defaults(text, &Self::test_embedded_defaults())
    }

    fn test_sparse_ron(&self) -> Result<String, String> {
        AppSettingsSparse(self).sparse_with_defaults(&Self::test_embedded_defaults())
    }
}
