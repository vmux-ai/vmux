use self::menu::{
    AgentMenuOpen, BranchMenuOpen, ModelMenuOpen, PaletteMenuCursor, PermissionMenuOpen,
    ProjectMenuOpen,
};
#[cfg(test)]
use self::pipeline::ProjectionBuilds;
use self::pipeline::{
    PaletteContributionRows, PalettePipelinePlugin, PaletteProjection, PublishedQuery,
};
use self::request::{OpenVersion, OpenVersionAcceptFn, RequestDelay, RequestGeneration};
use self::rows::PaletteRowsSnapshot;
pub(super) use self::rows::{PaletteQuery, QueryOpensAtEndFn};
use crate::CommandPaletteSurface;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::time::{Duration, Instant};
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandPaletteProjection, CommandPaletteRemoveAttachmentRequest,
    HistoryEntry, OpenId, PathEntry,
};
use vmux_api::prompt_media::{
    ChatAttachment, ChatMediaEntry, PromptComposerAttachment, PromptMediaOption,
};
use vmux_api::space::ProjectBranch;
use vmux_ecs::search::State as SearchState;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_manifest::command::{HostsLauncher, RendersLauncherPanel};
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;

mod branch;
mod dispatch;
mod input;
mod media;
mod menu;
mod pipeline;
mod prompt;
mod request;
mod rows;
mod search;
#[cfg(test)]
mod tests;

struct StartResultsDebounce;

pub(super) struct MediaRequestDebounce;

pub(super) struct PalettePlugin;

impl Plugin for PalettePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        app.add_plugins(vmux_ecs::UiIpcEventPlugin::<(
            CommandPaletteRemoveAttachmentRequest,
        )>::default())
            .add_plugins((
                DeadlinePlugin::<StartResultsDebounce>::default(),
                DeadlinePlugin::<MediaRequestDebounce>::default(),
                menu::MenuPlugin,
                search::PaletteSearchPlugin,
                prompt::PalettePromptPlugin,
                branch::PaletteBranchPlugin,
                media::PaletteMediaPlugin,
                input::PaletteInputPlugin,
                dispatch::PaletteDispatchPlugin,
                PalettePipelinePlugin,
            ))
            .add_observer(attach_launcher)
            .add_observer(attach_panel)
            .add_systems(PreUpdate, (attach, detach))
            .add_systems(Update, settle_results)
            .add_systems(Last, schedule_debounces);
    }
}

#[derive(Component, Default)]
#[require(
    PaletteOpen,
    PaletteContext,
    PaletteDraftInput,
    PublishedQuery,
    PaletteRowsSnapshot,
    PaletteContributionRows
)]
struct PaletteSnapshot {
    open_id: OpenId,
    projection: CommandPaletteProjection,
    completions: Vec<PathEntry>,
    completions_partial: bool,
    completions_total: u32,
    history: Vec<HistoryEntry>,
    prompt_history: Vec<String>,
    branch_project: String,
    branches: Vec<ProjectBranch>,
    media_query: Option<String>,
    media_entries: Vec<ChatMediaEntry>,
    media_options: Vec<PromptMediaOption>,
    media_loading: bool,
    media_selected: u32,
    attachments: Vec<ChatAttachment>,
    composer_attachments: Vec<PromptComposerAttachment>,
    attachment_sequence: u64,
}

#[derive(Component, Default)]
pub(super) struct PaletteOpen(pub(super) CommandBarOpenEvent);

#[derive(Component, Clone, Default, PartialEq, Eq)]
struct PaletteContext {
    open_id: OpenId,
    agent: String,
    cwd: String,
    project: String,
}

#[derive(Component, Default)]
struct PaletteDraftInput {
    initialized: bool,
    open_id: OpenId,
    query: String,
    surface: CommandPaletteSurface,
    target_url: String,
    selected: usize,
    navigating: bool,
    input_revision: u64,
    close_revision: u64,
    history_cursor: Option<usize>,
    history_scratch: String,
    result_query: String,
    result_pending: Option<String>,
    result_due: Option<Instant>,
}

const START_RESULTS_DEBOUNCE: Duration = Duration::from_millis(120);

struct DraftQueryReplaced;

impl From<(&mut PaletteDraftInput, &str)> for DraftQueryReplaced {
    fn from((input, query): (&mut PaletteDraftInput, &str)) -> Self {
        input.query.clear();
        input.query.push_str(query);
        input.selected = 0;
        input.navigating = false;
        input.input_revision = input.input_revision.wrapping_add(1).max(1);
        Self
    }
}

struct DraftResultsSynced;

impl From<(&mut PaletteDraftInput, Instant)> for DraftResultsSynced {
    fn from((input, now): (&mut PaletteDraftInput, Instant)) -> Self {
        if input.surface != CommandPaletteSurface::Start {
            input.result_query.clone_from(&input.query);
            input.result_pending = None;
            input.result_due = None;
            return Self;
        }
        if input.result_query == input.query {
            input.result_pending = None;
            input.result_due = None;
            return Self;
        }
        if input.result_pending.as_ref() == Some(&input.query) {
            return Self;
        }
        input.result_pending = Some(input.query.clone());
        input.result_due = Some(now + START_RESULTS_DEBOUNCE);
        Self
    }
}

struct DraftResultsSettled;

impl From<(&mut PaletteDraftInput, Instant)> for DraftResultsSettled {
    fn from((input, now): (&mut PaletteDraftInput, Instant)) -> Self {
        let Some(due) = input.result_due else {
            return Self;
        };
        if now < due {
            return Self;
        }
        let Some(query) = input.result_pending.take() else {
            input.result_due = None;
            return Self;
        };
        input.result_query = query;
        input.result_due = None;
        Self
    }
}

fn attach(
    pages: Populated<
        Entity,
        (
            Or<(With<RendersLauncherPanel>, With<HostsLauncher>)>,
            Without<PaletteSnapshot>,
        ),
    >,
    mut commands: Commands,
) {
    for page in &pages {
        commands.entity(page).insert(PaletteSnapshot::default());
    }
}

fn attach_launcher(
    trigger: On<Add<HostsLauncher>>,
    existing: Query<(), With<PaletteSnapshot>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if existing.contains(entity) {
        return;
    }
    commands.entity(entity).insert(PaletteSnapshot::default());
}

fn attach_panel(
    trigger: On<Add<RendersLauncherPanel>>,
    existing: Query<(), With<PaletteSnapshot>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if existing.contains(entity) {
        return;
    }
    commands.entity(entity).insert(PaletteSnapshot::default());
}

fn detach(
    pages: Populated<
        Entity,
        (
            With<PaletteSnapshot>,
            Without<RendersLauncherPanel>,
            Without<HostsLauncher>,
        ),
    >,
    mut commands: Commands,
) {
    for page in &pages {
        let mut page = commands.entity(page);
        page.remove::<(
            PaletteSnapshot,
            PaletteOpen,
            PaletteContext,
            PaletteDraftInput,
            PublishedQuery,
            PaletteRowsSnapshot,
            PaletteContributionRows,
        )>();
        page.remove::<(
            AgentMenuOpen,
            ModelMenuOpen,
            PermissionMenuOpen,
            ProjectMenuOpen,
            BranchMenuOpen,
            PaletteMenuCursor,
        )>();
        page.remove::<(
            search::PaletteSearch,
            SearchState<search::CompletionSearch>,
            SearchState<search::HistorySearch>,
            prompt::PalettePrompt,
            branch::PaletteBranch,
            media::PaletteMedia,
        )>();
    }
}

#[derive(Component)]
struct PendingPalette;

fn settle_results(mut palettes: Populated<&mut PaletteDraftInput>, clock: Option<Res<Clock>>) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for mut input in &mut palettes {
        let _ = DraftResultsSettled::from((&mut *input, now));
    }
}

fn schedule_debounces(
    inputs: Populated<(Entity, &PaletteDraftInput)>,
    clock: Option<Res<Clock>>,
    deadlines: Query<&Deadline<StartResultsDebounce>>,
    mut commands: Commands,
) {
    for (entity, input) in &inputs {
        let current = deadlines.get(entity).ok();
        if let Some(due) = input.result_due {
            if clock.is_some() && current.is_none_or(|deadline| deadline.at != due) {
                commands
                    .entity(entity)
                    .try_insert(Deadline::<StartResultsDebounce>::from(due));
            }
        } else if current.is_some() {
            commands
                .entity(entity)
                .try_remove::<Deadline<StartResultsDebounce>>();
        }
    }
}
