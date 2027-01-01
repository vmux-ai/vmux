use super::menu::{
    AgentMenuOpen, BranchMenuOpen, ModelMenuOpen, PaletteMenuCursor, PermissionMenuOpen,
    ProjectMenuOpen,
};
use super::rows::{PaletteProjectionInput, PaletteRowsSnapshot};
use super::{DraftResultsSynced, PaletteContext, PaletteDraftInput, PaletteOpen, PaletteSnapshot};
use crate::ResolvedLocale;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::time::Instant;
use vmux_api::command_bar::{
    CommandBarPicker, CommandBarResultItem, CommandBarUiState, CommandPaletteComposer,
    CommandPaletteProjection, CommandPaletteSurface, CommandPaletteUiState, OpenId,
};
use vmux_api::open_target::OpenTarget;
use vmux_ecs::UiStateWrite;
use vmux_ecs::time::Clock;
use vmux_i18n::{LocalizedText, translate};
use vmux_manifest::{CommandBarContribution, CommandBarQueryChanged};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct PaletteProjection;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PipelinePhase {
    Query,
    Rows,
    Project,
    Publish,
}

pub(super) struct PalettePipelinePlugin;

impl Plugin for PalettePipelinePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            (
                PipelinePhase::Query,
                PipelinePhase::Rows,
                PipelinePhase::Project,
                PipelinePhase::Publish,
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            (query, queue_results).chain().in_set(PipelinePhase::Query),
        )
        .add_systems(
            PostUpdate,
            (rows, match_contributions)
                .chain()
                .in_set(PipelinePhase::Rows),
        )
        .add_systems(
            PostUpdate,
            project
                .in_set(PipelinePhase::Project)
                .in_set(PaletteProjection),
        )
        .add_systems(PostUpdate, publish.in_set(PipelinePhase::Publish));
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PublishedQuery {
    open_id: OpenId,
    query: String,
    start: bool,
    open: Option<OpenTarget>,
    picker: Option<CommandBarPicker>,
    numbered: bool,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PaletteContributionRows {
    pub(super) entities: Vec<Entity>,
    rows: Vec<CommandBarResultItem>,
    preferred_offset: Option<usize>,
    numbered_count: u32,
}

#[cfg(test)]
#[derive(Resource, Default)]
pub(super) struct ProjectionBuilds(pub(super) u32);

fn query(
    mut palettes: Populated<
        (
            Entity,
            &PaletteOpen,
            &PaletteDraftInput,
            &mut PublishedQuery,
        ),
        With<PaletteSnapshot>,
    >,
    mut commands: Commands,
) {
    for (target, opened, input, mut published) in &mut palettes {
        let query = if input.surface == CommandPaletteSurface::Start {
            input.result_query.clone()
        } else {
            input.query.clone()
        };
        let next = PublishedQuery {
            open_id: opened.0.open_id,
            query,
            start: input.surface == CommandPaletteSurface::Start,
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

fn queue_results(
    mut palettes: Populated<(&PaletteOpen, &mut PaletteDraftInput), With<PaletteSnapshot>>,
    clock: Option<Res<Clock>>,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (opened, mut input) in &mut palettes {
        if input.open_id != opened.0.open_id {
            continue;
        }
        let _ = DraftResultsSynced::from((&mut *input, now));
    }
}

fn rows(
    mut palettes: Populated<(
        &PaletteOpen,
        &PaletteDraftInput,
        &PaletteSnapshot,
        &mut PaletteRowsSnapshot,
    )>,
) {
    for (opened, input, snapshot, mut projected) in &mut palettes {
        if input.surface != CommandPaletteSurface::Start && !bool::from(opened.0.open_id) {
            continue;
        }
        if input.open_id != opened.0.open_id || snapshot.open_id != opened.0.open_id {
            continue;
        }
        let next =
            PaletteRowsSnapshot::from((opened, input, snapshot, input.result_query.as_str()));
        if *projected != next {
            *projected = next;
        }
    }
}

fn match_contributions(
    mut palettes: Populated<(
        Entity,
        &PaletteOpen,
        &PaletteDraftInput,
        &PaletteSnapshot,
        &mut PaletteContributionRows,
    )>,
    contributions: Query<(Entity, &CommandBarContribution, Option<&ChildOf>)>,
    locales: Query<&ResolvedLocale>,
) {
    let locale = locales.iter().next();
    for (target, opened, input, snapshot, mut projected_contributions) in &mut palettes {
        if input.surface != CommandPaletteSurface::Start && !bool::from(opened.0.open_id) {
            continue;
        }
        if input.open_id != opened.0.open_id || snapshot.open_id != opened.0.open_id {
            continue;
        }
        let result_query = input.result_query.as_str();
        let mut contributed: Vec<(Entity, &CommandBarContribution)> = Vec::new();
        if !result_query.trim_start().starts_with('@') {
            let trimmed = result_query.trim();
            for (entity, contribution, parent) in &contributions {
                if !parent.is_none_or(|parent| parent.parent() == target)
                    || opened.0.picker != contribution.picker
                {
                    continue;
                }
                let matched = if contribution.pre_filtered {
                    true
                } else {
                    let query = if contribution.query_prefix.is_empty() {
                        Some(trimmed)
                    } else {
                        trimmed
                            .strip_prefix(&contribution.query_prefix)
                            .map(str::trim)
                    };
                    query.is_some_and(|query| {
                        let query = query.to_ascii_lowercase();
                        query.is_empty()
                            || contribution.row.title.to_ascii_lowercase().contains(&query)
                            || contribution
                                .row
                                .subtitle
                                .to_ascii_lowercase()
                                .contains(&query)
                            || contribution
                                .keywords
                                .iter()
                                .any(|keyword| keyword.to_ascii_lowercase().contains(&query))
                    })
                };
                if matched {
                    contributed.push((entity, contribution));
                }
            }
        }
        contributed.sort_by(|(left_entity, left), (right_entity, right)| {
            left.rank
                .cmp(&right.rank)
                .then_with(|| left.row.title.cmp(&right.row.title))
                .then_with(|| left_entity.cmp(right_entity))
        });
        let mut next = PaletteContributionRows {
            entities: Vec::with_capacity(contributed.len()),
            rows: Vec::with_capacity(contributed.len()),
            preferred_offset: None,
            numbered_count: 0,
        };
        for (offset, (entity, contribution)) in contributed.iter().enumerate() {
            if contribution.preferred && next.preferred_offset.is_none() {
                next.preferred_offset = Some(offset);
            }
            if contribution.numbered {
                next.numbered_count += 1;
            }
            next.entities.push(*entity);
            let mut row = contribution.row.clone();
            if !contribution.title_message_id.is_empty() {
                row.title = locale.map_or_else(
                    || translate(&contribution.title_message_id),
                    |locale| String::from(LocalizedText(&locale.0, &contribution.title_message_id)),
                );
            }
            if !contribution.subtitle_message_id.is_empty() {
                row.subtitle = locale.map_or_else(
                    || translate(&contribution.subtitle_message_id),
                    |locale| {
                        String::from(LocalizedText(&locale.0, &contribution.subtitle_message_id))
                    },
                );
            }
            next.rows.push(row);
        }
        if *projected_contributions != next {
            *projected_contributions = next;
        }
    }
}

fn project(
    mut palettes: Populated<(
        &PaletteOpen,
        &mut PaletteDraftInput,
        Option<&PaletteMenuCursor>,
        &mut PaletteContext,
        &mut PaletteSnapshot,
        &PaletteRowsSnapshot,
        &PaletteContributionRows,
        Has<AgentMenuOpen>,
        Has<ModelMenuOpen>,
        Has<PermissionMenuOpen>,
        Has<ProjectMenuOpen>,
        Has<BranchMenuOpen>,
    )>,
    #[cfg(test)] mut builds: Option<ResMut<ProjectionBuilds>>,
) {
    for (
        opened,
        mut input,
        cursor,
        mut context,
        mut snapshot,
        projected_rows,
        projected_contributions,
        agent_menu,
        model_menu,
        permission_menu,
        project_menu,
        branch_menu,
    ) in &mut palettes
    {
        if input.surface != CommandPaletteSurface::Start && !bool::from(opened.0.open_id) {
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
        let (mut projection, composer) =
            <(CommandPaletteProjection, CommandPaletteComposer)>::from(PaletteProjectionInput {
                items: &projected_rows.items,
                prompt_targets: &projected_rows.prompt_targets,
                default_target: projected_rows.default_target.as_ref(),
                ghost: &projected_rows.ghost,
                start_prompt_mode: projected_rows.start_prompt_mode,
                numbered: projected_rows.numbered,
                mode: &projected_rows.mode,
                state: &opened.0,
                query: &input.query,
                selected: input.selected,
                navigating: input.navigating,
                surface: input.surface,
            });
        projection.history_recalling = input.history_cursor.is_some();

        let base_len = projection.rows.len();
        projection
            .rows
            .extend(projected_contributions.rows.iter().cloned());
        projection.numbered_count = projected_contributions.numbered_count;
        let preferred = projected_contributions
            .preferred_offset
            .map(|offset| base_len + offset);
        let selected = if projected_contributions.entities.is_empty() {
            input
                .selected
                .min(projected_rows.items.len().saturating_sub(1))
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
    snapshots: Populated<(Entity, &PaletteSnapshot), Changed<PaletteSnapshot>>,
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
