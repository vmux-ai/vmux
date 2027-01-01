use std::collections::{HashMap, HashSet};
use std::mem;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_path::{BoundedRegular, PathIdentity};
use vmux_time::{Clock, Deadline, DeadlineReached, Instant};

use crate::time::DeadlinePlugin;

use crate::watch::{
    FileWatch, FileWatchBatch, FileWatchEvent, FileWatchEventKind, FileWatchReconciled,
    FileWatchSet, SuppressWatchPath, WatchCoalesce, WatchContentHash, WatchMode, WatchReset,
    WatchSuppression, WatchTargetFile, Watching,
};

use super::normalize::{ATOMIC_RENAME_WINDOW, AtomicSaveTracker, NormalizedEvent, TEMP_SUFFIXES};

const MAX_SUPPRESSION_HASH_BYTES: u64 = 16 * 1024 * 1024;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum WatchPipelineSet {
    Ingest,
    Normalize,
    Process,
    Flush,
}

pub(super) struct WatchPipelinePlugin;

impl Plugin for WatchPipelinePlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query_filtered::<Entity, With<AtomicSaveTracker>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Watch normalize"), AtomicSaveTracker::default()));
        }
        app.add_plugins((
            DeadlinePlugin::<WatchCoalesceWake>::default(),
            DeadlinePlugin::<WatchSuppressionExpiry>::default(),
        ))
        .add_message::<NormalizedEvent>()
        .add_message::<SuppressWatchPath>()
        .add_message::<FileWatchBatch>()
        .add_observer(on_suppress)
        .add_observer(on_suppression_expired)
        .configure_sets(
            Update,
            (
                WatchPipelineSet::Ingest,
                WatchPipelineSet::Normalize,
                WatchPipelineSet::Process,
                WatchPipelineSet::Flush,
            )
                .chain()
                .in_set(FileWatchSet::Receive),
        )
        .add_systems(
            Update,
            (
                (ingest_suppressions, ApplyDeferred)
                    .chain()
                    .in_set(WatchPipelineSet::Ingest),
                normalize_events.in_set(WatchPipelineSet::Normalize),
                route_events.in_set(WatchPipelineSet::Process),
                flush_coalesced.in_set(WatchPipelineSet::Flush),
            ),
        );
    }
}

pub(crate) struct WatchCoalesceWake;

struct WatchSuppressionExpiry;

#[derive(Component, Default)]
pub(crate) struct WatchCoalesceState {
    pub(crate) started_at: Option<Instant>,
    pub(crate) due_at: Option<Instant>,
    pub(crate) paths: HashMap<PathBuf, FileWatchEventKind>,
    pub(crate) need_rescan: bool,
    pub(crate) overflow: bool,
}

#[derive(SystemParam)]
pub(super) struct SuppressionStore<'w, 's> {
    clock: Res<'w, Clock>,
    suppressions: Query<'w, 's, (Entity, &'static mut WatchSuppression)>,
    commands: Commands<'w, 's>,
}

impl SuppressionStore<'_, '_> {
    fn expire_due(&mut self) {
        let now = Instant::from(&*self.clock);
        for (entity, suppression) in &self.suppressions {
            if suppression.expires_at <= now {
                self.commands.entity(entity).try_despawn();
            }
        }
    }

    fn apply(&mut self, request: &SuppressWatchPath) {
        if request.ttl.is_zero() {
            return;
        }
        let path = request.path.clone();
        let expires_at = &*self.clock + request.ttl;
        for (entity, mut existing) in &mut self.suppressions {
            if existing.path == path && existing.author == request.author {
                existing.expires_at = existing.expires_at.max(expires_at);
                existing.content_hash = request.content_hash;
                self.commands
                    .entity(entity)
                    .try_insert(Deadline::<WatchSuppressionExpiry>::from(
                        existing.expires_at,
                    ));
                return;
            }
        }
        self.commands.spawn((
            Name::new("Watch suppression"),
            WatchSuppression {
                path,
                expires_at,
                content_hash: request.content_hash,
                author: request.author,
            },
            Deadline::<WatchSuppressionExpiry>::from(expires_at),
        ));
    }

    fn is_globally_suppressed(&mut self, path: &Path, cache: &mut HashMap<PathBuf, bool>) -> bool {
        if let Some(&suppressed) = cache.get(path) {
            return suppressed;
        }
        let now = Instant::from(&*self.clock);
        let mut suppressed = false;
        let mut stale = Vec::new();
        for (entity, entry) in &self.suppressions {
            if entry.path != path || entry.expires_at <= now || entry.author.is_some() {
                continue;
            }
            match entry.content_hash {
                None => {
                    suppressed = true;
                    break;
                }
                Some(expected) => {
                    match Option::<Vec<u8>>::try_from(BoundedRegular(
                        path,
                        MAX_SUPPRESSION_HASH_BYTES,
                    )) {
                        Ok(Some(bytes)) if WatchContentHash::from(bytes.as_slice()) == expected => {
                            suppressed = true;
                            break;
                        }
                        _ => stale.push(entity),
                    }
                }
            }
        }
        for entity in stale {
            self.commands.entity(entity).try_despawn();
        }
        cache.insert(path.to_path_buf(), suppressed);
        suppressed
    }

    fn is_suppressed_for_watcher(&self, watcher: Entity, path: &Path) -> bool {
        let now = Instant::from(&*self.clock);
        self.suppressions.iter().any(|(_, entry)| {
            entry.path == path && entry.expires_at > now && entry.author == Some(watcher)
        })
    }
}

#[derive(SystemParam)]
pub(super) struct WatchRouter<'w, 's> {
    clock: Res<'w, Clock>,
    watches: Query<
        'w,
        's,
        (
            Entity,
            &'static FileWatch,
            Has<Watching>,
            Option<&'static WatchTargetFile>,
            Option<&'static WatchCoalesce>,
            Option<&'static mut WatchCoalesceState>,
        ),
    >,
    reconciled: MessageWriter<'w, FileWatchReconciled>,
    batches: MessageWriter<'w, FileWatchBatch>,
    commands: Commands<'w, 's>,
}

impl WatchRouter<'_, '_> {
    fn matches_path(
        watch_root: &Path,
        mode: WatchMode,
        target: Option<&WatchTargetFile>,
        candidate: &Path,
    ) -> bool {
        if let Some(target) = target {
            return candidate == PathIdentity::from(&target.0).as_path();
        }
        match mode {
            WatchMode::Recursive => candidate.starts_with(watch_root),
            WatchMode::NonRecursive => {
                candidate == watch_root || candidate.parent() == Some(watch_root)
            }
        }
    }

    fn matches_rescan(
        watch_root: &Path,
        target: Option<&WatchTargetFile>,
        rescan_all: bool,
        rescan_paths: &HashSet<PathBuf>,
    ) -> bool {
        rescan_all
            || rescan_paths.iter().any(|path| {
                watch_root.starts_with(path)
                    || path.starts_with(watch_root)
                    || target.is_some_and(|file| {
                        let resolved = PathIdentity::from(&file.0);
                        resolved.as_path().starts_with(path) || path.starts_with(resolved.as_path())
                    })
            })
    }

    fn record_coalesced(
        clock: &Clock,
        coalesce: &WatchCoalesce,
        state: &mut WatchCoalesceState,
        changes: &[(PathBuf, FileWatchEventKind)],
        need_rescan: bool,
    ) -> Instant {
        let started = *state.started_at.get_or_insert(Instant::from(clock));
        state.need_rescan |= need_rescan;
        for (path, kind) in changes {
            if state.overflow {
                break;
            }
            if let Some(limit) = coalesce.max_paths
                && !state.paths.contains_key(path)
                && state.paths.len() >= limit
            {
                state.paths.clear();
                state.overflow = true;
                break;
            }
            state.paths.insert(path.clone(), *kind);
        }
        let quiet_due = clock + coalesce.window;
        let due = coalesce.max_latency.map_or(quiet_due, |max_latency| {
            quiet_due.min(started.checked_add(max_latency).unwrap_or(quiet_due))
        });
        state.due_at = Some(due);
        due
    }

    fn emit_immediate(
        batches: &mut MessageWriter<FileWatchBatch>,
        watcher: Entity,
        root: PathBuf,
        matched: Vec<(PathBuf, FileWatchEventKind)>,
        need_rescan: bool,
    ) {
        let deduped: HashMap<PathBuf, FileWatchEventKind> = matched.into_iter().collect();
        let mut changes: Vec<(PathBuf, FileWatchEventKind)> = deduped.into_iter().collect();
        changes.sort_by(|left, right| left.0.cmp(&right.0));
        batches.write(FileWatchBatch {
            watcher,
            root,
            changes,
            need_rescan,
            overflow: false,
        });
    }
}

fn on_suppress(trigger: On<SuppressWatchPath>, mut store: SuppressionStore) {
    store.apply(trigger.event());
}

fn on_suppression_expired(
    trigger: On<DeadlineReached<WatchSuppressionExpiry>>,
    mut commands: Commands,
) {
    commands.entity(trigger.entity).try_despawn();
}

fn ingest_suppressions(
    mut requests: MessageReader<SuppressWatchPath>,
    mut store: SuppressionStore,
) {
    store.expire_due();
    let mut merged: HashMap<(PathBuf, Option<Entity>), SuppressWatchPath> = HashMap::new();
    for request in requests.read() {
        let key = (request.path.clone(), request.author);
        merged
            .entry(key)
            .and_modify(|existing| {
                existing.ttl = existing.ttl.max(request.ttl);
                existing.content_hash = request.content_hash.or(existing.content_hash);
            })
            .or_insert_with(|| request.clone());
    }
    for request in merged.values() {
        store.apply(request);
    }
}

fn normalize_events(
    mut events: MessageReader<FileWatchEvent>,
    clock: Res<Clock>,
    mut trackers: Query<&mut AtomicSaveTracker>,
    watches: Query<&FileWatch>,
    mut output: MessageWriter<NormalizedEvent>,
) {
    let Some(mut tracker) = trackers.iter_mut().next() else {
        return;
    };
    let now = Instant::from(&*clock);
    tracker.pending_by_dir.retain(|_, expiries| {
        expiries.retain(|&expires_at| expires_at > now);
        !expiries.is_empty()
    });
    let watched_roots: HashSet<PathBuf> = watches
        .iter()
        .map(|watch| PathBuf::from(PathIdentity::from(&watch.path)))
        .collect();
    for event in events.read() {
        if event.error.is_some() {
            continue;
        }
        let resolved: Vec<PathBuf> = event
            .paths
            .iter()
            .map(|path| PathBuf::from(PathIdentity::from(path)))
            .collect();
        if event.need_rescan {
            output.write(NormalizedEvent {
                paths: resolved,
                kind: event.kind,
                directory_removed: event.directory_removed,
                need_rescan: true,
            });
            continue;
        }
        let expiry = &*clock + ATOMIC_RENAME_WINDOW;
        let (mut kept, mut saw_temp) = (Vec::with_capacity(resolved.len()), false);
        for path in resolved {
            let is_temp = !watched_roots.contains(&path)
                && path
                    .file_name()
                    .and_then(|value| value.to_str())
                    .is_some_and(|name| {
                        (name.starts_with(".tmp") && name.len() >= 7)
                            || name.starts_with(".tmp.")
                            || name.contains(".tmp.")
                            || name.starts_with(".#")
                            || (name.len() >= 3 && name.starts_with('#') && name.ends_with('#'))
                            || name == "4913"
                            || TEMP_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
                    });
            if is_temp {
                saw_temp = true;
                if let Some(parent) = path.parent() {
                    tracker
                        .pending_by_dir
                        .entry(parent.to_path_buf())
                        .or_default()
                        .push(expiry);
                }
            } else {
                kept.push(path);
            }
        }
        if kept.is_empty() {
            continue;
        }
        let is_rename_or_create = matches!(
            event.kind,
            FileWatchEventKind::Renamed | FileWatchEventKind::Created
        );
        let consumed = !saw_temp
            && is_rename_or_create
            && kept.len() == 1
            && kept[0]
                .parent()
                .and_then(|parent| tracker.pending_by_dir.get_mut(parent))
                .is_some_and(|expiries| {
                    let now = Instant::from(&*clock);
                    expiries.retain(|&expires_at| expires_at > now);
                    expiries.pop().is_some()
                });
        let paired_temp = saw_temp || consumed;
        output.write(NormalizedEvent {
            paths: kept,
            kind: if paired_temp && is_rename_or_create {
                FileWatchEventKind::Modified
            } else {
                event.kind
            },
            directory_removed: !paired_temp && event.directory_removed,
            need_rescan: false,
        });
    }
}

fn route_events(
    mut events: MessageReader<NormalizedEvent>,
    mut suppressions: SuppressionStore,
    mut router: WatchRouter,
) {
    let mut removed = HashSet::new();
    let mut rescan_all = false;
    let mut rescan_paths = HashSet::new();
    let mut active_changes: Vec<(PathBuf, FileWatchEventKind)> = Vec::new();
    let mut suppression_cache = HashMap::new();
    for normalized in events.read() {
        if normalized.directory_removed {
            removed.extend(normalized.paths.iter().cloned());
        }
        if normalized.need_rescan {
            if normalized.paths.is_empty() {
                rescan_all = true;
            } else {
                rescan_paths.extend(normalized.paths.iter().cloned());
            }
            continue;
        }
        for path in &normalized.paths {
            if !suppressions.is_globally_suppressed(path, &mut suppression_cache) {
                active_changes.push((path.clone(), normalized.kind));
            }
        }
    }
    if removed.is_empty() && !rescan_all && rescan_paths.is_empty() && active_changes.is_empty() {
        return;
    }
    let mut emitted_rescan = HashSet::new();
    for (entity, watch, watching, target, coalesce, mut state) in &mut router.watches {
        let root = PathBuf::from(PathIdentity::from(&watch.path));
        if watching && removed.iter().any(|path| root.starts_with(path)) {
            router.commands.entity(entity).insert(WatchReset);
        }
        let needs_rescan = WatchRouter::matches_rescan(&root, target, rescan_all, &rescan_paths);
        if watching && needs_rescan && emitted_rescan.insert(root.clone()) {
            router
                .reconciled
                .write(FileWatchReconciled { path: root.clone() });
        }
        let matched: Vec<(PathBuf, FileWatchEventKind)> = active_changes
            .iter()
            .filter(|(path, _)| {
                WatchRouter::matches_path(&root, watch.mode, target, path)
                    && !suppressions.is_suppressed_for_watcher(entity, path)
            })
            .cloned()
            .collect();
        if matched.is_empty() && !needs_rescan {
            continue;
        }
        if let Some(coalesce) = coalesce.filter(|cfg| cfg.window > Duration::ZERO) {
            let mut fresh = state.is_none().then(WatchCoalesceState::default);
            if let Some(target_state) = state.as_deref_mut().or(fresh.as_mut()) {
                let due = WatchRouter::record_coalesced(
                    &router.clock,
                    coalesce,
                    target_state,
                    &matched,
                    needs_rescan,
                );
                if let Some(fresh) = fresh {
                    router.commands.entity(entity).insert(fresh);
                }
                router
                    .commands
                    .entity(entity)
                    .try_insert(Deadline::<WatchCoalesceWake>::from(due));
            }
        } else {
            WatchRouter::emit_immediate(&mut router.batches, entity, root, matched, needs_rescan);
        }
    }
}

fn flush_coalesced(
    clock: Res<Clock>,
    mut pending: Query<(Entity, &FileWatch, &mut WatchCoalesceState)>,
    mut batches: MessageWriter<FileWatchBatch>,
    mut commands: Commands,
) {
    let now = Instant::from(&*clock);
    for (entity, watch, mut state) in &mut pending {
        if state.due_at.is_none_or(|due| now < due) {
            continue;
        }
        let mut changes: Vec<(PathBuf, FileWatchEventKind)> =
            mem::take(&mut state.paths).into_iter().collect();
        changes.sort_by(|left, right| left.0.cmp(&right.0));
        let need_rescan = mem::replace(&mut state.need_rescan, false);
        let overflow = mem::replace(&mut state.overflow, false);
        state.started_at = None;
        state.due_at = None;
        commands
            .entity(entity)
            .try_remove::<Deadline<WatchCoalesceWake>>();
        batches.write(FileWatchBatch {
            watcher: entity,
            root: PathBuf::from(PathIdentity::from(&watch.path)),
            changes,
            need_rescan,
            overflow,
        });
    }
}
