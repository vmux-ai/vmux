use bevy_app::{App, Plugin};
use vmux_contract::git_ui::GitUiBridgePlugin;
use vmux_ecs::UiEventTriggerPlugin;
use vmux_git::review as headless;

use super::contract::{
    ReviewDraftAddRequest, ReviewDraftClearRequest, ReviewDraftRemoveRequest, ReviewSubmitRequest,
    ReviewSyncRequest, ReviewToggleRequest,
};

pub(super) struct GitPageBridgePlugin;

impl Plugin for GitPageBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            GitUiBridgePlugin,
            UiEventTriggerPlugin::<ReviewToggleRequest, headless::ReviewToggleRequest> {
                map: |page, _| headless::ReviewToggleRequest { page },
            },
            UiEventTriggerPlugin::<ReviewSyncRequest, headless::ReviewSyncRequest> {
                map: |page, p| headless::ReviewSyncRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    pr_number: p.pr_number.clone(),
                },
            },
            UiEventTriggerPlugin::<ReviewDraftAddRequest, headless::ReviewDraftAddRequest> {
                map: |page, p| headless::ReviewDraftAddRequest {
                    page,
                    path: p.path.clone(),
                    line: p.line,
                    side: p.side.clone(),
                    body: p.body.clone(),
                },
            },
            UiEventTriggerPlugin::<ReviewDraftRemoveRequest, headless::ReviewDraftRemoveRequest> {
                map: |page, p| headless::ReviewDraftRemoveRequest { page, id: p.id },
            },
            UiEventTriggerPlugin::<ReviewDraftClearRequest, headless::ReviewDraftClearRequest> {
                map: |page, _| headless::ReviewDraftClearRequest { page },
            },
            UiEventTriggerPlugin::<ReviewSubmitRequest, headless::ReviewSubmitRequest> {
                map: |page, p| headless::ReviewSubmitRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    pr_number: p.pr_number.clone(),
                    event: p.event.clone(),
                    summary: p.summary.clone(),
                    extra_comments: p.extra_comments.clone(),
                },
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::{On, ResMut, Resource};
    use vmux_api::BinEvent;
    use vmux_contract::git_ui::{RepositoryRequest, StageRequest};
    use vmux_ecs::{PagePresented, UiIpcPlugin, UiReceiveRaw, UiSurface};
    use vmux_git::event as headless_event;

    use super::*;

    #[derive(Resource, Default)]
    struct Captured {
        repos: Vec<String>,
        stages: Vec<String>,
        drafts: Vec<String>,
    }

    fn record_repo(trigger: On<headless_event::RepositoryRequest>, mut out: ResMut<Captured>) {
        out.repos.push(trigger.event().path.clone());
    }

    fn record_stage(trigger: On<headless_event::StageRequest>, mut out: ResMut<Captured>) {
        out.stages.push(trigger.event().path.clone());
    }

    fn record_draft(trigger: On<headless::ReviewDraftAddRequest>, mut out: ResMut<Captured>) {
        out.drafts.push(trigger.event().body.clone());
    }

    #[test]
    fn git_page_bridge_enforces_permissions_and_forwards_wire_events_to_headless_git() {
        let mut app = App::new();
        app.add_plugins((UiIpcPlugin, GitPageBridgePlugin))
            .init_resource::<Captured>()
            .add_observer(record_repo)
            .add_observer(record_stage)
            .add_observer(record_draft);

        let url = "git:///tmp/repo";
        let mut surface = UiSurface::new(
            "git://",
            "Git",
            &[
                RepositoryRequest::PERMISSION,
                StageRequest::PERMISSION,
                ReviewDraftAddRequest::PERMISSION,
            ],
        )
        .owning_subtree();
        surface.metadata.url = url.to_string();
        let page = app.world_mut().spawn((surface, PagePresented)).id();

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "denied://",
            (1, 1, 1),
            &StageRequest {
                repo_root: "/tmp/repo".into(),
                path: "/tmp/repo/denied.rs".into(),
                path_bytes: b"denied.rs".to_vec(),
            },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            url,
            (1, 1, 1),
            &RepositoryRequest::from("/tmp/repo"),
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            url,
            (1, 1, 1),
            &StageRequest {
                repo_root: "/tmp/repo".into(),
                path: "/tmp/repo/ok.rs".into(),
                path_bytes: b"ok.rs".to_vec(),
            },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            url,
            (1, 1, 1),
            &ReviewDraftAddRequest {
                path: "ok.rs".into(),
                line: 12,
                side: "RIGHT".into(),
                body: "looks good".into(),
            },
        ));
        app.update();

        let captured = app.world().resource::<Captured>();
        assert_eq!(captured.repos, vec!["/tmp/repo".to_string()]);
        assert_eq!(captured.stages, vec!["/tmp/repo/ok.rs".to_string()]);
        assert_eq!(captured.drafts, vec!["looks good".to_string()]);
    }
}
