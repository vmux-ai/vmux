#[cfg(feature = "host")]
use bevy_app::Update;
use bevy_app::{App, Plugin, PostStartup, Startup};
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use moonshine_save::prelude::*;
use std::path::Path;
use std::time::Duration;
use tracing::{error, warn};
use vmux_api::bookmark::{BookmarkFolderSettings, SmartBookmarkFolder};
use vmux_ecs::profile::SessionEnvironment;
use vmux_ecs::store::{
    AutoSave, AutoSavePaused, AutoSavePlugin, AutoSavePolicy, SchemaPlugin, State, StorePath,
    StoreWriteRequest, StoreWriteResult, Types,
};
use vmux_ecs::time::BackoffPolicy;
use vmux_ecs::{
    Bookmark, BookmarkOrder, Collapsed, Failure, Folder, Loading, PageMetadata, Pin, Ready,
    StatusPlugin, Uuid,
};
use vmux_layout::LayoutStartupSet;

mod bootstrap;
mod ranking;
#[cfg(test)]
mod tests;

pub struct BookmarkStorePlugin;

impl Plugin for BookmarkStorePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<bevy_app::TaskPoolPlugin>() {
            app.add_plugins(bevy_app::TaskPoolPlugin::default());
        }
        if !app.is_plugin_added::<bevy_asset::AssetPlugin>() {
            app.add_plugins(bevy_asset::AssetPlugin::default());
        }
        if !app.is_plugin_added::<StatusPlugin>() {
            app.add_plugins(StatusPlugin);
        }
        app.add_plugins((
            SchemaPlugin::<BookmarkStore>::default(),
            AutoSavePlugin::<BookmarkStore>::default(),
            bootstrap::BookmarkBootstrapPlugin,
        ))
        .init_resource::<BookmarkDefaults>()
        .init_resource::<OfferedBookmarkDefaults>()
        .add_observer(save_on::<SaveWorld<BookmarkFilter>>)
        .add_observer(load_on::<LoadWorld<BookmarkFilter>>)
        .add_observer(seed_defaults)
        .add_observer(write_snapshot)
        .add_systems(
            Startup,
            (spawn, ApplyDeferred, load_bookmarks_on_startup)
                .chain()
                .after(LayoutStartupSet::Store),
        )
        .add_systems(PostStartup, recover_failed_load);
        #[cfg(feature = "host")]
        app.add_systems(
            Startup,
            sync_defaults
                .after(vmux_setting::SettingsLoadSet)
                .before(LayoutStartupSet::Store),
        )
        .add_systems(Update, sync_defaults);
    }
}

#[derive(Resource, Clone, Default, PartialEq, Eq)]
pub struct BookmarkDefaults {
    pub urls: Vec<String>,
    pub folders: Vec<BookmarkFolderSettings>,
}

#[cfg(feature = "host")]
fn sync_defaults(
    document: Option<Res<vmux_setting::SettingsDocument>>,
    mut defaults: ResMut<BookmarkDefaults>,
) {
    let Some(document) = document else {
        return;
    };
    if !document.is_changed() && !document.is_added() {
        return;
    }
    let Some(browser) = document.values.get("browser") else {
        return;
    };
    let urls = browser
        .get("bookmarks")
        .and_then(|value| serde_json::from_value::<Vec<String>>(value.clone()).ok())
        .unwrap_or_default();
    let folders = browser
        .get("bookmark_folders")
        .and_then(|value| serde_json::from_value::<Vec<BookmarkFolderSettings>>(value.clone()).ok())
        .unwrap_or_default();
    let next = BookmarkDefaults { urls, folders };
    if *defaults != next {
        *defaults = next;
    }
}

pub(super) type BookmarkFilter = Or<(With<Pin>, With<Bookmark>, With<Folder>)>;

#[vmux_ecs::store(
    filter = BookmarkFilter,
    track;
    ChildOf,
    Children,
    Name,
    BookmarkOrder,
    Pin,
    Bookmark,
    Folder,
    SmartBookmarkFolder,
    Collapsed,
    Uuid,
    PageMetadata,
    OfferedBookmarkDefaults
)]
pub(super) struct BookmarkStore;

struct BookmarkFile<'a>(&'a Path);

impl BookmarkFile<'_> {
    fn load(&self) -> std::io::Result<LoadWorld<BookmarkFilter>> {
        let mut source = vmux_path::BoundedFile::read_regular_to_string(self.0, 16 * 1024 * 1024)?;
        for (legacy, current) in [
            (
                "vmux_desktop::bookmark_persistence::OfferedBookmarkDefaults",
                "vmux_bookmark::OfferedBookmarkDefaults",
            ),
            ("vmux_core::BookmarkOrder", "vmux_ecs::BookmarkOrder"),
            ("vmux_core::Pin", "vmux_ecs::Pin"),
            ("vmux_core::Bookmark", "vmux_ecs::Bookmark"),
            ("vmux_core::Folder", "vmux_ecs::Folder"),
            ("vmux_core::Collapsed", "vmux_ecs::Collapsed"),
            ("vmux_core::Uuid", "vmux_ecs::Uuid"),
        ] {
            source = source.replace(legacy, current);
        }
        if let Some((normalized, unknown)) = vmux_api::icon::StoredPageIcons(&source).normalize() {
            warn!(
                ?unknown,
                "Replacing unavailable bookmark icons while loading"
            );
            source = normalized;
        }
        Ok(LoadWorld::<BookmarkFilter>::from_stream(
            std::io::Cursor::new(source.into_bytes()),
        ))
    }
}

type BookmarkStoreTypes = Types<BookmarkStore>;

fn spawn(profile: vmux_ecs::profile::CurrentProfile, mut commands: Commands) {
    let path = match profile.paths() {
        Some(paths) => paths.profile().join("bookmarks.ron"),
        None => {
            #[cfg(test)]
            {
                vmux_ecs::profile::ProfilePaths::current()
                    .profile()
                    .join("bookmarks.ron")
            }
            #[cfg(not(test))]
            {
                return;
            }
        }
    };
    let mut store = commands.spawn((
        Name::new("Bookmark store"),
        AutoSave::<BookmarkStore>::default(),
        StorePath::new(path),
        AutoSavePolicy::immediate().with_retry(BackoffPolicy::exponential(
            Duration::from_secs(60),
            Duration::from_secs(60),
        )),
    ));
    if SessionEnvironment::is_test() {
        store.insert(AutoSavePaused);
    }
}

fn load_bookmarks_on_startup(
    store: Single<Entity, With<AutoSave<BookmarkStore>>>,
    mut state: Single<&mut State, With<AutoSave<BookmarkStore>>>,
    path: Single<&StorePath, With<AutoSave<BookmarkStore>>>,
    mut commands: Commands,
) {
    if SessionEnvironment::is_test() || !path.0.exists() {
        commands.entity(*store).insert(Ready);
        commands.trigger(SeedBookmarkDefaults);
        return;
    }
    let load = match BookmarkFile(&path.0).load() {
        Ok(load) => load,
        Err(error) => {
            error!(path = %path.0.display(), %error, "bookmark load failed");
            let message = error.to_string();
            vmux_ecs::store::StateMut(&mut state).fail(message.clone());
            commands.entity(*store).insert(Failure::new(message));
            return;
        }
    };
    vmux_ecs::store::StateMut(&mut state).materialize();
    commands.entity(*store).insert(Loading);
    commands.trigger_load(load);
}

fn seed_defaults(
    _trigger: On<Loaded>,
    pending: Option<Single<Entity, (With<AutoSave<BookmarkStore>>, With<Loading>)>>,
    mut state: Single<&mut State, With<AutoSave<BookmarkStore>>>,
    mut commands: Commands,
) {
    let Some(pending) = pending else {
        return;
    };
    vmux_ecs::store::StateMut(&mut state).ready();
    commands.entity(*pending).remove::<Loading>().insert(Ready);
    commands.trigger(SeedBookmarkDefaults);
}

fn recover_failed_load(
    pending: Option<Single<(Entity, &StorePath), (With<AutoSave<BookmarkStore>>, With<Loading>)>>,
    mut state: Single<&mut State, With<AutoSave<BookmarkStore>>>,
    mut commands: Commands,
) {
    let Some(pending) = pending else {
        return;
    };
    let (entity, path) = *pending;
    match vmux_path::AtomicFile::backup_regular(&path.0, 16 * 1024 * 1024, "ron.restore-failed") {
        Ok(backup) => {
            warn!(
                path = %path.0.display(),
                backup = %backup.display(),
                "bookmark store load did not complete; preserved original file and recovering with defaults"
            );
            vmux_ecs::store::StateMut(&mut state).ready();
            commands.entity(entity).remove::<Loading>().insert(Ready);
            commands.trigger(SeedBookmarkDefaults);
        }
        Err(error) => {
            error!(
                path = %path.0.display(),
                %error,
                "bookmark store load failed and backup could not be preserved; keeping autosave blocked"
            );
            let message = error.to_string();
            vmux_ecs::store::StateMut(&mut state).fail(message.clone());
            commands
                .entity(entity)
                .remove::<Loading>()
                .insert(Failure::new(message));
        }
    }
}

#[derive(Event)]
pub(super) struct SeedBookmarkDefaults;

#[derive(Resource, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Resource)]
#[type_path = "vmux_bookmark"]
pub(super) struct OfferedBookmarkDefaults {
    pub(super) urls: Vec<String>,
    #[reflect(default)]
    pub(super) pin_order_revision: u32,
    #[reflect(default)]
    pub(super) vm_root_revision: u32,
    #[reflect(default)]
    pub(super) folders: Vec<String>,
    #[reflect(default)]
    pub(super) folder_bookmarks: Vec<String>,
}

fn write_snapshot(
    request: On<StoreWriteRequest<BookmarkStore>>,
    types: Res<BookmarkStoreTypes>,
    mut commands: Commands,
) {
    if SessionEnvironment::is_test() {
        commands.trigger(StoreWriteResult::<BookmarkStore>::ok(
            request.entity,
            request.revision,
        ));
        return;
    }
    let temp = match vmux_path::AtomicFile::stage_path(&request.path, "bookmarks.ron") {
        Ok(path) => path,
        Err(error) => {
            error!(%error, "bookmark write staging failed; retrying with backoff");
            commands.trigger(StoreWriteResult::<BookmarkStore>::new(
                request.entity,
                request.revision,
                Err(error.to_string()),
            ));
            return;
        }
    };
    let mut save = SaveWorld::<BookmarkFilter>::into_file(temp.clone());
    vmux_ecs::store::SchemaFilter(&*types).apply(&mut save);
    commands.queue(WriteSnapshot {
        store: request.entity,
        revision: request.revision,
        temp,
        target: request.path.clone(),
        save,
    });
}

struct WriteSnapshot {
    store: Entity,
    revision: u64,
    temp: std::path::PathBuf,
    target: std::path::PathBuf,
    save: SaveWorld<BookmarkFilter>,
}

impl Command for WriteSnapshot {
    type Out = ();

    fn apply(self, world: &mut World) {
        let result = match moonshine_save::save::SaveCommand(self.save).apply(world) {
            Ok(_) => vmux_path::AtomicFile::commit_temp(&self.temp, &self.target)
                .map_err(|error| error.to_string()),
            Err(error) => {
                vmux_path::AtomicFile::remove_temp(&self.temp);
                Err(error.to_string())
            }
        };
        if let Err(error) = &result {
            error!(%error, "bookmark write failed; retrying with backoff");
        }
        world.trigger(StoreWriteResult::<BookmarkStore>::new(
            self.store,
            self.revision,
            result,
        ));
    }
}
