use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Instant;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{IoTask, PageMetadata};
use vmux_git::worktree::{CheckoutInfo, WorktreeRegistration};
use vmux_git::{GitRuntime, GitTask, RepositorySource};

#[derive(Component)]
pub(super) struct CurrentRequest {
    pub(super) request_id: u64,
    pub(super) project: String,
    pub(super) page_url: Option<String>,
}

#[derive(Component)]
pub(super) struct BranchRequest {
    pub(super) owner: Entity,
    pub(super) request_id: u64,
    pub(super) project: String,
    pub(super) source: RepositorySource,
    pub(super) accepted: Instant,
}

#[derive(SystemParam)]
pub(super) struct BranchRequestCheck<'w, 's> {
    current: Query<'w, 's, (&'static CurrentRequest, Option<&'static PageMetadata>)>,
}

impl BranchRequestCheck<'_, '_> {
    pub(super) fn is_current(&self, request: &BranchRequest) -> bool {
        self.current
            .get(request.owner)
            .is_ok_and(|(current, page)| {
                request.request_id == current.request_id
                    && request.project == current.project
                    && current.page_url.as_deref() == page.map(|page| page.url.as_str())
            })
    }

    pub(super) fn cancel(work: &CancelWork) {
        for task in [&work.discovery, &work.refs, &work.registrations] {
            if let Some(task) = task
                && let Ok(mut task) = task.lock()
            {
                task.cancel();
            }
        }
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

#[derive(Component, Default)]
pub(super) struct CancelWork {
    pub(super) discovery: Option<Arc<Mutex<GitTask<()>>>>,
    pub(super) refs: Option<Arc<Mutex<GitTask<()>>>>,
    pub(super) registrations: Option<Arc<Mutex<GitTask<()>>>>,
}

struct BridgeState<T> {
    result: Option<Result<T, String>>,
    finished: bool,
    waker: Option<Waker>,
}

struct BridgeSignal<T>(Arc<Mutex<BridgeState<T>>>);

impl<T> BridgeSignal<T> {
    fn complete(self, outcome: Result<T, String>) {
        let waker = if let Ok(mut state) = self.0.lock() {
            state.result = Some(outcome);
            state.finished = true;
            state.waker.take()
        } else {
            None
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Drop for BridgeSignal<T> {
    fn drop(&mut self) {
        let waker = if let Ok(mut state) = self.0.lock()
            && !state.finished
        {
            state.finished = true;
            state.waker.take()
        } else {
            None
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

pub(super) struct GitBridge<T> {
    state: Arc<Mutex<BridgeState<T>>>,
    _task: Arc<Mutex<GitTask<()>>>,
}

impl<T: Component> GitBridge<T> {
    pub(super) fn spawn(
        runtime: &GitRuntime,
        run: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Option<(IoTask<T>, Arc<Mutex<GitTask<()>>>)> {
        let state = Arc::new(Mutex::new(BridgeState {
            result: None,
            finished: false,
            waker: None,
        }));
        let signal = BridgeSignal(Arc::clone(&state));
        let task = vmux_git::GitRuntimeOps(runtime).spawn_background(None, move || {
            let signal = signal;
            let outcome = run();
            signal.complete(outcome);
        })?;
        let handle = Arc::new(Mutex::new(task));
        let bridge = Self {
            state,
            _task: Arc::clone(&handle),
        };
        Some((IoTask::spawn(bridge), handle))
    }
}

impl<T> Unpin for GitBridge<T> {}

impl<T> Future for GitBridge<T> {
    type Output = Result<T, String>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let Ok(mut state) = self.state.lock() else {
            return Poll::Ready(Err("Start branch lookup worker failed".into()));
        };
        if state.finished {
            return Poll::Ready(
                state
                    .result
                    .take()
                    .unwrap_or_else(|| Err("Start branch lookup worker failed".into())),
            );
        }
        state.waker = Some(context.waker().clone());
        Poll::Pending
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
