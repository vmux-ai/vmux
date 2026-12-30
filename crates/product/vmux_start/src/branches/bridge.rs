use std::marker::PhantomData;
use std::path::PathBuf;
use std::time::Instant;

use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;
use vmux_git::worktree::{CheckoutInfo, WorktreeRegistration};
use vmux_git::{GitTask, RepositorySource};

#[derive(Component)]
pub(super) struct ActiveBranchQuery {
    pub(super) request_id: u64,
    pub(super) project: String,
    pub(super) page_url: Option<String>,
}

#[derive(Component)]
pub(super) struct BranchQuery {
    pub(super) owner: Entity,
    pub(super) request_id: u64,
    pub(super) project: String,
    pub(super) source: RepositorySource,
    pub(super) accepted: Instant,
}

pub(super) struct CurrentRequestCheck<'a, 'w, 's, 'r, 'p>(
    pub(super) &'a Query<'w, 's, (&'r ActiveBranchQuery, Option<&'p PageMetadata>)>,
);

impl CurrentRequestCheck<'_, '_, '_, '_, '_> {
    pub(super) fn is_current(&self, request: &BranchQuery) -> bool {
        self.0.get(request.owner).is_ok_and(|(current, page)| {
            request.request_id == current.request_id
                && request.project == current.project
                && current.page_url.as_deref() == page.map(|page| page.url.as_str())
        })
    }
}

#[derive(Component)]
pub(super) struct BranchRead {
    pub(super) source: RepositorySource,
    pub(super) started: Instant,
}

#[derive(Component)]
pub(super) struct BranchSubscriber(pub(super) Entity);

#[derive(Component)]
pub(super) struct RequestRetired;

#[derive(Component)]
pub(super) struct RequestRefused;

#[derive(Component)]
pub(super) struct ReadRetired;

#[derive(Component)]
pub(super) struct LookupFailure(pub(super) String);

#[derive(Component)]
pub(super) struct BranchTask<T>(pub(super) GitTask<Result<T, String>>);

#[derive(Component)]
pub(super) struct BranchTaskError<T> {
    pub(super) message: String,
    _marker: PhantomData<fn() -> T>,
}

impl<T> From<String> for BranchTaskError<T> {
    fn from(message: String) -> Self {
        Self {
            message,
            _marker: PhantomData,
        }
    }
}

#[derive(Component)]
pub(super) struct DiscoveryOutput {
    pub(super) checkout: CheckoutInfo,
    pub(super) source: RepositorySource,
}

#[derive(Component)]
pub(super) struct Discovered {
    pub(super) checkout: CheckoutInfo,
    pub(super) source: RepositorySource,
}

#[derive(Component)]
pub(super) struct RefsOutput(pub(super) Vec<String>);

#[derive(Component)]
pub(super) struct RegistrationsOutput(pub(super) Vec<WorktreeRegistration>);

#[derive(Component)]
pub(super) struct RefsComplete;

#[derive(Component)]
pub(super) struct RegistrationsComplete;

#[derive(Component)]
pub(super) struct Observation(pub(super) Entity);

#[derive(Component)]
pub(super) struct BranchRef;

#[derive(Component)]
pub(super) struct Registration {
    pub(super) path: PathBuf,
    pub(super) branch: Option<String>,
    pub(super) prunable: bool,
    pub(super) directory: bool,
}
