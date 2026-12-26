use bevy_app::{App, Plugin, PostStartup, Startup};
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use moonshine_save::prelude::*;
use std::path::Path;
use std::time::Duration;
use tracing::{error, warn};
use vmux_api::bookmark::{BookmarkFolderSettings, SmartBookmarkFolder};
use vmux_ecs::LayoutStartupSet;
use vmux_ecs::profile::SessionEnvironment;
use vmux_ecs::store::{
    AutoSave, AutoSavePaused, AutoSavePlugin, AutoSavePolicy, SchemaPlugin, State, StorePath,
    StoreWriteRequest, StoreWriteResult, Types,
};
use vmux_ecs::time::BackoffPolicy;
use vmux_ecs::{
    Bookmark, BookmarkOrder, Collapsed, Failure, Folder, Loading, PageMetadata, Pin, Ready, Uuid,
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

pub(super) type BookmarkFilter = Or<(
    With<Pin>,
    With<Bookmark>,
    With<Folder>,
    With<OfferedBookmarkDefaults>,
)>;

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
        source = String::from(LegacyBookmarkScene(source));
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

struct LegacyBookmarkScene(String);

impl LegacyBookmarkScene {
    fn section_bounds(text: &str, label: &str) -> Option<(usize, usize)> {
        let after = text.find(label)? + label.len();
        let open = after + text.get(after..)?.find('{')?;
        let close = Self::matching_delimiter(text, open, '{', '}')?;
        Some((open, close))
    }

    fn matching_delimiter(text: &str, open: usize, open_ch: char, close_ch: char) -> Option<usize> {
        let mut depth = 0usize;
        let mut quoted = false;
        let mut escaped = false;
        for (offset, ch) in text.get(open..)?.char_indices() {
            if quoted {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quoted = false;
                }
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
    }

    fn next_entity_id(entities_body: &str) -> u64 {
        let (mut max_id, mut depth, mut quoted, mut escaped) = (0u64, 0usize, false, false);
        let mut chars = entities_body.char_indices().peekable();
        while let Some((index, ch)) = chars.next() {
            if quoted {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quoted = false;
                }
                continue;
            }
            match ch {
                '"' => quoted = true,
                '{' | '(' | '[' => depth += 1,
                '}' | ')' | ']' => depth = depth.saturating_sub(1),
                c if depth == 0 && c.is_ascii_digit() => {
                    let mut end = index + c.len_utf8();
                    while let Some(&(next_index, next_ch)) = chars.peek() {
                        if !next_ch.is_ascii_digit() {
                            break;
                        }
                        end = next_index + next_ch.len_utf8();
                        chars.next();
                    }
                    if entities_body
                        .get(end..)
                        .is_some_and(|rest| rest.trim_start().starts_with(':'))
                        && let Some(id) = entities_body
                            .get(index..end)
                            .and_then(|digits| digits.parse::<u64>().ok())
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
        let mut source = scene.0;
        let Some((res_open, res_close)) =
            LegacyBookmarkScene::section_bounds(&source, "resources:")
        else {
            return source;
        };
        let key = "\"vmux_bookmark::OfferedBookmarkDefaults\"";
        let Some(key_start) = source
            .get(res_open + 1..res_close)
            .and_then(|body| body.find(key))
            .map(|offset| res_open + 1 + offset)
        else {
            return source;
        };
        let after_key = key_start + key.len();
        let Some(val_open) = source
            .get(after_key..res_close)
            .and_then(|tail| tail.find(':'))
            .and_then(|colon| {
                let after_colon = after_key + colon + 1;
                source
                    .get(after_colon..res_close)?
                    .find('(')
                    .map(|paren| after_colon + paren)
            })
        else {
            return source;
        };
        let Some(val_close) = LegacyBookmarkScene::matching_delimiter(&source, val_open, '(', ')')
        else {
            return source;
        };
        if val_close >= res_close {
            return source;
        }
        let Some(value) = source.get(val_open..=val_close).map(str::to_string) else {
            return source;
        };
        let mut entry_end = val_close + 1;
        if let Some(trailing) = source.get(entry_end..res_close) {
            for (offset, ch) in trailing.char_indices() {
                if ch.is_whitespace() {
                    continue;
                }
                if ch == ',' {
                    entry_end += offset + 1;
                }
                break;
            }
        }
        source.replace_range(key_start..entry_end, "");
        let Some((ent_open, ent_close)) = LegacyBookmarkScene::section_bounds(&source, "entities:")
        else {
            return source;
        };
        let Some(entities_body) = source.get(ent_open + 1..ent_close) else {
            return source;
        };
        let entity_id = LegacyBookmarkScene::next_entity_id(entities_body);
        let entry = format!(
            "\n        {entity_id}: (\n            components: {{\n                \"vmux_bookmark::OfferedBookmarkDefaults\": {value},\n            }},\n        ),"
        );
        source.insert_str(ent_open + 1, &entry);
        source
    }
}

fn spawn(profiles: Query<vmux_ecs::profile::ActiveProfileQuery>, mut commands: Commands) {
    let Ok(profile) = profiles.single() else {
        return;
    };
    let path = profile.directories.0.profile().join("bookmarks.ron");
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
    offered: Query<(), With<OfferedBookmarkDefaults>>,
    mut commands: Commands,
) {
    if SessionEnvironment::is_test() || !path.0.exists() {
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
    let load = match BookmarkFile(&path.0).load() {
        Ok(load) => load,
        Err(error) => {
            error!(path = %path.0.display(), %error, "bookmark load failed");
            let message = error.to_string();
            {
                state.phase = vmux_ecs::store::Phase::Failed;
                state.error = Some(message.clone());
            }
            commands.entity(*store).insert(Failure::new(message));
            return;
        }
    };
    state.phase = vmux_ecs::store::Phase::Materialize;
    commands.entity(*store).insert(Loading);
    commands.trigger_load(load);
}

fn seed_defaults(
    _trigger: On<Loaded>,
    pending: Option<Single<Entity, (With<AutoSave<BookmarkStore>>, With<Loading>)>>,
    mut state: Single<&mut State, With<AutoSave<BookmarkStore>>>,
    offered: Query<(), With<OfferedBookmarkDefaults>>,
    mut commands: Commands,
) {
    let Some(pending) = pending else {
        return;
    };
    state.phase = vmux_ecs::store::Phase::Ready;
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
    pending: Option<Single<(Entity, &StorePath), (With<AutoSave<BookmarkStore>>, With<Loading>)>>,
    mut state: Single<&mut State, With<AutoSave<BookmarkStore>>>,
    offered: Query<(), With<OfferedBookmarkDefaults>>,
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
            state.phase = vmux_ecs::store::Phase::Ready;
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
                state.phase = vmux_ecs::store::Phase::Failed;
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
    request: On<StoreWriteRequest<BookmarkStore>>,
    types: Query<&Types<BookmarkStore>>,
    mut commands: Commands,
) {
    let Ok(types) = types.single() else {
        return;
    };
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
    save.components = types.filter.clone();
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
