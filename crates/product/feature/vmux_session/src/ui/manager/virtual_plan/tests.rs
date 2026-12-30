use std::collections::{HashMap, HashSet};

use dioxus::core::VirtualDom;
use dioxus::prelude::*;
use vmux_session::{SessionSummary, StageSummary};
use vmux_ui::components::manager::ManagerView;

use super::super::SessionCollection;
use super::*;

fn sample_stage(id: &str, name: &str, order: u32, terminal: bool) -> StageSummary {
    StageSummary {
        id: id.into(),
        name: name.into(),
        order,
        terminal,
    }
}

fn sample_session(index: usize, stage: &str) -> SessionSummary {
    SessionSummary {
        id: format!("session-{index}"),
        sid: format!("sid-{index:06}"),
        name: format!("Session Task #{index}"),
        stage: stage.into(),
        runtime: "idle".into(),
        agent: "codex".into(),
        agent_name: "Codex".into(),
        managed: true,
        last_activated_at: 1_700_000_000_000 - (index as i64 * 1_000),
        ..Default::default()
    }
}

#[component]
fn SessionsListFixture(
    groups: Vec<StageGroup>,
    stages: Vec<StageSummary>,
    view: ManagerView,
) -> Element {
    rsx! {
        SessionCollection {
            groups,
            stages,
            view,
        }
    }
}

#[test]
fn virtual_session_list_bounds_dom_for_over_one_thousand_history_sessions() {
    let active_stage = sample_stage("in_progress", "session-stage-active", 10, false);
    let done_stage = sample_stage("done", "session-stage-done", 30, true);
    let active_sessions: Vec<SessionSummary> = (0..600)
        .map(|index| sample_session(index, "in_progress"))
        .collect();
    let done_sessions: Vec<SessionSummary> = (600..1_200)
        .map(|index| sample_session(index, "done"))
        .collect();
    let groups = vec![
        StageGroup {
            stage: active_stage.clone(),
            sessions: active_sessions,
        },
        StageGroup {
            stage: done_stage.clone(),
            sessions: done_sessions,
        },
    ];
    let mut dom = VirtualDom::new_with_props(
        SessionsListFixture,
        SessionsListFixtureProps {
            groups,
            stages: vec![active_stage, done_stage],
            view: ManagerView::List,
        },
    );
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    let mounted_rows = html.matches("data-vmux-virtual-index=").count();
    assert!(html.contains("data-vmux-virtual-list"), "{html}");
    assert!(html.contains("data-vmux-virtual-total=\"1202\""), "{html}");
    assert!(
        mounted_rows > 0 && mounted_rows < 80,
        "expected strictly bounded DOM (< 80 mounted rows) for 1,200 sessions, got {mounted_rows}"
    );
    assert!(html.contains("data-vmux-virtual-sticky=\"true\""), "{html}");
    assert!(html.contains("Session Task #0"), "{html}");
    assert!(!html.contains("Session Task #1199"), "{html}");
}

#[test]
fn virtual_session_board_bounds_dom_per_column_for_one_thousand_sessions() {
    let active_stage = sample_stage("in_progress", "session-stage-active", 10, false);
    let sessions: Vec<SessionSummary> = (0..1_050)
        .map(|index| sample_session(index, "in_progress"))
        .collect();
    let groups = vec![StageGroup {
        stage: active_stage.clone(),
        sessions,
    }];
    let mut dom = VirtualDom::new_with_props(
        SessionsListFixture,
        SessionsListFixtureProps {
            groups,
            stages: vec![active_stage],
            view: ManagerView::Grid,
        },
    );
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    let mounted_rows = html.matches("data-vmux-virtual-index=").count();
    assert!(html.contains("data-vmux-virtual-list"), "{html}");
    assert!(html.contains("data-vmux-virtual-total=\"1050\""), "{html}");
    assert!(
        mounted_rows > 0 && mounted_rows < 40,
        "expected bounded board column DOM (< 40 mounted cards) for 1,050 sessions, got {mounted_rows}"
    );
    assert!(html.contains("Session Task #0"), "{html}");
    assert!(!html.contains("Session Task #1049"), "{html}");
}

#[test]
fn virtual_plan_pins_selected_sessions_and_tracks_sticky_group_headers() {
    let active_stage = sample_stage("in_progress", "session-stage-active", 10, false);
    let done_stage = sample_stage("done", "session-stage-done", 30, true);
    let groups = vec![
        StageGroup {
            stage: active_stage,
            sessions: (0..500)
                .map(|index| sample_session(index, "in_progress"))
                .collect(),
        },
        StageGroup {
            stage: done_stage,
            sessions: (500..1_000)
                .map(|index| sample_session(index, "done"))
                .collect(),
        },
    ];
    let selected = HashSet::from(["session-750".to_string()]);
    let plan = SessionListVirtualPlan::from((
        groups.as_slice(),
        &HashSet::new(),
        &selected,
        None,
        &HashMap::new(),
    ));

    assert_eq!(plan.rows.len(), 1_002);
    assert_eq!(plan.sticky_indices, vec![0, 501]);
    assert_eq!(plan.pinned_indices, vec![752]);
    assert_eq!(
        plan.rows[0]
            .header
            .as_ref()
            .unwrap()
            .presentation
            .archivable
            .len(),
        500
    );
    assert_eq!(
        plan.rows[501]
            .header
            .as_ref()
            .unwrap()
            .presentation
            .archivable
            .len(),
        500
    );
}

#[test]
fn virtual_plan_honors_collapsed_groups_and_preview_expansion() {
    let active_stage = sample_stage("in_progress", "session-stage-active", 10, false);
    let stale_stage = sample_stage("stale", "sessions-stale", 20, false);
    let groups = vec![
        StageGroup {
            stage: active_stage,
            sessions: (0..25)
                .map(|index| sample_session(index, "in_progress"))
                .collect(),
        },
        StageGroup {
            stage: stale_stage,
            sessions: (25..50)
                .map(|index| sample_session(index, "stale"))
                .collect(),
        },
    ];
    let collapsed = HashSet::from(["stale".to_string()]);
    assert!(collapsed.contains("stale"));

    let plan = SessionListVirtualPlan::from((
        groups.as_slice(),
        &collapsed,
        &HashSet::new(),
        Some(5),
        &HashMap::new(),
    ));
    assert_eq!(plan.rows.len(), 1 + 5 + 1 + 1);
    assert_eq!(
        plan.rows[6].show_more.as_ref().map(|more| more.remaining),
        Some(20)
    );
    assert!(plan.rows[7].header.as_ref().unwrap().collapsed);
}
