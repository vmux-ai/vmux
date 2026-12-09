use std::path::{Path, PathBuf};

use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::VmuxRoute;
use vmux_ecs::page::HostHistory;
use vmux_ecs::{PageIdentity, PageMetadata, UiStateWrite};
use vmux_git::RepoInfoCache;
use vmux_git::worktree::RepoInfo;

use crate::NavigationState;
use crate::cef::Browser;
use crate::event::{AddressParts, StackNavigationState, StackRow};
use crate::hosted_page::StackSurface;
use crate::pane::Zoomed;
use crate::presentation::Retiring;
use crate::projection::{LayoutUiProjectionSet, StackProjection};
use crate::stack::{FocusedStack, Stack};
use crate::state::LayoutUiState;

use super::{LayoutProjection, PagePresentation};

pub(super) struct StacksPlugin;

impl Plugin for StacksPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, push.in_set(LayoutUiProjectionSet::Source));
    }
}

#[derive(SystemParam)]
struct AddressRoots<'w, 's> {
    repos: Option<Single<'w, 's, &'static mut RepoInfoCache>>,
}

impl AddressRoots<'_, '_> {
    fn resolve(&mut self, url: &str, title: &str) -> AddressParts {
        let Some(path) = vmux_path::FileUrl::parse(url).and_then(|url| url.path()) else {
            return match VmuxRoute::parse(url).is_some() {
                true => AddressParts::internal(url),
                false => AddressParts::web(url, title),
            };
        };
        if let Some(info) = self.checkout_of(&path) {
            return AddressParts::in_repo(&path, &info.repo_root, &info.name, &info.branch);
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        AddressParts::on_disk(&path, &home)
    }

    fn checkout_of(&mut self, path: &Path) -> Option<RepoInfo> {
        let dir = match path.is_dir() {
            true => path,
            false => path.parent()?,
        };
        vmux_git::RepoInfoCacheMut(self.repos.as_mut()?.bypass_change_detection()).snapshot(dir)
    }

    fn row(
        &mut self,
        metadata: &PageMetadata,
        identity: Option<&PageIdentity>,
        active: bool,
    ) -> StackRow {
        let title = PagePresentation::title(metadata, identity);
        StackRow {
            address: self.resolve(&metadata.url, &title),
            title,
            url: metadata.url.clone(),
            icon: metadata.icon.clone(),
            is_active: active,
            bg_color: metadata.bg_color.clone(),
        }
    }
}

#[derive(SystemParam)]
struct NavigationRows<'w, 's> {
    browsers: Query<
        'w,
        's,
        (
            Entity,
            &'static PageMetadata,
            &'static ChildOf,
            Option<&'static NavigationState>,
            Option<&'static HostHistory>,
            Option<&'static PageIdentity>,
        ),
        With<Browser>,
    >,
    stacks: Query<
        'w,
        's,
        (&'static PageMetadata, Option<&'static HostHistory>),
        (With<Stack>, Without<Retiring>),
    >,
    zoomed: Query<'w, 's, (), With<Zoomed>>,
    focus: FocusedStack<'w, 's>,
    surfaces: StackSurface<'w, 's>,
    retiring: Query<'w, 's, (), With<Retiring>>,
    parents: Query<'w, 's, &'static ChildOf>,
    roots: AddressRoots<'w, 's>,
}

impl NavigationRows<'_, '_> {
    fn snapshot(&mut self) -> StackNavigationState {
        let active = self
            .focus
            .stack
            .filter(|stack| self.stacks.contains(*stack));
        let mut rows = Vec::new();
        let mut can_go_back = false;
        let mut can_go_forward = false;
        let mut found = false;
        if let Some(active_stack) = active {
            for (browser, metadata, parent, navigation, history, identity) in &self.browsers {
                let stack = parent.get();
                if self.retiring.contains(stack) || !self.surfaces.is_current(stack, browser) {
                    continue;
                }
                let pane = self.parents.get(stack).ok().map(|parent| parent.get());
                if pane != self.focus.pane {
                    continue;
                }
                let is_active = stack == active_stack;
                if is_active {
                    found = true;
                    if let Ok((metadata, Some(history))) = self.stacks.get(stack)
                        && VmuxRoute::parse(&metadata.url).is_some()
                    {
                        can_go_back = vmux_ecs::page::HostHistoryOps(history).can_go_back();
                        can_go_forward = vmux_ecs::page::HostHistoryOps(history).can_go_forward();
                    } else if let Some(history) = history {
                        can_go_back = vmux_ecs::page::HostHistoryOps(history).can_go_back();
                        can_go_forward = vmux_ecs::page::HostHistoryOps(history).can_go_forward();
                    } else if let Some(navigation) = navigation {
                        can_go_back = navigation.can_go_back;
                        can_go_forward = navigation.can_go_forward;
                    }
                }
                let pending = if is_active {
                    self.stacks.get(stack).ok().map(|(metadata, _)| metadata)
                } else {
                    None
                };
                let projected =
                    PagePresentation::metadata(pending, Some(metadata)).unwrap_or(metadata);
                let identity = PagePresentation::identity(projected, Some(metadata), identity);
                rows.push(self.roots.row(projected, identity, is_active));
            }
            if !found
                && let Ok((metadata, history)) = self.stacks.get(active_stack)
                && !metadata.url.is_empty()
            {
                if let Some(history) = history
                    && VmuxRoute::parse(&metadata.url).is_some()
                {
                    can_go_back = vmux_ecs::page::HostHistoryOps(history).can_go_back();
                    can_go_forward = vmux_ecs::page::HostHistoryOps(history).can_go_forward();
                }
                rows.push(self.roots.row(metadata, None, true));
            }
        }
        StackNavigationState {
            stacks: rows,
            can_go_back,
            can_go_forward,
            is_zoomed: self.focus.tab.is_some_and(|tab| self.zoomed.contains(tab)),
        }
    }
}

fn push(mut projection: LayoutProjection<StackNavigationState>, mut rows: NavigationRows) {
    let Some(target) = projection.target() else {
        return;
    };
    let payload = rows.snapshot();
    let body = ron::ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .entity(target.entity)
        .insert(StackProjection(payload.clone()));
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(
            target.entity,
            &payload,
        ));
}
