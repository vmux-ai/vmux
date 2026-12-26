use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_api::bookmark::BookmarkFolderSettings;
use vmux_feature::manifest::FeatureManifest;
use vmux_feature::settings::{SettingsLoadSet, SettingsSection, SettingsSectionPlugin};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Component)]
#[serde(default)]
pub struct BrowserSettings {
    pub startup_url: String,
    pub search_engine: String,
    pub auto_reject_cookies: bool,
    pub bookmarks: Vec<String>,
    pub bookmark_folders: Vec<BookmarkFolderSettings>,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            startup_url: String::new(),
            search_engine: "google".to_string(),
            auto_reject_cookies: true,
            bookmarks: Vec::new(),
            bookmark_folders: Vec::new(),
        }
    }
}

impl SettingsSection for BrowserSettings {
    const KEY: Option<&'static str> = Some("browser");

    fn seed_from_manifests(&mut self, manifests: &[&FeatureManifest]) {
        let mut entries = Vec::new();
        for manifest in manifests {
            for page in &manifest.pages {
                if let Some(order) = page.bookmark {
                    entries.push((order, page.url.clone()));
                }
            }
        }
        entries.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        self.bookmarks = entries.into_iter().map(|(_, url)| url).collect();
    }

    fn sparse_ron_entries(
        &self,
        default: &Self,
    ) -> Result<Vec<(String, String)>, vmux_feature::settings::SettingsError> {
        let mut fields = Vec::new();
        if self.startup_url != default.startup_url {
            fields.push(format!(
                "startup_url: {}",
                ron::ser::to_string(&self.startup_url).map_err(|e| {
                    vmux_feature::settings::SettingsError::RonSerializeFailed(e.to_string())
                })?
            ));
        }
        if self.search_engine != default.search_engine {
            fields.push(format!(
                "search_engine: {}",
                ron::ser::to_string(&self.search_engine).map_err(|e| {
                    vmux_feature::settings::SettingsError::RonSerializeFailed(e.to_string())
                })?
            ));
        }
        if self.auto_reject_cookies != default.auto_reject_cookies {
            fields.push(format!("auto_reject_cookies: {}", self.auto_reject_cookies));
        }
        if self.bookmarks != default.bookmarks {
            fields.push(format!(
                "bookmarks: {}",
                ron::ser::to_string(&self.bookmarks).map_err(|e| {
                    vmux_feature::settings::SettingsError::RonSerializeFailed(e.to_string())
                })?
            ));
        }
        if self.bookmark_folders != default.bookmark_folders {
            fields.push(format!(
                "bookmark_folders: {}",
                ron::ser::to_string(&self.bookmark_folders).map_err(|e| {
                    vmux_feature::settings::SettingsError::RonSerializeFailed(e.to_string())
                })?
            ));
        }
        if fields.is_empty() {
            Ok(Vec::new())
        } else {
            Ok(vec![(
                "browser".to_string(),
                format!("(\n    {},\n)", fields.join(",\n    ")),
            )])
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchEngineSetting(pub String);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoRejectCookiesSetting(pub bool);

impl Default for AutoRejectCookiesSetting {
    fn default() -> Self {
        Self(true)
    }
}

pub struct BrowserSettingsPlugin;

impl Plugin for BrowserSettingsPlugin {
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if world
            .query::<&vmux_ecs::GlobalStartupUrl>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Global startup URL"),
                vmux_ecs::GlobalStartupUrl::default(),
            ));
        }
        app.add_plugins(SettingsSectionPlugin::<BrowserSettings>::default())
            .add_systems(Startup, init_entities.after(SettingsLoadSet))
            .add_systems(Update, sync_entities);
    }
}

fn init_entities(
    settings: Query<&BrowserSettings>,
    mut startup_urls: Query<&mut vmux_ecs::GlobalStartupUrl>,
    mut commands: Commands,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    commands.spawn((
        SearchEngineSetting(settings.search_engine.clone()),
        AutoRejectCookiesSetting(settings.auto_reject_cookies),
    ));
    if let Some(mut startup_url) = startup_urls.iter_mut().next()
        && startup_url.0 != settings.startup_url
    {
        startup_url.0 = settings.startup_url.clone();
    }
}

fn sync_entities(
    settings: Query<&BrowserSettings, Changed<BrowserSettings>>,
    mut search_engines: Query<&mut SearchEngineSetting>,
    mut auto_reject: Query<&mut AutoRejectCookiesSetting>,
    mut startup_urls: Query<&mut vmux_ecs::GlobalStartupUrl>,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    for mut engine in &mut search_engines {
        if engine.0 != settings.search_engine {
            engine.0 = settings.search_engine.clone();
        }
    }
    for mut reject in &mut auto_reject {
        if reject.0 != settings.auto_reject_cookies {
            reject.0 = settings.auto_reject_cookies;
        }
    }
    if let Some(mut startup_url) = startup_urls.iter_mut().next()
        && startup_url.0 != settings.startup_url
    {
        startup_url.0 = settings.startup_url.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_feature::settings::RawRonFields;

    #[test]
    fn partial_browser_ron_preserves_seeded_bookmarks() {
        let mut settings = BrowserSettings {
            bookmarks: vec!["vmux://projects/".into(), "vmux://terminal/".into()],
            ..Default::default()
        };
        let fields = RawRonFields::try_from(r#"(browser: (search_engine: "duckduckgo"))"#).unwrap();
        settings.apply_ron(&fields.0).unwrap();
        assert_eq!(settings.search_engine, "duckduckgo");
        assert_eq!(
            settings.bookmarks,
            vec![
                "vmux://projects/".to_string(),
                "vmux://terminal/".to_string()
            ]
        );
    }

    #[test]
    fn sparse_ron_only_emits_changed_browser_fields() {
        let default = BrowserSettings::default();
        let mut current = default.clone();
        current.search_engine = "kagi".to_string();
        let entries = current.sparse_ron_entries(&default).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "browser");
        assert!(entries[0].1.contains("search_engine: \"kagi\""));
        assert!(!entries[0].1.contains("auto_reject_cookies"));
        assert!(!entries[0].1.contains("bookmarks"));
    }

    #[test]
    fn seed_from_manifests_sorts_bookmarked_pages_by_order() {
        let manifest = FeatureManifest::parse(
            r#"(
                pages: [
                    (name: "b", url: "vmux://b/", title: "B", bookmark: Some(20)),
                    (name: "a", url: "vmux://a/", title: "A", bookmark: Some(10)),
                    (name: "c", url: "vmux://c/", title: "C"),
                ],
            )"#,
        );
        let mut settings = BrowserSettings::default();
        settings.seed_from_manifests(&[&manifest]);
        assert_eq!(settings.bookmarks, vec!["vmux://a/", "vmux://b/"]);
    }
}
