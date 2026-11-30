use self::menu::{
    AgentMenuOpen, BranchMenuOpen, ModelMenuOpen, PaletteMenuCursor, PermissionMenuOpen,
    ProjectMenuOpen,
};
use self::request::{OpenVersion, RequestDelay, RequestGeneration};
use self::rows::PaletteRowsSnapshot;
use crate::{CommandPaletteSurface, CommandRuntimePlugin, ResolvedLocale};
use bevy::prelude::*;
use bevy_cef::prelude::UiEventPlugin;
use std::time::{Duration, Instant};
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandBarUiState, CommandPaletteProjection,
    CommandPaletteRemoveAttachmentRequest, CommandPaletteUiState, HistoryEntry, OpenId, PathEntry,
    PromptRequest,
};
use vmux_api::prompt_media::{
    ChatAttachment, ChatMediaEntry, ChatSubmitAttachment, PromptComposerAttachment,
    PromptMediaOption,
};
use vmux_api::space::ProjectBranch;
use vmux_ecs::UiStateWrite;
use vmux_ecs::launcher::{
    CommandBarContribution, CommandBarQueryChanged, HostsLauncher, RendersLauncherPanel,
};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

mod branch;
mod dispatch;
mod input;
mod media;
mod menu;
mod prompt;
mod request;
mod rows;
mod search;
#[cfg(test)]
mod tests;

pub(super) struct PalettePlugin;

impl Plugin for PalettePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        app.add_plugins(UiEventPlugin::<(CommandPaletteRemoveAttachmentRequest,)>::default())
            .add_plugins((
                menu::MenuPlugin,
                search::PaletteSearchPlugin,
                prompt::PalettePromptPlugin,
                branch::PaletteBranchPlugin,
                media::PaletteMediaPlugin,
                input::PaletteInputPlugin,
                dispatch::PaletteDispatchPlugin,
            ))
            .add_observer(attach_launcher)
            .add_observer(attach_panel)
            .add_systems(PreUpdate, (attach, detach))
            .add_systems(Update, settle_results)
            .add_systems(
                PostUpdate,
                (query, queue_results, rows, project, publish).chain(),
            )
            .add_systems(Last, wake);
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

impl PaletteDraftInput {
    const START_RESULTS_DEBOUNCE: Duration = Duration::from_millis(120);

    fn replace_query(&mut self, query: &str) {
        self.query.clear();
        self.query.push_str(query);
        self.selected = 0;
        self.navigating = false;
        self.input_revision = self.input_revision.wrapping_add(1).max(1);
    }

    fn bump_close_revision(&mut self) {
        self.close_revision = self.close_revision.wrapping_add(1).max(1);
    }

    fn synchronize_results(&mut self, now: Instant) {
        if !self.surface.is_start() {
            self.result_query.clone_from(&self.query);
            self.result_pending = None;
            self.result_due = None;
            return;
        }
        if self.result_query == self.query {
            self.result_pending = None;
            self.result_due = None;
            return;
        }
        if self.result_pending.as_ref() == Some(&self.query) {
            return;
        }
        self.result_pending = Some(self.query.clone());
        self.result_due = Some(now + Self::START_RESULTS_DEBOUNCE);
    }

    fn settle_results(&mut self, now: Instant) -> bool {
        let Some(due) = self.result_due else {
            return false;
        };
        if now < due {
            return false;
        }
        let Some(query) = self.result_pending.take() else {
            self.result_due = None;
            return false;
        };
        self.result_query = query;
        self.result_due = None;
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

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
struct PublishedQuery {
    open_id: OpenId,
    query: String,
    start: bool,
    open: Option<vmux_api::open_target::OpenTarget>,
    picker: Option<vmux_api::command_bar::CommandBarPicker>,
    numbered: bool,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
struct PaletteContributionRows(Vec<Entity>);

impl PaletteContributionRows {
    fn append_matching(
        &mut self,
        contributed: &mut Vec<(Entity, &CommandBarContribution)>,
        projection: &mut CommandPaletteProjection,
        locale: Option<&ResolvedLocale>,
    ) -> Option<usize> {
        contributed.sort_by(|(left_entity, left), (right_entity, right)| {
            left.rank
                .cmp(&right.rank)
                .then_with(|| left.row.title.cmp(&right.row.title))
                .then_with(|| left_entity.cmp(right_entity))
        });
        let mut entities = Vec::with_capacity(contributed.len());
        let mut preferred = None;
        let mut numbered_count = 0;
        for (entity, contribution) in contributed.iter() {
            if contribution.preferred && preferred.is_none() {
                preferred = Some(projection.rows.len());
            }
            if contribution.numbered {
                numbered_count += 1;
            }
            entities.push(*entity);
            let mut row = contribution.row.clone();
            if !contribution.title_message_id.is_empty() {
                row.title = locale.map_or_else(
                    || vmux_ui::i18n::translate(&contribution.title_message_id),
                    |locale| locale.0.translate(&contribution.title_message_id),
                );
            }
            if !contribution.subtitle_message_id.is_empty() {
                row.subtitle = locale.map_or_else(
                    || vmux_ui::i18n::translate(&contribution.subtitle_message_id),
                    |locale| locale.0.translate(&contribution.subtitle_message_id),
                );
            }
            projection.rows.push(row);
        }
        projection.numbered_count = numbered_count;
        if self.0 != entities {
            self.0 = entities;
        }
        preferred
    }
}

#[cfg(test)]
#[derive(Resource, Default)]
struct ProjectionBuilds(u32);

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
    trigger: On<Add, HostsLauncher>,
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
    trigger: On<Add, RendersLauncherPanel>,
    existing: Query<(), With<PaletteSnapshot>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if existing.contains(entity) {
        return;
    }
    commands.entity(entity).insert(PaletteSnapshot::default());
}

fn query(
    mut palettes: Query<(
        Entity,
        &PaletteOpen,
        &PaletteDraftInput,
        &mut PublishedQuery,
    )>,
    mut commands: Commands,
) {
    for (target, opened, input, mut published) in &mut palettes {
        let query = if input.surface.is_start() {
            input.result_query.clone()
        } else {
            input.query.clone()
        };
        let next = PublishedQuery {
            open_id: opened.0.open_id,
            query,
            start: input.surface.is_start(),
            open: opened.0.target,
            picker: opened.0.picker.clone(),
            numbered: opened.0.picker_numbered,
        };
        if *published == next {
            continue;
        }
        *published = next.clone();
        commands.trigger(CommandBarQueryChanged {
            target,
            open_id: next.open_id,
            query: next.query,
            start: next.start,
            open: next.open,
            picker: next.picker,
            numbered: next.numbered,
        });
    }
}

fn rows(
    mut palettes: Query<(
        &PaletteOpen,
        &PaletteDraftInput,
        &PaletteSnapshot,
        &mut PaletteRowsSnapshot,
    )>,
) {
    for (opened, input, snapshot, mut projected) in &mut palettes {
        if !input.surface.is_start() && !opened.0.open_id.is_open() {
            continue;
        }
        if input.open_id != opened.0.open_id || snapshot.open_id != opened.0.open_id {
            continue;
        }
        let next = PaletteRowsSnapshot::build(opened, input, snapshot, &input.result_query);
        if *projected != next {
            *projected = next;
        }
    }
}

type ProjectionTargets<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PaletteOpen,
        &'static mut PaletteDraftInput,
        Option<&'static PaletteMenuCursor>,
        &'static mut PaletteContext,
        &'static mut PaletteSnapshot,
        &'static PaletteRowsSnapshot,
        &'static mut PaletteContributionRows,
        Has<AgentMenuOpen>,
        Has<ModelMenuOpen>,
        Has<PermissionMenuOpen>,
        Has<ProjectMenuOpen>,
        Has<BranchMenuOpen>,
    ),
>;

fn project(
    mut palettes: ProjectionTargets,
    contributions: Query<(Entity, &CommandBarContribution, Option<&ChildOf>)>,
    locale: Option<Res<ResolvedLocale>>,
    #[cfg(test)] mut builds: Option<ResMut<ProjectionBuilds>>,
) {
    for (
        target,
        opened,
        mut input,
        cursor,
        mut context,
        mut snapshot,
        projected_rows,
        mut projected_contributions,
        agent_menu,
        model_menu,
        permission_menu,
        project_menu,
        branch_menu,
    ) in &mut palettes
    {
        if !input.surface.is_start() && !opened.0.open_id.is_open() {
            continue;
        }
        #[cfg(test)]
        if let Some(builds) = builds.as_deref_mut() {
            builds.0 += 1;
        }
        let current = snapshot.bypass_change_detection();
        if input.open_id != opened.0.open_id || current.open_id != opened.0.open_id {
            continue;
        }
        let (mut projection, composer) = projected_rows.project_ui(opened, &input);
        projection.history_recalling = input.history_cursor.is_some();

        let mut contributed: Vec<(Entity, &CommandBarContribution)> = Vec::new();
        for (entity, contribution, parent) in &contributions {
            if parent.is_none_or(|parent| parent.parent() == target)
                && opened.0.picker == contribution.picker
                && !PaletteDraftInput::only_files(&input.result_query)
                && contribution.matches(&input.result_query)
            {
                contributed.push((entity, contribution));
            }
        }
        let preferred = projected_contributions.append_matching(
            &mut contributed,
            &mut projection,
            locale.as_deref(),
        );
        let selected = if projected_contributions.0.is_empty() {
            projected_rows.selected(input.selected)
        } else if !input.navigating {
            preferred.unwrap_or(input.selected.min(projection.rows.len().saturating_sub(1)))
        } else {
            input.selected.min(projection.rows.len().saturating_sub(1))
        };
        if input.selected != selected {
            input.selected = selected;
        }
        projection.selected = selected as u32;
        projection.navigating = input.navigating;
        projection.menus.agent = agent_menu;
        projection.menus.model = model_menu;
        projection.menus.permission = permission_menu;
        projection.menus.project = project_menu;
        projection.menus.branch = branch_menu;
        projection.menu_cursor = cursor.map_or(0, |cursor| cursor.0 as u32);
        projection.input_revision = input.input_revision;
        projection.close_revision = input.close_revision;
        let agent = if !composer.model_agent_key.is_empty() {
            composer.model_agent_key
        } else {
            composer.permission_agent_key
        };
        let next_context = PaletteContext {
            open_id: opened.0.open_id,
            agent,
            cwd: composer.cwd,
            project: composer.project,
        };
        if *context != next_context {
            *context = next_context;
        }
        if current.projection != projection {
            snapshot.projection = projection;
        }
    }
}

fn publish(
    snapshots: Query<(Entity, &PaletteSnapshot), Changed<PaletteSnapshot>>,
    mut commands: Commands,
) {
    for (target, snapshot) in &snapshots {
        let ui_state = CommandPaletteUiState {
            open_id: snapshot.open_id,
            projection: snapshot.projection.clone(),
            completions: snapshot.completions.clone(),
            completions_partial: snapshot.completions_partial,
            completions_total: snapshot.completions_total,
            history: snapshot.history.clone(),
            prompt_history: snapshot.prompt_history.clone(),
            branch_project: snapshot.branch_project.clone(),
            branches: snapshot.branches.clone(),
            media_query: snapshot.media_query.clone(),
            media_entries: snapshot.media_entries.clone(),
            media_options: snapshot.media_options.clone(),
            media_loading: snapshot.media_loading,
            media_selected: snapshot.media_selected,
            attachments: snapshot.attachments.clone(),
            composer_attachments: snapshot.composer_attachments.clone(),
            attachment_sequence: snapshot.attachment_sequence,
        };
        commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
            target, &ui_state,
        ));
    }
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

fn queue_results(mut palettes: Query<(&PaletteOpen, &mut PaletteDraftInput)>) {
    let now = Instant::now();
    for (opened, mut input) in &mut palettes {
        if input.open_id != opened.0.open_id {
            continue;
        }
        input.synchronize_results(now);
    }
}

fn settle_results(mut palettes: Query<&mut PaletteDraftInput>) {
    let now = Instant::now();
    for mut input in &mut palettes {
        input.settle_results(now);
    }
}

fn wake(
    pending: Query<(), With<PendingPaletteRequest>>,
    inputs: Query<&PaletteDraftInput>,
    proxy: Option<Res<bevy::winit::EventLoopProxyWrapper>>,
) {
    if pending.is_empty() && !inputs.iter().any(|input| input.result_due.is_some()) {
        return;
    }
    let Some(proxy) = proxy else {
        return;
    };
    let _ = (**proxy).send_event(bevy::winit::WinitUserEvent::WakeUp);
}
