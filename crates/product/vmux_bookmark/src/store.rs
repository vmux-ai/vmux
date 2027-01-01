use bevy_app::{App, Plugin, PostStartup, Startup};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_ecs::system::Command;
use bevy_reflect::Reflect;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tracing::{error, warn};
use vmux_api::bookmark::{BookmarkFolderSettings, SmartBookmarkFolder};
use vmux_api::icon::StoredPageIcons;
use vmux_contract::LayoutStartupSet;
use vmux_contract::{Bookmark, BookmarkOrder, Folder, Pin};
use vmux_ecs::time::BackoffPolicy;
use vmux_ecs::{Collapsed, Failure, Loading, PageMetadata, Ready, Uuid};
use vmux_profile::SessionEnvironment;
use vmux_store::snapshot::{LoadWorldSnapshot, SaveWorldSnapshot};
use vmux_store::{
    AutoSave, AutoSavePaused, AutoSavePlugin, AutoSavePolicy, FilePath, SchemaPlugin, State, Types,
    WriteOutcome, WriteRequest,
};

mod bootstrap;
mod ranking;
#[cfg(test)]
mod tests;

pub struct BookmarkStorePlugin;

impl Plugin for BookmarkStorePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            SchemaPlugin::<BookmarkStore>::default(),
            AutoSavePlugin::<BookmarkStore>::default(),
            bootstrap::BookmarkBootstrapPlugin,
        ))
        .add_observer(seed_defaults)
        .add_observer(write_snapshot)
        .add_systems(
            Startup,
            (spawn, ApplyDeferred, load_bookmarks_on_startup)
                .chain()
                .after(LayoutStartupSet::Store),
        )
        .add_systems(PostStartup, recover_failed_load);
        let world = app.world_mut();
        if world
            .query::<&BookmarkDefaults>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Bookmark defaults"), BookmarkDefaults::default()));
        }
        if world
            .query::<&OfferedBookmarkDefaults>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Offered bookmark defaults"),
                OfferedBookmarkDefaults::default(),
            ));
        }
    }
}

#[derive(Component, Clone, Default, PartialEq, Eq)]
pub struct BookmarkDefaults {
    pub urls: Vec<String>,
    pub folders: Vec<BookmarkFolderSettings>,
}

#[derive(QueryFilter)]
pub(super) struct BookmarkFilter {
    _entry: Or<(
        With<Pin>,
        With<Bookmark>,
        With<Folder>,
        With<OfferedBookmarkDefaults>,
    )>,
}

#[vmux_store::store(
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

impl TryFrom<&Path> for ApplyBookmarkLoad {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut source = String::try_from(vmux_path::BoundedRegular(path, 16 * 1024 * 1024))?;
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
        source = String::from(LegacyBookmarkScene(source));
        if let Some((normalized, unknown)) = Option::from(StoredPageIcons(&source)) {
            warn!(
                ?unknown,
                "Replacing unavailable bookmark icons while loading"
            );
            source = normalized;
        }
        Ok(Self(LoadWorldSnapshot::<BookmarkFilter>::from((
            path.to_path_buf(),
            source,
        ))))
    }
}

struct LegacyBookmarkScene(String);

impl From<&LegacyBookmarkScene> for u64 {
    fn from(entities: &LegacyBookmarkScene) -> Self {
        let body = entities.0.as_str();
        let (mut max_id, mut depth, mut quoted, mut escaped) = (0u64, 0usize, false, false);
        let mut chars = body.char_indices().peekable();
        while let Some((index, ch)) = chars.next() {
            if quoted {
                (escaped, quoted) = if escaped {
                    (false, true)
                } else {
                    (ch == '\\', ch != '"')
                };
                continue;
            }
            match ch {
                '"' => quoted = true,
                '{' | '(' | '[' => depth += 1,
                '}' | ')' | ']' => depth = depth.saturating_sub(1),
                c if depth == 0 && c.is_ascii_digit() => {
                    let mut end = index + c.len_utf8();
                    while let Some(&(ni, nc)) = chars.peek().filter(|(_, nc)| nc.is_ascii_digit()) {
                        end = ni + nc.len_utf8();
                        chars.next();
                    }
                    if body
                        .get(end..)
                        .is_some_and(|r| r.trim_start().starts_with(':'))
                        && let Some(id) = body.get(index..end).and_then(|d| d.parse::<u64>().ok())
                    {
                        max_id = max_id.max(id);
                    }
                }
                _ => {}
            }
        }
        max_id.saturating_add(1)
    }
}

impl From<LegacyBookmarkScene> for String {
    fn from(scene: LegacyBookmarkScene) -> Self {
        let matching_delimiter = |text: &str, open: usize, open_ch: char, close_ch: char| {
            let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
            for (offset, ch) in text.get(open..)?.char_indices() {
                if quoted {
                    (escaped, quoted) = if escaped {
                        (false, true)
                    } else {
                        (ch == '\\', ch != '"')
                    };
                    continue;
                }
                if ch == '"' {
                    quoted = true;
                } else if ch == open_ch {
                    depth += 1;
                } else if ch == close_ch {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(open + offset);
                    }
                }
            }
            None
        };
        let section_bounds = |text: &str, label: &str| {
            let after = text.find(label)? + label.len();
            let open = after + text.get(after..)?.find('{')?;
            Some((open, matching_delimiter(text, open, '{', '}')?))
        };
        let mut source = scene.0;
        let Some((res_open, res_close)) = section_bounds(&source, "resources:") else {
            return source;
        };
        let key = "\"vmux_bookmark::OfferedBookmarkDefaults\"";
        let Some(key_start) = source
            .get(res_open + 1..res_close)
            .and_then(|b| b.find(key))
            .map(|o| res_open + 1 + o)
        else {
            return source;
        };
        let after_key = key_start + key.len();
        let Some(val_open) = source
            .get(after_key..res_close)
            .and_then(|t| t.find(':'))
            .and_then(|c| {
                let after_colon = after_key + c + 1;
                source
                    .get(after_colon..res_close)?
                    .find('(')
                    .map(|p| after_colon + p)
            })
        else {
            return source;
        };
        let Some(val_close) =
            matching_delimiter(&source, val_open, '(', ')').filter(|&c| c < res_close)
        else {
            return source;
        };
        let Some(value) = source.get(val_open..=val_close).map(str::to_string) else {
            return source;
        };
        let mut entry_end = val_close + 1;
        if let Some((offset, ',')) = source
            .get(entry_end..res_close)
            .and_then(|t| t.char_indices().find(|(_, ch)| !ch.is_whitespace()))
        {
            entry_end += offset + 1;
        }
        source.replace_range(key_start..entry_end, "");
        let Some((ent_open, ent_close)) = section_bounds(&source, "entities:") else {
            return source;
        };
        let Some(entities_body) = source.get(ent_open + 1..ent_close) else {
            return source;
        };
        let entity_id = u64::from(&LegacyBookmarkScene(entities_body.to_string()));
        let entry = format!(
            "\n        {entity_id}: (\n            components: {{\n                \"vmux_bookmark::OfferedBookmarkDefaults\": {value},\n            }},\n        ),"
        );
        source.insert_str(ent_open + 1, &entry);
        source
    }
}

fn spawn(profiles: Query<vmux_profile::ActiveProfileQuery>, mut commands: Commands) {
    let Ok(profile) = profiles.single() else {
        return;
    };
    let path =
        PathBuf::from(vmux_profile::StateDirectory(&profile.directories.0)).join("bookmarks.ron");
    let mut store = commands.spawn((
        Name::new("Bookmark store"),
        AutoSave::<BookmarkStore>::default(),
        FilePath(path),
        AutoSavePolicy {
            retry: BackoffPolicy::from((Duration::from_secs(60), Duration::from_secs(60))),
            ..AutoSavePolicy::IMMEDIATE
        },
    ));
    if SessionEnvironment::from(()).test {
        store.insert(AutoSavePaused);
    }
}

fn load_bookmarks_on_startup(
    store: Single<Entity, With<AutoSave<BookmarkStore>>>,
    mut state: Single<&mut State, With<AutoSave<BookmarkStore>>>,
    path: Single<&FilePath, With<AutoSave<BookmarkStore>>>,
    offered: Query<(), With<OfferedBookmarkDefaults>>,
    mut commands: Commands,
) {
    if SessionEnvironment::from(()).test || !path.0.exists() {
        commands.entity(*store).insert(Ready);
        if offered.is_empty() {
            commands.spawn((
                Name::new("Offered bookmark defaults"),
                OfferedBookmarkDefaults::default(),
            ));
        }
        commands.trigger(SeedBookmarkDefaults);
        return;
    }
    let load = match ApplyBookmarkLoad::try_from(path.0.as_path()) {
        Ok(load) => load,
        Err(error) => {
            error!(path = %path.0.display(), %error, "bookmark load failed");
            let message = error.to_string();
            {
                state.phase = vmux_store::Phase::Failed;
                state.error = Some(message.clone());
            }
            commands.entity(*store).insert(Failure::new(message));
            return;
        }
    };
    state.phase = vmux_store::Phase::Materialize;
    commands.entity(*store).insert(Loading);
    commands.queue(load);
}

fn seed_defaults(
    _trigger: On<BookmarksLoaded>,
    pending: Option<Single<Entity, (With<AutoSave<BookmarkStore>>, With<Loading>)>>,
    mut state: Single<&mut State, With<AutoSave<BookmarkStore>>>,
    offered: Query<(), With<OfferedBookmarkDefaults>>,
    mut commands: Commands,
) {
    let Some(pending) = pending else {
        return;
    };
    state.phase = vmux_store::Phase::Ready;
    commands.entity(*pending).remove::<Loading>().insert(Ready);
    if offered.is_empty() {
        commands.spawn((
            Name::new("Offered bookmark defaults"),
            OfferedBookmarkDefaults::default(),
        ));
    }
    commands.trigger(SeedBookmarkDefaults);
}

fn recover_failed_load(
    pending: Option<Single<(Entity, &FilePath), (With<AutoSave<BookmarkStore>>, With<Loading>)>>,
    mut state: Single<&mut State, With<AutoSave<BookmarkStore>>>,
    offered: Query<(), With<OfferedBookmarkDefaults>>,
    mut commands: Commands,
) {
    let Some(pending) = pending else {
        return;
    };
    let (entity, path) = *pending;
    match vmux_path::AtomicFile::try_from((
        path.0.as_path(),
        16 * 1024 * 1024,
        "ron.restore-failed",
    )) {
        Ok(backup) => {
            warn!(
                path = %path.0.display(),
                backup = %backup.as_ref().display(),
                "bookmark store load did not complete; preserved original file and recovering with defaults"
            );
            state.phase = vmux_store::Phase::Ready;
            commands.entity(entity).remove::<Loading>().insert(Ready);
            if offered.is_empty() {
                commands.spawn((
                    Name::new("Offered bookmark defaults"),
                    OfferedBookmarkDefaults::default(),
                ));
            }
            commands.trigger(SeedBookmarkDefaults);
        }
        Err(error) => {
            error!(
                path = %path.0.display(),
                %error,
                "bookmark store load failed and backup could not be preserved; keeping autosave blocked"
            );
            let message = error.to_string();
            {
                state.phase = vmux_store::Phase::Failed;
                state.error = Some(message.clone());
            }
            commands
                .entity(entity)
                .remove::<Loading>()
                .insert(Failure::new(message));
        }
    }
}

#[derive(Event)]
pub(super) struct SeedBookmarkDefaults;

#[derive(Event)]
struct BookmarksLoaded;

struct ApplyBookmarkLoad(LoadWorldSnapshot<BookmarkFilter>);

impl Command for ApplyBookmarkLoad {
    type Out = ();

    fn apply(self, world: &mut World) {
        match self.0.apply(world) {
            Ok(_) => world.trigger(BookmarksLoaded),
            Err(error) => {
                error!(%error, "bookmark snapshot load failed");
            }
        }
    }
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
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
    request: On<WriteRequest<BookmarkStore>>,
    types: Query<&Types<BookmarkStore>>,
    mut commands: Commands,
) {
    let Ok(types) = types.single() else {
        return;
    };
    if SessionEnvironment::from(()).test {
        commands.trigger(WriteOutcome::<BookmarkStore>::from((
            request.entity,
            request.revision,
            Ok(()),
        )));
        return;
    }
    let save =
        SaveWorldSnapshot::<BookmarkFilter>::from((request.path.clone(), types.filter.clone()));
    commands.queue(WriteSnapshot {
        store: request.entity,
        revision: request.revision,
        save,
    });
}

struct WriteSnapshot {
    store: Entity,
    revision: u64,
    save: SaveWorldSnapshot<BookmarkFilter>,
}

impl Command for WriteSnapshot {
    type Out = ();

    fn apply(self, world: &mut World) {
        let result = self
            .save
            .apply(world)
            .map(|_| ())
            .map_err(|error| error.to_string());
        if let Err(error) = &result {
            error!(%error, "bookmark write failed; retrying with backoff");
        }
        world.trigger(WriteOutcome::<BookmarkStore>::from((
            self.store,
            self.revision,
            result,
        )));
    }
}
