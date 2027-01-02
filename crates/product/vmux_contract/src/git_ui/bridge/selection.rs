use bevy_app::{App, Plugin};
use vmux_ecs::UiEventTriggerPlugin;
use vmux_git::event as headless;

use super::super::contract::{
    BranchCollectionSelectRequest, BranchDiffSelectRequest, BranchFileSelectRequest,
    BranchSelectRequest, CommitSelectRequest, FileGitBranchesRequest, FileSelectRequest,
    KeyRequest, PanelSelectRequest, ShortcutHelpRequest,
};

pub(super) struct SelectionBridgePlugin;

impl Plugin for SelectionBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventTriggerPlugin::<KeyRequest, headless::KeyRequest> {
                map: |page, p| headless::KeyRequest {
                    page,
                    key: p.key.clone(),
                    code: p.code.clone(),
                    modifiers: p.modifiers,
                    repeat: p.repeat,
                },
            },
            UiEventTriggerPlugin::<PanelSelectRequest, headless::PanelSelectRequest> {
                map: |page, p| headless::PanelSelectRequest {
                    page,
                    panel: p.panel,
                },
            },
            UiEventTriggerPlugin::<ShortcutHelpRequest, headless::ShortcutHelpRequest> {
                map: |page, p| headless::ShortcutHelpRequest {
                    page,
                    visible: p.visible,
                },
            },
            UiEventTriggerPlugin::<FileGitBranchesRequest, headless::FileGitBranchesRequest> {
                map: |page, _| headless::FileGitBranchesRequest { page },
            },
            UiEventTriggerPlugin::<FileSelectRequest, headless::FileSelectRequest> {
                map: |page, p| headless::FileSelectRequest {
                    page,
                    path_bytes: p.path_bytes.clone(),
                },
            },
            UiEventTriggerPlugin::<BranchFileSelectRequest, headless::BranchFileSelectRequest> {
                map: |page, p| headless::BranchFileSelectRequest {
                    page,
                    path_bytes: p.path_bytes.clone(),
                },
            },
            UiEventTriggerPlugin::<
                BranchCollectionSelectRequest,
                headless::BranchCollectionSelectRequest,
            > {
                map: |page, p| headless::BranchCollectionSelectRequest {
                    page,
                    collection: p.collection,
                },
            },
            UiEventTriggerPlugin::<BranchSelectRequest, headless::BranchSelectRequest> {
                map: |page, p| headless::BranchSelectRequest {
                    page,
                    reference: p.reference.clone(),
                },
            },
            UiEventTriggerPlugin::<CommitSelectRequest, headless::CommitSelectRequest> {
                map: |page, p| headless::CommitSelectRequest {
                    page,
                    commit: p.commit.clone(),
                },
            },
            UiEventTriggerPlugin::<BranchDiffSelectRequest, headless::BranchDiffSelectRequest> {
                map: |page, _| headless::BranchDiffSelectRequest { page },
            },
        ));
    }
}
