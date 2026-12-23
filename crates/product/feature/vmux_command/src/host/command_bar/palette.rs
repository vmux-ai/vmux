use self::menu::{
    AgentMenuOpen, BranchMenuOpen, ModelMenuOpen, PaletteMenuCursor, PermissionMenuOpen,
    ProjectMenuOpen,
};
#[cfg(test)]
use self::pipeline::ProjectionBuilds;
use self::pipeline::{
    PaletteContributionRows, PalettePipelinePlugin, PaletteProjection, PublishedQuery,
};
use self::request::{OpenVersion, RequestDelay, RequestGeneration};
pub(super) use self::rows::PaletteQuery;
use self::rows::PaletteRowsSnapshot;
use crate::CommandPaletteSurface;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::time::{Duration, Instant};
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandPaletteProjection, CommandPaletteRemoveAttachmentRequest,
    HistoryEntry, OpenId, PathEntry, PromptRequest,
};
use vmux_api::prompt_media::{
    ChatAttachment, ChatMediaEntry, ChatSubmitAttachment, PromptComposerAttachment,
    PromptMediaOption,
};
use vmux_api::space::ProjectBranch;
use vmux_ecs::launcher::{HostsLauncher, RendersLauncherPanel};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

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
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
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
            .add_systems(
                PreUpdate,
                (
                    attach.run_if(
                        any_with_component::<RendersLauncherPanel>
                            .or_else(any_with_component::<HostsLauncher>),
                    ),
                    detach.run_if(any_with_component::<PaletteSnapshot>),
                ),
            )
            .add_systems(
                Update,
                settle_results.run_if(any_with_component::<PaletteDraftInput>),
            )
            .add_systems(
                Last,
                schedule_debounces.run_if(any_with_component::<PaletteDraftInput>),
            );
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

#[derive(SystemParam)]
struct PaletteDrafts<'w, 's> {
    palettes: Query<'w, 's, &'static mut PaletteDraftInput>,
    clock: Option<Res<'w, Clock>>,
}

impl PaletteDrafts<'_, '_> {
    const START_RESULTS_DEBOUNCE: Duration = Duration::from_millis(120);

    fn replace_query(input: &mut PaletteDraftInput, query: &str) {
        input.query.clear();
        input.query.push_str(query);
        input.selected = 0;
        input.navigating = false;
        input.input_revision = input.input_revision.wrapping_add(1).max(1);
    }

    fn bump_close_revision(input: &mut PaletteDraftInput) {
        input.close_revision = input.close_revision.wrapping_add(1).max(1);
    }

    fn synchronize_results(input: &mut PaletteDraftInput, now: Instant) {
        if !input.surface.is_start() {
            input.result_query.clone_from(&input.query);
            input.result_pending = None;
            input.result_due = None;
            return;
        }
        if input.result_query == input.query {
            input.result_pending = None;
            input.result_due = None;
            return;
        }
        if input.result_pending.as_ref() == Some(&input.query) {
            return;
        }
        input.result_pending = Some(input.query.clone());
        input.result_due = Some(now + Self::START_RESULTS_DEBOUNCE);
    }

    fn settle_results(input: &mut PaletteDraftInput, now: Instant) -> bool {
        let Some(due) = input.result_due else {
            return false;
        };
        if now < due {
            return false;
        }
        let Some(query) = input.result_pending.take() else {
            input.result_due = None;
            return false;
        };
        input.result_query = query;
        input.result_due = None;
        true
    }

    fn prompt_request(
        text: &str,
        target_url: &str,
        attachments: &[ChatAttachment],
    ) -> PromptRequest {
        let mut submitted = Vec::with_capacity(attachments.len());
        for attachment in attachments {
            submitted.push(ChatSubmitAttachment::from(attachment));
        }
        PromptRequest {
            text: text.to_string(),
            target_url: (!target_url.is_empty()).then(|| target_url.to_string()),
            attachments: submitted,
        }
    }
}

type NewPalettePages<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        Or<(With<RendersLauncherPanel>, With<HostsLauncher>)>,
        Without<PaletteSnapshot>,
    ),
>;

type DetachedPalettePages<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        With<PaletteSnapshot>,
        Without<RendersLauncherPanel>,
        Without<HostsLauncher>,
    ),
>;

fn attach(pages: NewPalettePages, mut commands: Commands) {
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

fn detach(pages: DetachedPalettePages, mut commands: Commands) {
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
            vmux_ecs::search::State<search::CompletionSearch>,
            vmux_ecs::search::State<search::HistorySearch>,
            prompt::PalettePrompt,
            branch::PaletteBranch,
            media::PaletteMedia,
        )>();
    }
}

#[derive(Component)]
struct PendingPaletteRequest;

fn settle_results(mut drafts: PaletteDrafts) {
    let now = drafts
        .clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for mut input in &mut drafts.palettes {
        PaletteDrafts::settle_results(&mut input, now);
    }
}

fn schedule_debounces(
    inputs: Query<(
        Entity,
        &PaletteDraftInput,
        Option<&Deadline<StartResultsDebounce>>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (entity, input, deadline) in &inputs {
        if let Some(due) = input.result_due {
            if clock.is_some() && deadline.is_none_or(|current| current.at != due) {
                commands
                    .entity(entity)
                    .insert(Deadline::<StartResultsDebounce>::at(due));
            }
        } else if deadline.is_some() {
            commands
                .entity(entity)
                .remove::<Deadline<StartResultsDebounce>>();
        }
    }
}
