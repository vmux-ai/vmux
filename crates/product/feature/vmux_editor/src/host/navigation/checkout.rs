use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::path::Path;
use vmux_contract::event::FileCheckoutPreviewRequest;
use vmux_ecs::UiEvent;

use super::{CheckoutContext, CheckoutPreview};
use crate::host::editor::{FileNavigateRequest, FileView};

pub(super) struct CheckoutPlugin;

impl Plugin for CheckoutPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(preview).add_systems(Update, refresh);
    }
}

fn refresh(
    views: Populated<(Entity, Ref<FileView>, Option<&CheckoutPreview>)>,
    context: CheckoutContext,
    mut commands: Commands,
) {
    for (entity, view, previous) in &views {
        if !view.is_changed() && !context.changed(entity) {
            continue;
        }
        let retained = previous.filter(|preview| {
            view.path.starts_with(&preview.0.checkout)
                && !context.is_current(entity, Path::new(&preview.0.checkout))
        });
        let next = if let Some(preview) = retained {
            let mut state = preview.0.clone();
            state.path = view.path.to_string_lossy().into_owned();
            Some(state)
        } else {
            context.preview(entity, &view.path)
        };
        if previous.map(|preview| &preview.0) == next.as_ref() {
            continue;
        }
        match next {
            Some(state) => {
                commands
                    .entity(entity)
                    .insert(CheckoutPreview(state.clone()));
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &state));
            }
            None => {
                commands.entity(entity).remove::<CheckoutPreview>();
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                    entity,
                    &vmux_contract::event::FileCheckoutState {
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
    context: CheckoutContext,
    mut commands: Commands,
) {
    let entity = input.event().page;
    let request = &input.event().payload;
    let path = vmux_path::PathIdentity::resolve(Path::new(&request.path));
    let checkout = vmux_path::PathIdentity::resolve(Path::new(&request.checkout));
    if !path.as_path().starts_with(checkout.as_path()) {
        return;
    }
    if !context.is_current(entity, checkout.as_path()) {
        let state = vmux_contract::event::FileCheckoutState {
            path: path.as_path().to_string_lossy().into_owned(),
            repository: request.repository.clone(),
            checkout: checkout.as_path().to_string_lossy().into_owned(),
            read_only: true,
        };
        commands
            .entity(entity)
            .insert(CheckoutPreview(state.clone()));
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &state));
    }
    commands.trigger(FileNavigateRequest::new(
        entity,
        std::path::PathBuf::from(path),
        0,
    ));
}
