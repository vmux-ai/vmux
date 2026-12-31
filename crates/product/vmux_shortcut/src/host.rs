use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use inspector::{ProbeExpireSet, ProbeMatch, ProbePendingAt, ProbeSequence, ShortcutProbePlugin};
use intercept::{CloseArm, ShortcutInterceptPlugin};
use projection::ProjectedCatalog;
use vmux_ecs::input::NativeKeyInput;
use vmux_ecs::{CollectionView, UiIpcSet};
use vmux_i18n::Locale;
use vmux_manifest::command::{CommandDefinition, KeyContext, Keymap, ResolvedLocale};
use vmux_manifest::manifest::ManifestPlugin;

use crate::claim::ClaimPlugin;
use crate::input::ShortcutInputPlugin;
use crate::overrides::{OverridesDocument, RebindRequest, ResetAllRequest};
use crate::{CatalogSnapshot, Feature, RebindTarget, ShortcutSyncSet};

pub use inspector::{ProbeClearRequest, ProbePressRequest};
pub use intercept::ShortcutCaptureSet;
pub use vmux_ecs::input::{CaptureFocus, CloseViewRequest};

mod inspector;
mod intercept;
mod projection;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShortcutProjectSet;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollectionViewRequest {
    pub target: Entity,
    pub view: CollectionView,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RebindTargetRequest {
    pub view: Entity,
    pub target: Option<RebindTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutPlugin {
    pub claims: bool,
    pub persist_overrides: bool,
}

impl Default for ShortcutPlugin {
    fn default() -> Self {
        Self {
            claims: true,
            persist_overrides: true,
        }
    }
}

impl Plugin for ShortcutPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ManifestPlugin::new(Feature::MANIFEST));
        if self.claims {
            app.add_plugins(ClaimPlugin);
        }
        app.add_plugins((
            ShortcutInputPlugin {
                persist_overrides: self.persist_overrides,
            },
            ShortcutProbePlugin,
            ShortcutInterceptPlugin,
        ))
        .add_message::<NativeKeyInput>()
        .add_message::<CollectionViewRequest>()
        .add_message::<RebindTargetRequest>()
        .add_systems(
            Update,
            (
                apply_collection_view,
                apply_rebind_target,
                clear_rebind_on_commit,
                clear_rebind_on_reset_all,
            )
                .chain()
                .after(UiIpcSet::Dispatch)
                .before(ShortcutProjectSet),
        )
        .add_systems(
            Update,
            project_catalog
                .in_set(ShortcutProjectSet)
                .after(ShortcutSyncSet)
                .after(ProbeExpireSet),
        );
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RebindCapture(pub(super) Option<RebindTarget>);

#[derive(Component, Default)]
#[require(
    CatalogSnapshot,
    CaptureFocus,
    ProbeSequence,
    ProbeMatch,
    ProbePendingAt,
    CloseArm,
    CollectionView,
    RebindCapture
)]
pub struct CatalogView;

fn apply_collection_view(
    mut requests: PopulatedMessageReader<CollectionViewRequest>,
    mut views: Query<&mut CollectionView, With<CatalogView>>,
) {
    for request in requests.read() {
        if let Ok(mut current) = views.get_mut(request.target) {
            current.set_if_neq(request.view);
        }
    }
}

fn apply_rebind_target(
    mut requests: PopulatedMessageReader<RebindTargetRequest>,
    mut views: Query<&mut RebindCapture, With<CatalogView>>,
) {
    for request in requests.read() {
        if let Ok(mut capture) = views.get_mut(request.view) {
            capture.set_if_neq(RebindCapture(request.target.clone()));
        }
    }
}

fn clear_rebind_on_commit(
    mut requests: PopulatedMessageReader<RebindRequest>,
    mut views: Query<&mut RebindCapture, With<CatalogView>>,
) {
    for request in requests.read() {
        match request.target {
            Some(target) => {
                if let Ok(mut capture) = views.get_mut(target)
                    && capture.0.is_some()
                {
                    capture.0 = None;
                }
            }
            None => {
                for mut capture in &mut views {
                    if capture.0.is_some() {
                        capture.0 = None;
                    }
                }
            }
        }
    }
}

fn clear_rebind_on_reset_all(
    mut requests: PopulatedMessageReader<ResetAllRequest>,
    mut views: Query<&mut RebindCapture, With<CatalogView>>,
) {
    let mut triggered = false;
    for _ in requests.read() {
        triggered = true;
    }
    if !triggered {
        return;
    }
    for mut capture in &mut views {
        if capture.0.is_some() {
            capture.0 = None;
        }
    }
}

fn project_catalog(
    mut views: Populated<(
        Ref<CatalogView>,
        Ref<ProbeSequence>,
        Ref<ProbeMatch>,
        Ref<CollectionView>,
        Ref<RebindCapture>,
        Option<Ref<KeyContext>>,
        &mut CatalogSnapshot,
    )>,
    keymaps: Query<Ref<Keymap>>,
    definitions: Query<Ref<CommandDefinition>>,
    locales: Query<Ref<ResolvedLocale>>,
    overrides: Query<Ref<OverridesDocument>>,
) {
    let canonical_changed = keymaps
        .single()
        .is_ok_and(|keymap| keymap.is_added() || keymap.is_changed())
        || definitions
            .iter()
            .any(|definition| definition.is_added() || definition.is_changed())
        || locales
            .iter()
            .next()
            .is_some_and(|locale| locale.is_added() || locale.is_changed())
        || overrides
            .single()
            .is_ok_and(|doc| doc.is_added() || doc.is_changed());
    let locale = locales
        .iter()
        .next()
        .map(|locale| locale.0.clone())
        .unwrap_or_else(Locale::preferred);
    let definition_refs = definitions.iter().collect::<Vec<_>>();
    let override_doc = overrides.single().ok();
    for (marker, sequence, phase, collection_view, recording, context, mut snapshot) in &mut views {
        let context_changed = context.as_ref().is_some_and(Ref::is_changed);
        if !canonical_changed
            && !marker.is_changed()
            && !sequence.is_changed()
            && !phase.is_changed()
            && !collection_view.is_changed()
            && !recording.is_changed()
            && !context_changed
        {
            continue;
        }
        let context = context.as_deref().unwrap_or(KeyContext::NONE);
        let catalog = match keymaps.single() {
            Ok(keymap) => ProjectedCatalog::from((
                &*keymap,
                definition_refs.as_slice(),
                &locale,
                override_doc.as_deref(),
                context,
            )),
            Err(_) => ProjectedCatalog {
                groups: Vec::new(),
                conflicts: Vec::new(),
                customized_count: 0,
            },
        };
        let next =
            CatalogSnapshot::from((&catalog, &*sequence, *phase, *collection_view, &*recording));
        snapshot.set_if_neq(next);
    }
}
