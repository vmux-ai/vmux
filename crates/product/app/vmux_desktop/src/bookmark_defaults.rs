use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_app::bookmark::BookmarkDefaults;
use vmux_browser::BrowserSettings;
use vmux_contract::LayoutStartupSet;

pub struct BookmarkDefaultsSyncPlugin;

impl Plugin for BookmarkDefaultsSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Startup,
            sync.in_set(LayoutStartupSet::Window)
                .before(LayoutStartupSet::Store)
                .run_if(any_with_component::<BookmarkDefaults>),
        )
        .add_systems(Update, sync.run_if(any_with_component::<BookmarkDefaults>));
    }
}

fn sync(
    settings: Query<&BrowserSettings, Changed<BrowserSettings>>,
    mut defaults: Query<&mut BookmarkDefaults>,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    let Ok(mut defaults) = defaults.single_mut() else {
        return;
    };
    let next = BookmarkDefaults {
        urls: settings.bookmarks.clone(),
        folders: settings.bookmark_folders.clone(),
    };
    if *defaults != next {
        *defaults = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::bookmark::BookmarkFolderSettings;
    use vmux_manifest::settings::SettingsSection;

    #[test]
    fn syncs_browser_settings_into_bookmark_defaults_on_startup_and_update() {
        let mut app = App::new();
        app.add_plugins(BookmarkDefaultsSyncPlugin);
        let defaults_entity = app
            .world_mut()
            .spawn((Name::new("Bookmark defaults"), BookmarkDefaults::default()))
            .id();
        app.world_mut().spawn(BrowserSettings {
            bookmarks: vec!["vmux://projects/".into(), "vmux://terminal/".into()],
            bookmark_folders: vec![BookmarkFolderSettings {
                name: "Work".into(),
                smart: None,
            }],
            ..Default::default()
        });

        app.update();

        let defaults = app
            .world()
            .get::<BookmarkDefaults>(defaults_entity)
            .unwrap();
        assert_eq!(
            defaults.urls,
            vec![
                "vmux://projects/".to_string(),
                "vmux://terminal/".to_string()
            ]
        );
        assert_eq!(defaults.folders.len(), 1);
        assert_eq!(defaults.folders[0].name, "Work");

        <BrowserSettings as SettingsSection>::get_mut_in(app.world_mut())
            .unwrap()
            .bookmarks
            .push("vmux://git/".into());
        app.update();

        assert_eq!(
            app.world()
                .get::<BookmarkDefaults>(defaults_entity)
                .unwrap()
                .urls,
            vec![
                "vmux://projects/".to_string(),
                "vmux://terminal/".to_string(),
                "vmux://git/".to_string(),
            ]
        );
    }

    #[test]
    fn skips_sync_cleanly_when_browser_settings_are_absent() {
        let mut app = App::new();
        app.add_plugins(BookmarkDefaultsSyncPlugin);
        let defaults_entity = app
            .world_mut()
            .spawn((Name::new("Bookmark defaults"), BookmarkDefaults::default()))
            .id();

        app.update();

        let defaults = app
            .world()
            .get::<BookmarkDefaults>(defaults_entity)
            .unwrap();
        assert!(defaults.urls.is_empty());
        assert!(defaults.folders.is_empty());
    }
}
