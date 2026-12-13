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
pub(super) use self::rows::PaletteOpenMode;
use self::rows::PaletteRowsSnapshot;
use crate::{CommandPaletteSurface, CommandRuntimePlugin};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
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
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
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
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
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

struct PaletteDraftControl<'a>(&'a mut PaletteDraftInput);

impl PaletteDraftControl<'_> {
    const START_RESULTS_DEBOUNCE: Duration = Duration::from_millis(120);

    fn replace_query(&mut self, query: &str) {
        self.0.query.clear();
        self.0.query.push_str(query);
        self.0.selected = 0;
        self.0.navigating = false;
        self.0.input_revision = self.0.input_revision.wrapping_add(1).max(1);
    }

    fn bump_close_revision(&mut self) {
        self.0.close_revision = self.0.close_revision.wrapping_add(1).max(1);
    }

    fn synchronize_results(&mut self, now: Instant) {
        if !self.0.surface.is_start() {
            self.0.result_query.clone_from(&self.0.query);
            self.0.result_pending = None;
            self.0.result_due = None;
            return;
        }
        if self.0.result_query == self.0.query {
            self.0.result_pending = None;
            self.0.result_due = None;
            return;
        }
        if self.0.result_pending.as_ref() == Some(&self.0.query) {
            return;
        }
        self.0.result_pending = Some(self.0.query.clone());
        self.0.result_due = Some(now + Self::START_RESULTS_DEBOUNCE);
    }

    fn settle_results(&mut self, now: Instant) -> bool {
        let Some(due) = self.0.result_due else {
            return false;
        };
        if now < due {
            return false;
        }
        let Some(query) = self.0.result_pending.take() else {
            self.0.result_due = None;
            return false;
        };
        self.0.result_query = query;
        self.0.result_due = None;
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

fn settle_results(mut palettes: Query<&mut PaletteDraftInput>, clock: Option<Res<Clock>>) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    for mut input in &mut palettes {
        PaletteDraftControl(&mut input).settle_results(now);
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
