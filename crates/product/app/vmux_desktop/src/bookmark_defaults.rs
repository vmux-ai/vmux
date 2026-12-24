use bevy::prelude::*;
use vmux_app::bookmark::BookmarkDefaults;
use vmux_browser::BrowserSettings;
use vmux_ecs::LayoutStartupSet;

pub struct BookmarkDefaultsSyncPlugin;

impl Plugin for BookmarkDefaultsSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Startup,
            sync.in_set(LayoutStartupSet::Window)
                .before(LayoutStartupSet::Store)
                .run_if(resource_exists::<BookmarkDefaults>)
                .run_if(resource_exists_and_changed::<BrowserSettings>),
        )
        .add_systems(
            Update,
            sync.run_if(resource_exists::<BookmarkDefaults>)
                .run_if(resource_exists_and_changed::<BrowserSettings>),
        );
    }
}

fn sync(settings: Res<BrowserSettings>, mut defaults: ResMut<BookmarkDefaults>) {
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

    #[test]
    fn syncs_browser_settings_into_bookmark_defaults_on_startup_and_update() {
        let mut app = App::new();
        app.init_resource::<BookmarkDefaults>()
            .insert_resource(BrowserSettings {
                bookmarks: vec!["vmux://projects/".into(), "vmux://terminal/".into()],
                bookmark_folders: vec![BookmarkFolderSettings {
                    name: "Work".into(),
                    smart: None,
                }],
                ..Default::default()
            })
            .add_plugins(BookmarkDefaultsSyncPlugin);

        app.update();

        let defaults = app.world().resource::<BookmarkDefaults>();
        assert_eq!(
            defaults.urls,
            vec![
                "vmux://projects/".to_string(),
                "vmux://terminal/".to_string()
            ]
        );
        assert_eq!(defaults.folders.len(), 1);
        assert_eq!(defaults.folders[0].name, "Work");

        app.world_mut()
            .resource_mut::<BrowserSettings>()
            .bookmarks
            .push("vmux://git/".into());
        app.update();

        assert_eq!(
            app.world().resource::<BookmarkDefaults>().urls,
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
        app.init_resource::<BookmarkDefaults>()
            .add_plugins(BookmarkDefaultsSyncPlugin);

        app.update();

        let defaults = app.world().resource::<BookmarkDefaults>();
        assert!(defaults.urls.is_empty());
        assert!(defaults.folders.is_empty());
    }
}
