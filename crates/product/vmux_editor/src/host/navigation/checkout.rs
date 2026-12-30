use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::path::{Path, PathBuf};
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{FileCheckoutPreviewRequest, FileCheckoutState};
use vmux_contract::layout::tab::TabHierarchy;
use vmux_ecs::UiEvent;
use vmux_git::RepoInfoCache;
use vmux_path::PathIdentity;

use super::{CheckoutPreview, CheckoutPreviewInput, CheckoutTab, IsCurrentCheckout};
use crate::host::editor::{FileNavigateRequest, FileView};

pub(super) struct CheckoutPlugin;

impl Plugin for CheckoutPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(preview).add_systems(Update, refresh);
    }
}

fn refresh(
    views: Populated<(Entity, Ref<FileView>, Option<&CheckoutPreview>)>,
    info: Query<&RepoInfoCache>,
    hierarchy: TabHierarchy,
    tabs: Query<CheckoutTab>,
    mut commands: Commands,
) {
    for (entity, view, previous) in &views {
        let tab = hierarchy.entity(entity).and_then(|tab| tabs.get(tab).ok());
        let tab_changed = tab.as_ref().is_some_and(|tab| tab.tab.is_changed());
        if !view.is_changed() && !tab_changed {
            continue;
        }
        let startup_dir = hierarchy.startup_dir(entity);
        let retained = previous.filter(|preview| {
            view.path.starts_with(&preview.0.checkout)
                && !IsCurrentCheckout::from((
                    startup_dir.as_deref(),
                    Path::new(&preview.0.checkout),
                ))
                .0
        });
        let next = if let Some(preview) = retained {
            let mut state = preview.0.clone();
            state.path = view.path.to_string_lossy().into_owned();
            Some(state)
        } else {
            tab.and_then(|tab| {
                Option::<FileCheckoutState>::from(CheckoutPreviewInput {
                    info: info.single().ok(),
                    tab: &tab.tab,
                    worktree: tab.worktree,
                    workspace: tab.workspace,
                    path: view.path.as_path(),
                })
            })
        };
        if previous.map(|preview| &preview.0) == next.as_ref() {
            continue;
        }
        match next {
            Some(state) => {
                commands
                    .entity(entity)
                    .insert(CheckoutPreview(state.clone()));
                commands.trigger(FileUiStateWrite::from_event(entity, &state));
            }
            None => {
                commands.entity(entity).remove::<CheckoutPreview>();
                commands.trigger(FileUiStateWrite::from_event(
                    entity,
                    &FileCheckoutState {
                        path: view.path.to_string_lossy().into_owned(),
                        ..Default::default()
                    },
                ));
            }
        }
    }
}

fn preview(
    input: On<UiEvent<FileCheckoutPreviewRequest>>,
    hierarchy: TabHierarchy,
    mut commands: Commands,
) {
    let entity = input.event().page;
    let request = &input.event().payload;
    let path = PathIdentity::resolve(Path::new(&request.path));
    let checkout = PathIdentity::resolve(Path::new(&request.checkout));
    if !path.as_path().starts_with(checkout.as_path()) {
        return;
    }
    let startup_dir = hierarchy.startup_dir(entity);
    if !IsCurrentCheckout::from((startup_dir.as_deref(), checkout.as_path())).0 {
        let state = FileCheckoutState {
            path: path.as_path().to_string_lossy().into_owned(),
            repository: request.repository.clone(),
            checkout: checkout.as_path().to_string_lossy().into_owned(),
            read_only: true,
        };
        commands
            .entity(entity)
            .insert(CheckoutPreview(state.clone()));
        commands.trigger(FileUiStateWrite::from_event(entity, &state));
    }
    commands.trigger(FileNavigateRequest {
        entity,
        path: PathBuf::from(path),
        top_line: 0,
        page_url: None,
    });
}
