use bevy_app::{App, Plugin};
use vmux_ecs::UiEventTriggerPlugin;
use vmux_git::event as headless;

use super::super::contract::{
    CommitRequest, DiscardRequest, FetchRequest, HunkRequest, PullRequest, PushRequest,
    StageAllRequest, StageRequest, UnstageRequest,
};

pub(super) struct WorkingTreeBridgePlugin;

impl Plugin for WorkingTreeBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventTriggerPlugin::<StageRequest, headless::StageRequest> {
                map: |page, p| headless::StageRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    path: p.path.clone(),
                    path_bytes: p.path_bytes.clone(),
                },
            },
            UiEventTriggerPlugin::<UnstageRequest, headless::UnstageRequest> {
                map: |page, p| headless::UnstageRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    path: p.path.clone(),
                    path_bytes: p.path_bytes.clone(),
                },
            },
            UiEventTriggerPlugin::<DiscardRequest, headless::DiscardRequest> {
                map: |page, p| headless::DiscardRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    path: p.path.clone(),
                    path_bytes: p.path_bytes.clone(),
                },
            },
            UiEventTriggerPlugin::<CommitRequest, headless::CommitRequest> {
                map: |page, p| headless::CommitRequest {
                    page,
                    path: p.path.clone(),
                    message: p.message.clone(),
                },
            },
            UiEventTriggerPlugin::<FetchRequest, headless::FetchRequest> {
                map: |page, p| headless::FetchRequest {
                    page,
                    path: p.path.clone(),
                },
            },
            UiEventTriggerPlugin::<PullRequest, headless::PullRequest> {
                map: |page, p| headless::PullRequest {
                    page,
                    path: p.path.clone(),
                },
            },
            UiEventTriggerPlugin::<PushRequest, headless::PushRequest> {
                map: |page, p| headless::PushRequest {
                    page,
                    path: p.path.clone(),
                },
            },
            UiEventTriggerPlugin::<StageAllRequest, headless::StageAllRequest> {
                map: |page, p| headless::StageAllRequest {
                    page,
                    path: p.path.clone(),
                },
            },
            UiEventTriggerPlugin::<HunkRequest, headless::HunkRequest> {
                map: |page, p| headless::HunkRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                    path: p.path.clone(),
                    path_bytes: p.path_bytes.clone(),
                    hunk: p.hunk,
                    accept: p.accept,
                },
            },
        ));
    }
}
