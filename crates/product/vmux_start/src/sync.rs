use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::ProjectDirectoryMatch;
use vmux_api::chat::SlashCommands;
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandBarPromptContext, CommandBarTab, CommandBarUiState, OpenId,
};
use vmux_api::open_target::OpenTarget;
use vmux_api::space::ProjectRow;
use vmux_contract::launcher::HostsLauncher;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::{FocusedSpace, SpaceHierarchy, SpaceOfflineMode};
use vmux_contract::layout::stack::{FocusedStack, LayoutFocus, Stack};
use vmux_contract::layout::surface::{Browser, StackSurface};
use vmux_contract::layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_contract::space::SpaceSelectorProjects;
use vmux_ecs::{KeyboardOwner, PageMetadata, UiStateWrite};
use vmux_git::worktree::RepoInfo;
use vmux_git::{RepoInfoCache, RepoInfoLeaseReleased, RepoInfoSnapshot};
use vmux_i18n::{FormattedText, Locale, LocalizedText, TranslationValue};
use vmux_manifest::command::{
    ClaimedUrl, CommandBarContextSnapshot, CommandBarContribution, CommandBarContributionFilter,
    CommandBarOpenProjection, CommandBarPagesSnapshot, CommandBarProjectRoots,
    CommandBarWorkDirectory, CommandBarWorkSnapshot, ContributedAgentModels, ContributedAgentModes,
    ContributedCommand, ContributedPage, ProjectedCommandBarOpen, ResolvedLocale,
};

use crate::host::{
    CommandBarFocusRequested, GitProjection, ProjectRowsProjection, StartPlugin, StartWorkSynced,
};

pub(crate) struct StartSyncPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct StartSyncSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StartSyncPhase {
    Detect,
    Resolve,
    Prepare,
    Gather,
    Emit,
}

impl Plugin for StartSyncPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                StartSyncPhase::Detect,
                StartSyncPhase::Resolve,
                StartSyncPhase::Prepare,
                StartSyncPhase::Gather,
                StartSyncPhase::Emit,
            )
                .chain()
                .in_set(StartSyncSet),
        )
        .add_systems(Startup, spawn_flags)
        .add_systems(
            Update,
            (detect_contribution_changes, detect_snapshot_changes)
                .chain()
                .in_set(StartSyncPhase::Detect),
        )
        .add_systems(
            Update,
            resolve_launcher_context.in_set(StartSyncPhase::Resolve),
        )
        .add_systems(Update, prepare_launchers.in_set(StartSyncPhase::Prepare))
        .add_systems(Update, gather_launcher_tabs.in_set(StartSyncPhase::Gather))
        .add_systems(Update, emit_launchers.in_set(StartSyncPhase::Emit));
    }
}

#[derive(Component, Default)]
struct StartSyncFlags {
    contributions_changed: bool,
    focus_changed: bool,
    global_changed: bool,
    snapshots_ready: bool,
}

#[derive(Component)]
pub(crate) struct LauncherSyncInput {
    tab: Option<Entity>,
    tab_changed: bool,
    cwd: String,
    projected_rows: Vec<ProjectRow>,
}

#[derive(Component)]
pub(crate) struct PendingLauncherSync {
    tab: Option<Entity>,
    cwd: String,
    focus_requested: bool,
}

#[derive(Component)]
pub(crate) struct GatheredLauncherTabs {
    tabs: Vec<CommandBarTab>,
    locale: Locale,
}

fn spawn_flags(mut commands: Commands) {
    commands.spawn((Name::new("Start sync flags"), StartSyncFlags::default()));
}

fn detect_contribution_changes(
    changed: Query<
        (),
        Or<(
            Changed<ContributedPage>,
            Changed<ContributedCommand>,
            Changed<ClaimedUrl>,
            Changed<ContributedAgentModels>,
            Changed<ContributedAgentModes>,
            Changed<SpaceOfflineMode>,
        )>,
    >,
    mut removed_pages: RemovedComponents<ContributedPage>,
    mut removed_commands: RemovedComponents<ContributedCommand>,
    mut removed_claims: RemovedComponents<ClaimedUrl>,
    mut removed_models: RemovedComponents<ContributedAgentModels>,
    mut removed_modes: RemovedComponents<ContributedAgentModes>,
    mut sync_flags: Single<&mut StartSyncFlags>,
) {
    let page = removed_pages.read().count() > 0;
    let command = removed_commands.read().count() > 0;
    let claim = removed_claims.read().count() > 0;
    let model = removed_models.read().count() > 0;
    let mode = removed_modes.read().count() > 0;
    sync_flags.contributions_changed =
        !changed.is_empty() || page || command || claim || model || mode;
    sync_flags.snapshots_ready = false;
}

fn detect_snapshot_changes(
    focused: FocusedStack,
    context: Single<Ref<CommandBarContextSnapshot>>,
    pages: Single<Ref<CommandBarPagesSnapshot>>,
    projects: Single<Ref<CommandBarProjectRoots>>,
    work: Single<Ref<CommandBarWorkSnapshot>>,
    locales: Query<Ref<ResolvedLocale>>,
    mut sync_flags: Single<&mut StartSyncFlags>,
) {
    let focus_changed = focused.is_changed();
    let projector_changed = context.is_changed()
        || pages.is_changed()
        || projects.is_changed()
        || work.is_changed()
        || locales
            .iter()
            .next()
            .is_some_and(|locale| locale.is_changed());
    sync_flags.focus_changed = focus_changed;
    sync_flags.global_changed =
        sync_flags.contributions_changed || focus_changed || projector_changed;
    sync_flags.snapshots_ready = true;
}

fn resolve_launcher_context(
    mut starts: Populated<
        (
            Entity,
            &PageMetadata,
            Option<Ref<CommandBarWorkDirectory>>,
            Option<&mut LauncherSyncInput>,
        ),
        (
            With<HostsLauncher>,
            Without<crate::StartInlineTransitionView>,
        ),
    >,
    parents: Query<&ChildOf>,
    tabs: Query<(
        Ref<Tab>,
        Option<Ref<TabWorkspace>>,
        Option<Ref<TabWorktree>>,
    )>,
    active_space: FocusedSpace,
    hierarchy: SpaceHierarchy,
    space_rows: Query<&SpaceSelectorProjects>,
    mut commands: Commands,
) {
    for (entity, meta, work_dir, existing_input) in &mut starts {
        if !meta.url.starts_with(StartPlugin::url()) {
            continue;
        }
        let mut current = entity;
        let mut tab = None;
        for _ in 0..32 {
            if tabs.contains(current) {
                tab = Some(current);
                break;
            }
            let Ok(parent) = parents.get(current) else {
                break;
            };
            current = parent.parent();
        }
        let tab_changed = work_dir.as_ref().is_some_and(Ref::is_changed)
            || tab.is_some_and(|tab_entity| {
                tabs.get(tab_entity).is_ok_and(|(tab, ws, wt)| {
                    tab.is_changed()
                        || ws.as_ref().is_some_and(Ref::is_changed)
                        || wt.as_ref().is_some_and(Ref::is_changed)
                })
            });
        let cwd = if let Some(cwd) = work_dir {
            cwd.0.clone()
        } else {
            tab.and_then(|tab_entity| tabs.get(tab_entity).ok())
                .and_then(|(tab, ws, _)| {
                    tab.startup_dir
                        .clone()
                        .or_else(|| ws.as_ref().map(|ws| ws.project_dir.clone()))
                })
                .unwrap_or_default()
        };
        let space = hierarchy.get(entity).or_else(|| active_space.entity());
        let projected_rows = space
            .and_then(|space| space_rows.get(space).ok())
            .map(|projects| projects.0.clone())
            .unwrap_or_default();
        let input = LauncherSyncInput {
            tab,
            tab_changed,
            cwd,
            projected_rows,
        };
        if let Some(mut slot) = existing_input {
            *slot = input;
        } else {
            commands.entity(entity).insert(input);
        }
    }
}

fn prepare_launchers(
    starts: Populated<
        (
            Entity,
            &PageMetadata,
            &LauncherSyncInput,
            Has<StartWorkSynced>,
            Option<Ref<KeyboardOwner>>,
            Option<&GitProjection>,
            Option<&ProjectRowsProjection>,
        ),
        (
            With<HostsLauncher>,
            Without<crate::StartInlineTransitionView>,
        ),
    >,
    mut repo_info: Option<Single<&mut RepoInfoCache>>,
    sync_flags: Single<&StartSyncFlags>,
    mut commands: Commands,
) {
    if !sync_flags.snapshots_ready {
        return;
    }
    let changed = sync_flags.global_changed;
    let focus_changed = sync_flags.focus_changed;
    for (entity, meta, input, synced, keyboard, last_git, last_projects) in &starts {
        if !meta.url.starts_with(StartPlugin::url()) {
            continue;
        }
        let keyboard_target = keyboard.is_some();
        let keyboard_added = keyboard.is_some_and(|owner| owner.is_added());
        let projects_changed =
            last_projects.is_none_or(|projection| projection.0 != input.projected_rows);
        if !keyboard_target && synced && !changed && !projects_changed && !input.tab_changed {
            if let Some(cache) = repo_info.as_mut() {
                let _ = RepoInfoLeaseReleased::from((
                    &mut cache.bypass_change_detection().store,
                    entity,
                ));
            }
            continue;
        }
        let git_info = repo_info.as_mut().and_then(|cache| {
            let cache = cache.bypass_change_detection();
            if input.cwd.is_empty() {
                let _ = RepoInfoLeaseReleased::from((&mut cache.store, entity));
                return None;
            }
            if keyboard_target {
                RepoInfo::try_from((&mut cache.store, entity, Path::new(&input.cwd), true)).ok()
            } else {
                let _ = RepoInfoLeaseReleased::from((&mut cache.store, entity));
                RepoInfoSnapshot::from((&mut cache.store, Path::new(&input.cwd))).0
            }
        });
        let git_changed = last_git.is_none_or(|projection| projection.0 != git_info);
        let focus_requested = keyboard_target && (!synced || keyboard_added || focus_changed);
        if !changed
            && synced
            && !focus_requested
            && !git_changed
            && !projects_changed
            && !input.tab_changed
        {
            continue;
        }
        commands.entity(entity).insert((
            GitProjection(git_info),
            ProjectRowsProjection(input.projected_rows.clone()),
            PendingLauncherSync {
                tab: input.tab,
                cwd: input.cwd.clone(),
                focus_requested,
            },
        ));
    }
}

fn gather_launcher_tabs(
    pending: Populated<(Entity, &PendingLauncherSync)>,
    context: Single<&CommandBarContextSnapshot>,
    locales: Query<&ResolvedLocale>,
    focus: LayoutFocus,
    surfaces: StackSurface,
    pane_children: Query<&Children, With<Pane>>,
    nodes: Query<(
        Has<Stack>,
        Option<&PageMetadata>,
        Has<Browser>,
        Option<&ChildOf>,
    )>,
    mut commands: Commands,
) {
    let locale = locales
        .iter()
        .next()
        .map(|locale| locale.0.clone())
        .unwrap_or_default();
    let space_name = context.label.as_str();
    for (entity, sync) in &pending {
        let mut bar_tabs = Vec::new();
        if let Some(active_tab_e) = sync.tab {
            let (_, _, active_stack) = focus.resolve(sync.tab);
            let active_pane = active_stack.and_then(|stack| {
                nodes
                    .get(stack)
                    .ok()
                    .and_then(|(_, _, _, child_of)| child_of.map(Relationship::get))
            });
            let tab_panes = focus.leaves(active_tab_e);
            for (pane_pos, &pane_e) in tab_panes.iter().enumerate() {
                let is_active_pane = active_pane == Some(pane_e);
                let Ok(children) = pane_children.get(pane_e) else {
                    continue;
                };
                let mut tab_index = 0usize;
                for child in children.iter() {
                    if !nodes.get(child).is_ok_and(|(is_stack, ..)| is_stack) {
                        continue;
                    }
                    let stack_is_active = active_stack == Some(child) && is_active_pane;
                    let pane_number = pane_pos as i64 + 1;
                    let stack_number = tab_index as i64 + 1;
                    let location = if space_name.is_empty() {
                        String::from(FormattedText(
                            &locale,
                            "command-pane-stack-location",
                            &[
                                ("pane", TranslationValue::Number(pane_number)),
                                ("stack", TranslationValue::Number(stack_number)),
                            ],
                        ))
                    } else {
                        String::from(FormattedText(
                            &locale,
                            "command-space-pane-stack-location",
                            &[
                                ("space", TranslationValue::String(space_name)),
                                ("pane", TranslationValue::Number(pane_number)),
                                ("stack", TranslationValue::Number(stack_number)),
                            ],
                        ))
                    };
                    if let Some(browser) = surfaces.current(child)
                        && let Ok((_, Some(meta), true, _)) = nodes.get(browser)
                    {
                        bar_tabs.push(CommandBarTab {
                            title: meta.title.clone(),
                            url: meta.url.clone(),
                            pane_id: pane_e.to_bits(),
                            tab_index: tab_index as u32,
                            is_active: stack_is_active,
                            location: location.clone(),
                        });
                    }
                    tab_index += 1;
                }
            }
        }
        commands.entity(entity).insert(GatheredLauncherTabs {
            tabs: bar_tabs,
            locale: locale.clone(),
        });
    }
}

fn emit_launchers(
    pending: Populated<(
        Entity,
        &PendingLauncherSync,
        &GatheredLauncherTabs,
        &GitProjection,
        &ProjectRowsProjection,
    )>,
    spaces: SpaceHierarchy,
    context: Single<&CommandBarContextSnapshot>,
    pages: Single<&CommandBarPagesSnapshot>,
    projects: Single<&CommandBarProjectRoots>,
    work: Single<&CommandBarWorkSnapshot>,
    contributions: Query<CommandBarContribution, CommandBarContributionFilter>,
    mut commands: Commands,
) {
    for (entity, sync, gathered, git_projection, rows_projection) in &pending {
        let locale = &gathered.locale;
        let mut payload: CommandBarOpenEvent = ProjectedCommandBarOpen::from((
            &contributions,
            CommandBarOpenProjection {
                open_id: OpenId::NONE,
                native_windowed: false,
                context: (**context).clone(),
                url: String::new(),
                pages: (**pages).clone(),
                projects: (**projects).clone(),
                work: (**work).clone(),
                locale: locale.clone(),
                tabs: gathered.tabs.clone(),
                target: Some(OpenTarget::InPlace),
            },
        ))
        .0;
        let base = CommandBarPromptContext {
            slash_commands: SlashCommands::from((false, |key: &str| {
                String::from(LocalizedText(locale, key))
            }))
            .commands,
            space_id: spaces.id(entity).unwrap_or_default(),
            offline_only: spaces.offline_only(entity),
            ..Default::default()
        };
        let git = git_projection.0.as_ref();
        payload.prompt_context = if sync.cwd.is_empty() {
            base
        } else {
            let path = Path::new(&sync.cwd);
            let is_git_repo = git.is_some() || path.join(".git").exists();
            let workspace_name = git
                .map(String::from)
                .or_else(|| {
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .filter(|n| !n.is_empty())
                })
                .unwrap_or_else(|| sync.cwd.clone());
            CommandBarPromptContext {
                workspace_name,
                cwd: sync.cwd.clone(),
                is_git_repo,
                is_worktree: git.is_some_and(|i| i.is_worktree),
                branch: git.map(|i| i.branch.clone()).unwrap_or_default(),
                base_ref: git.map(|i| i.base_ref.clone()).unwrap_or_default(),
                uncommitted: git.map(|i| i.uncommitted).unwrap_or(0),
                ahead: git.map(|i| i.ahead).unwrap_or(0),
                ..base
            }
        };
        let directory = git
            .map(|info| <&Path>::from(info).to_string_lossy().into_owned())
            .unwrap_or_else(|| payload.prompt_context.cwd.clone());
        let mut project_rows = rows_projection.0.clone();
        let selected =
            Option::<&ProjectRow>::from(ProjectDirectoryMatch(&project_rows, &directory))
                .map(|project| project.path.clone());
        for project in &mut project_rows {
            project.is_active = selected.as_ref() == Some(&project.path);
        }
        payload.prompt_context.projects = project_rows;
        commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
            entity, &payload,
        ));
        if sync.focus_requested {
            commands.trigger(CommandBarFocusRequested { webview: entity });
        }
        commands
            .entity(entity)
            .remove::<(PendingLauncherSync, GatheredLauncherTabs)>()
            .try_insert(StartWorkSynced);
    }
}
