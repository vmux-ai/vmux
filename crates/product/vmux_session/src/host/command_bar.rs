use std::collections::{HashMap, HashSet};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::chat::{ResumableSessionEntry, ResumableSessions, ResumeListRequest, ResumeSession};
use vmux_api::command_bar::{
    CommandBarResultItem, CommandBarSection, CommandBarUiState, CommandBarUiStatePatch,
};
use vmux_contract::{CommandBarContribution, CommandBarQueryChanged, ContributionActivated};
use vmux_ecs::UiStateWrite;
use vmux_ui::i18n::{TranslationValue, translate, translate_humanized, translate_with};

pub(super) struct CommandBarPlugin;

impl bevy_app::Plugin for CommandBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(query)
            .add_observer(receive)
            .add_observer(activate)
            .add_observer(render_results)
            .add_observer(render_pending);
    }
}

#[derive(Component, Default)]
struct ResumeState {
    request_id: u64,
    filter: String,
    offset: u32,
    total: u32,
    sessions: Vec<ResumableSessionEntry>,
    loading: bool,
    visible: HashMap<String, usize>,
}

#[derive(Component)]
struct ResumeContribution(ResumableSessionEntry);

#[derive(Component)]
struct ResumePending;

#[derive(Component)]
struct ResumeMore(String, usize);

#[derive(EntityEvent)]
struct RenderResumeResults {
    #[event_target]
    target: Entity,
    pending_rank: Option<i32>,
    clear_only: bool,
}

fn query(
    trigger: On<CommandBarQueryChanged>,
    mut states: Query<&mut ResumeState>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Some(ResumeQuery(filter)) = ResumeQuery::try_from(event.query.as_str())
        .ok()
        .filter(|_| event.start)
    else {
        commands.entity(event.target).remove::<ResumeState>();
        commands.trigger(RenderResumeResults {
            target: event.target,
            pending_rank: None,
            clear_only: true,
        });
        return;
    };
    if let Ok(mut state) = states.get_mut(event.target) {
        if state.filter != filter {
            state.visible.clear();
        }
        state.filter = filter.to_string();
        let pending_rank = state.loading.then_some(state.sessions.len() as i32);
        commands.trigger(RenderResumeResults {
            target: event.target,
            pending_rank,
            clear_only: false,
        });
        return;
    }
    commands.entity(event.target).insert(ResumeState {
        request_id: 1,
        filter: filter.to_string(),
        loading: true,
        ..Default::default()
    });
    commands.trigger(RenderResumeResults {
        target: event.target,
        pending_rank: Some(0),
        clear_only: true,
    });
    commands.trigger(vmux_ecs::UiEvent {
        page: event.target,
        payload: ResumeListRequest {
            request_id: 1,
            query: String::new(),
            offset: 0,
        },
    });
}

fn receive(
    trigger: On<UiStateWrite<CommandBarUiState>>,
    mut states: Query<&mut ResumeState>,
    mut commands: Commands,
) {
    let Some(response) =
        <CommandBarUiStatePatch as vmux_api::UiStatePatch<ResumableSessions>>::payload(
            &trigger.event().update,
        )
    else {
        return;
    };
    let target = trigger.event().webview;
    let Ok(mut state) = states.get_mut(target) else {
        return;
    };
    if response.request_id != state.request_id
        || !response.query.is_empty()
        || response.offset != state.offset
    {
        return;
    }
    if response.offset == 0 {
        state.sessions.clone_from(&response.sessions);
    } else {
        state.sessions.extend(response.sessions.clone());
    }
    state.total = response.total;
    let loaded = state.sessions.len() as u32;
    let request_id = state.request_id;
    let done = loaded >= state.total;
    if done {
        state.loading = false;
    } else {
        state.offset = loaded;
        state.loading = true;
    }
    commands.trigger(RenderResumeResults {
        target,
        pending_rank: (!done).then_some(loaded as i32),
        clear_only: false,
    });
    if done {
        return;
    }
    commands.trigger(vmux_ecs::UiEvent {
        page: target,
        payload: ResumeListRequest {
            request_id,
            query: String::new(),
            offset: loaded,
        },
    });
}

fn activate(
    trigger: On<ContributionActivated>,
    contributions: Query<&ResumeContribution>,
    more: Query<&ResumeMore>,
    mut states: Query<&mut ResumeState>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if let Ok(more) = more.get(event.target) {
        let Ok(mut state) = states.get_mut(event.webview) else {
            return;
        };
        let count = state.visible.entry(more.0.clone()).or_insert(more.1);
        *count = count.saturating_add(5);
        commands.trigger(RenderResumeResults {
            target: event.webview,
            pending_rank: None,
            clear_only: false,
        });
        return;
    }
    let Ok(contribution) = contributions.get(event.target) else {
        return;
    };
    let session = &contribution.0;
    commands.trigger(vmux_ecs::UiEvent {
        page: event.webview,
        payload: ResumeSession {
            kind: session.kind.clone(),
            sid: session.sid.clone(),
            cwd: session.cwd.clone(),
            open: None,
        },
    });
}

#[derive(EntityEvent)]
struct RenderResumePending {
    #[event_target]
    target: Entity,
    rank: i32,
}

fn render_pending(trigger: On<RenderResumePending>, mut commands: Commands) {
    for row in 0..7 {
        commands.spawn((
            Name::new(format!("Resume pending row {row}")),
            CommandBarContribution {
                row: CommandBarResultItem {
                    key: format!("resume:pending:{row}"),
                    leading: "\u{21ba}".to_string(),
                    pending: true,
                    disabled: true,
                    ..Default::default()
                },
                rank: trigger.rank.saturating_add(row),
                pre_filtered: true,
                ..Default::default()
            },
            ResumePending,
            ChildOf(trigger.target),
        ));
    }
}

fn render_results(
    trigger: On<RenderResumeResults>,
    states: Query<&ResumeState>,
    existing: Query<
        (Entity, &ChildOf),
        Or<(
            With<ResumeContribution>,
            With<ResumePending>,
            With<ResumeMore>,
        )>,
    >,
    mut commands: Commands,
) {
    let target = trigger.target;
    for (entity, parent) in &existing {
        if parent.parent() == target {
            commands.entity(entity).despawn();
        }
    }
    if !trigger.clear_only
        && let Ok(state) = states.get(target)
    {
        let mut rank = 0i32;
        let mut counts = HashMap::<String, usize>::new();
        let mut emitted = HashMap::<String, usize>::new();
        let mut more_done = HashSet::new();
        let all = Vec::<(CommandBarResultItem, ResumableSessionEntry)>::from(ResumeRows {
            sessions: &state.sessions,
            filter: &state.filter,
        });
        for (_, session) in &all {
            *counts
                .entry(ResumeSection::from(session).status)
                .or_default() += 1;
        }
        for (mut row, session) in all {
            let section = ResumeSection::from(&session);
            let key = section.status;
            let limit = state
                .visible
                .get(&key)
                .copied()
                .unwrap_or(if section.collapsed { 0 } else { 5 });
            let shown = emitted.entry(key.clone()).or_default();
            if *shown >= limit {
                if more_done.insert(key.clone()) {
                    let count = counts[&key];
                    commands.spawn((
                        CommandBarContribution {
                            row: CommandBarResultItem {
                                key: format!("resume:more:{key}"),
                                title: translate("common-show-more"),
                                trailing: count.saturating_sub(limit).to_string(),
                                section: (*shown == 0).then(|| CommandBarSection {
                                    labels: vec![section.label.clone()],
                                    count: count as u32,
                                }),
                                ..Default::default()
                            },
                            rank,
                            close: false,
                            pre_filtered: true,
                            ..Default::default()
                        },
                        ResumeMore(key, limit),
                        ChildOf(target),
                    ));
                    rank += 1;
                }
                continue;
            }
            if *shown == 0 {
                row.section = Some(CommandBarSection {
                    labels: vec![section.label.clone()],
                    count: counts[&key] as u32,
                });
            }
            *shown += 1;
            commands.spawn((
                Name::new(format!("Resume command-bar row: {}", session.sid)),
                CommandBarContribution {
                    row,
                    rank,
                    close: true,
                    pre_filtered: true,
                    ..Default::default()
                },
                ResumeContribution(session),
                ChildOf(target),
            ));
            rank += 1;
        }
    }
    if let Some(rank) = trigger.pending_rank {
        commands.trigger(RenderResumePending { target, rank });
    }
}

struct ResumeQuery<'a>(&'a str);

impl<'a> TryFrom<&'a str> for ResumeQuery<'a> {
    type Error = ();

    fn try_from(query: &'a str) -> Result<Self, Self::Error> {
        let query = query.trim();
        let command = query.strip_prefix('/').ok_or(())?;
        let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
        "resume"
            .starts_with(&name.to_ascii_lowercase())
            .then_some(Self(rest.trim()))
            .ok_or(())
    }
}

#[derive(Clone, PartialEq, Eq)]
struct ResumeSection {
    status: String,
    label: String,
    order: (u8, u32),
    collapsed: bool,
    count: usize,
}

pub(super) struct ResumeRows<'a> {
    pub(super) sessions: &'a [ResumableSessionEntry],
    pub(super) filter: &'a str,
}

impl From<ResumeRows<'_>> for Vec<CommandBarResultItem> {
    fn from(input: ResumeRows<'_>) -> Self {
        Vec::<(CommandBarResultItem, ResumableSessionEntry)>::from(input)
            .into_iter()
            .map(|(row, _)| row)
            .collect()
    }
}

impl From<ResumeRows<'_>> for Vec<(CommandBarResultItem, ResumableSessionEntry)> {
    fn from(input: ResumeRows<'_>) -> Self {
        let needle = input.filter.to_ascii_lowercase();
        let mut groups: Vec<(ResumeSection, Vec<ResumableSessionEntry>)> = Vec::new();
        for session in input.sessions {
            let matched = needle.is_empty()
                || [
                    &session.title,
                    &session.latest,
                    &session.subtitle,
                    &session.agent_name,
                    &session.project,
                    &session.branch,
                    &session.stage_name,
                    &session.runtime,
                ]
                .into_iter()
                .any(|v| v.to_ascii_lowercase().contains(&needle));
            if !matched {
                continue;
            }
            let section = ResumeSection::from(session);
            if let Some((_, entries)) = groups.iter_mut().find(|(held, _)| *held == section) {
                entries.push(session.clone());
            } else {
                groups.push((section, vec![session.clone()]));
            }
        }
        let mut rows = Vec::new();
        groups.sort_by_key(|(section, _)| section.order);
        for (mut section, entries) in groups {
            section.count = entries.len();
            for (index, session) in entries.into_iter().enumerate() {
                let row = CommandBarResultItem::from(ResumeRow {
                    session: &session,
                    section: (index == 0).then_some(&section),
                });
                rows.push((row, session));
            }
        }
        rows
    }
}

impl From<&ResumableSessionEntry> for ResumeSection {
    fn from(session: &ResumableSessionEntry) -> Self {
        Self {
            status: if session.stale {
                "stale".to_string()
            } else if session.stage.is_empty() {
                "recent".to_string()
            } else {
                session.stage.clone()
            },
            label: if session.stale {
                translate("sessions-stale")
            } else if session.stage_name.is_empty() {
                translate("sessions-title")
            } else {
                translate_humanized(&session.stage_name)
            },
            order: if session.stale {
                (3, 0)
            } else {
                (if session.terminal { 2 } else { 0 }, session.stage_order)
            },
            collapsed: session.stale || session.terminal,
            count: 0,
        }
    }
}

struct ResumeRow<'a> {
    session: &'a ResumableSessionEntry,
    section: Option<&'a ResumeSection>,
}

impl From<ResumeRow<'_>> for CommandBarResultItem {
    fn from(ResumeRow { session, section }: ResumeRow<'_>) -> Self {
        let title = session.title.trim();
        let latest = session.latest.trim();
        let preview = if latest.is_empty() || latest == title {
            None
        } else if title.is_empty() {
            Some(latest)
        } else if let Some(remainder) = latest.strip_prefix(title) {
            let remainder = remainder.trim_start_matches(|character: char| {
                character.is_whitespace()
                    || matches!(character, '.' | ':' | '-' | '\u{2014}' | '\u{00b7}' | '|')
            });
            (!remainder.is_empty()).then_some(remainder)
        } else {
            Some(latest)
        };
        Self {
            key: format!("resume:{}:{}", session.kind, session.sid),
            leading: "\u{21ba}".to_string(),
            title: session.title.clone(),
            subtitle: preview.unwrap_or_default().to_string(),
            trailing: String::from(SessionWhen {
                age_seconds: session.age_seconds,
                updated_at: &session.updated_at,
            }),
            badge: if session.stage_name.is_empty() {
                String::new()
            } else {
                translate_humanized(&session.stage_name)
            },
            detail: [
                session.agent_name.as_str(),
                session.project.as_str(),
                session.branch.as_str(),
            ]
            .into_iter()
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
            section: section.map(|section| CommandBarSection {
                labels: vec![section.label.clone()],
                count: section.count as u32,
            }),
            ..Default::default()
        }
    }
}

struct SessionWhen<'a> {
    age_seconds: u64,
    updated_at: &'a str,
}

impl From<SessionWhen<'_>> for String {
    fn from(when: SessionWhen<'_>) -> Self {
        if when.age_seconds >= 86_400 && !when.updated_at.is_empty() {
            return when
                .updated_at
                .split_whitespace()
                .next()
                .unwrap_or(when.updated_at)
                .to_string();
        }
        let (id, count) = match when.age_seconds {
            s if s < 60 => ("resume-age-now", 0),
            s if s < 3_600 => ("resume-age-minutes", s / 60),
            s if s < 86_400 => ("resume-age-hours", s / 3_600),
            s if s < 604_800 => ("resume-age-days", s / 86_400),
            s if s < 2_592_000 => ("resume-age-weeks", s / 604_800),
            s if s < 31_536_000 => ("resume-age-months", s / 2_592_000),
            s => ("resume-age-years", s / 31_536_000),
        };
        if count == 0 {
            return translate(id);
        }
        translate_with(id, &[("count", TranslationValue::Number(count as i64))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::command_bar::OpenId;

    struct ResumePicker {
        app: App,
        view: Entity,
    }

    impl ResumePicker {
        fn loaded() -> Self {
            let mut app = App::new();
            app.add_plugins(CommandBarPlugin);
            let view = app.world_mut().spawn_empty().id();
            let mut picker = Self { app, view };
            picker.query("/resume");
            let mut sessions = Vec::new();
            for (stage, count, terminal, stale) in [
                ("active", 8, false, false),
                ("waiting", 7, false, false),
                ("done", 4, true, false),
                ("old", 4, false, true),
            ] {
                for index in 0..count {
                    sessions.push(ResumableSessionEntry {
                        kind: "session".to_string(),
                        sid: format!("{stage}-{index}"),
                        title: format!("Task {stage} {index}"),
                        stage: stage.to_string(),
                        stage_name: stage.to_string(),
                        stage_order: if stale { index } else { 0 },
                        terminal,
                        stale,
                        ..Default::default()
                    });
                }
            }
            picker
                .app
                .world_mut()
                .trigger(UiStateWrite::<CommandBarUiState>::from_event(
                    picker.view,
                    &ResumableSessions {
                        request_id: 1,
                        total: sessions.len() as u32,
                        sessions,
                        ..Default::default()
                    },
                ));
            picker.app.update();
            picker
        }

        fn query(&mut self, query: &str) {
            self.app.world_mut().trigger(CommandBarQueryChanged {
                target: self.view,
                open_id: OpenId(1),
                query: query.to_string(),
                start: true,
                open: None,
                picker: None,
                numbered: false,
            });
            self.app.update();
        }

        fn rows(&mut self) -> Vec<CommandBarContribution> {
            let mut rows = Vec::new();
            let mut query = self
                .app
                .world_mut()
                .query::<(&ChildOf, &CommandBarContribution)>();
            for (parent, contribution) in query.iter(self.app.world()) {
                if parent.parent() == self.view {
                    rows.push(contribution.clone());
                }
            }
            rows.sort_by_key(|row| row.rank);
            rows
        }

        fn more(&mut self, key: &str) {
            let mut query = self
                .app
                .world_mut()
                .query::<(Entity, &ChildOf, &ResumeMore)>();
            let target = query
                .iter(self.app.world())
                .find(|(_, parent, more)| parent.parent() == self.view && more.0 == key)
                .unwrap()
                .0;
            self.app.world_mut().trigger(ContributionActivated {
                target,
                webview: self.view,
                query: "/resume".to_string(),
                open: None,
            });
            self.app.update();
        }
    }

    #[test]
    fn resume_limits_selectable_rows_and_expands_only_the_requested_status() {
        let mut picker = ResumePicker::loaded();
        let rows = picker.rows();
        assert_eq!(rows.len(), 14);
        let mut totals = Vec::new();
        for row in &rows {
            if let Some(section) = &row.row.section {
                totals.push(section.count);
            }
            assert!(!row.row.pending);
        }
        assert_eq!(totals, vec![8, 7, 4, 4]);
        assert!(
            !rows
                .iter()
                .any(|row| row.row.key == "resume:session:active-5")
        );
        assert!(
            !rows
                .iter()
                .any(|row| row.row.key == "resume:session:done-0")
        );
        assert!(!rows.iter().any(|row| row.row.key == "resume:session:old-0"));
        picker.more("active");
        let rows = picker.rows();
        assert_eq!(rows.len(), 16);
        assert!(
            rows.iter()
                .any(|row| row.row.key == "resume:session:active-7")
        );
        assert!(
            !rows
                .iter()
                .any(|row| row.row.key == "resume:session:waiting-5")
        );
        assert!(!rows.iter().any(|row| row.row.key == "resume:more:active"));
        assert!(
            rows.iter()
                .filter(|row| row.row.key.starts_with("resume:more:"))
                .all(|row| !row.close)
        );
        picker.more("done");
        assert!(
            picker
                .rows()
                .iter()
                .any(|row| row.row.key == "resume:session:done-3")
        );
    }

    #[test]
    fn changing_the_resume_filter_resets_paging_and_keeps_status_counts_accurate() {
        let mut picker = ResumePicker::loaded();
        picker.more("active");
        picker.query("/resume waiting");
        let rows = picker.rows();
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].row.section.as_ref().unwrap().count, 7);
        assert!(rows.iter().all(|row| row.row.key.contains("waiting")));
        picker.query("/resume");
        assert_eq!(picker.rows().len(), 14);
    }
}
