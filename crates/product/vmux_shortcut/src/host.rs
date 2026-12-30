use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use inspector::{ProbeExpireSet, ProbeMatch, ProbePendingAt, ProbeSequence, ShortcutProbePlugin};
use intercept::{CloseArm, ShortcutCapture, ShortcutInterceptPlugin};
use projection::ProjectedCatalog;
use vmux_contract::PageOpenTask;
use vmux_contract::layout::space::{Space, SpaceHierarchy};
use vmux_contract::layout::stack::CloseStackRequest;
use vmux_contract::page_open::{OpenPolicy, OpenRequest};
use vmux_ecs::input::NativeKeyInput;
use vmux_ecs::page::HostedUiPlugin;
use vmux_ecs::{
    CollectionView, PageOpenSet, UiEvent, UiIpcEventPlugin, UiPageReady, UiState, UiStatePlugin,
    UiStateWrite,
};
use vmux_i18n::Locale;
use vmux_manifest::command::{
    CommandBindingPlugin, CommandDefinition, CommandDispatch, KeyContext, Keymap, ResolvedLocale,
};
use vmux_manifest::manifest::ManifestPlugin;

use crate::overrides::ShortcutOverridesDocument;
use crate::{
    RebindShortcutRequest, ResetAllShortcutsRequest, ShortcutCollectionViewRequest,
    ShortcutProbeClearRequest, ShortcutProbePressRequest, ShortcutRebindTarget,
    ShortcutRebindTargetRequest, ShortcutUiState,
};

pub use intercept::ShortcutCaptureSet;
use projection::GroupResolver;

mod inspector;
mod intercept;
mod projection;
#[cfg(test)]
mod tests;

#[vmux_page::page]
pub struct ShortcutPlugin;

impl Plugin for ShortcutPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::ShortcutPage::plugin());
        app.add_plugins((
            crate::claim::ClaimPlugin,
            crate::input::ShortcutInputPlugin,
            ShortcutProbePlugin,
            ShortcutInterceptPlugin,
            CommandBindingPlugin {
                registrations: &[OpenShortcutsBinding::COMMAND_BINDING],
            },
            HostedUiPlugin::<Shortcuts>::new(Self::manifest()),
            UiIpcEventPlugin::<(
                ShortcutProbePressRequest,
                ShortcutProbeClearRequest,
                ShortcutCollectionViewRequest,
                ShortcutRebindTargetRequest,
            )>::default(),
            UiStatePlugin::<ShortcutUiState>::default(),
        ))
        .add_message::<OpenRequest>()
        .add_message::<NativeKeyInput>()
        .add_message::<CloseStackRequest>()
        .add_observer(issue_open_shortcuts)
        .add_observer(sync_ready)
        .add_observer(collection_view)
        .add_observer(set_rebind_target)
        .add_observer(clear_rebind_on_commit)
        .add_observer(clear_rebind_on_reset_all)
        .add_systems(
            Update,
            normalize_alias
                .after(PageOpenSet::ResolveTarget)
                .before(PageOpenSet::HandleKnownPages),
        )
        .add_systems(
            Update,
            publish_state
                .after(crate::ShortcutSyncSet)
                .after(ProbeExpireSet),
        );
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RebindCapture(pub(super) Option<ShortcutRebindTarget>);

#[derive(Component, Default)]
#[require(UiState<ShortcutUiState>)]
#[require(
    ShortcutCapture,
    ProbeSequence,
    ProbeMatch,
    ProbePendingAt,
    CloseArm,
    CollectionView,
    RebindCapture
)]
struct Shortcuts;

#[vmux_manifest::command::command]
struct OpenShortcutsBinding;

fn issue_open_shortcuts(
    trigger: On<CommandDispatch>,
    registered: Query<(), With<OpenShortcutsBinding>>,
    mut requests: MessageWriter<OpenRequest>,
) {
    if registered.contains(trigger.event().command) {
        requests.write(OpenRequest {
            url: Some(ShortcutPlugin::url().to_string()),
            policy: OpenPolicy::FocusReusable,
        });
    }
}

fn sync_ready(
    trigger: On<UiPageReady>,
    mut views: Query<(&mut Shortcuts, &mut CollectionView)>,
    hierarchy: SpaceHierarchy,
    spaces: Query<&CollectionView, (With<Space>, Without<Shortcuts>)>,
) {
    let webview = trigger.event().page;
    let Ok((mut marker, mut view)) = views.get_mut(webview) else {
        return;
    };
    *view = hierarchy
        .get(webview)
        .and_then(|space| spaces.get(space).ok())
        .copied()
        .unwrap_or_default();
    marker.set_changed();
}

fn collection_view(
    trigger: On<UiEvent<ShortcutCollectionViewRequest>>,
    hierarchy: SpaceHierarchy,
    mut spaces: Query<&mut CollectionView, (With<Space>, Without<Shortcuts>)>,
    mut views: Query<&mut CollectionView, With<Shortcuts>>,
) {
    let webview = trigger.event_target();
    let Ok(mut current_view) = views.get_mut(webview) else {
        return;
    };
    let view = trigger.event().payload.view;
    *current_view = view;
    let Some(space) = hierarchy.get(webview) else {
        return;
    };
    if let Ok(mut current) = spaces.get_mut(space) {
        *current = view;
    }
}

fn set_rebind_target(
    trigger: On<UiEvent<ShortcutRebindTargetRequest>>,
    mut views: Query<&mut RebindCapture, With<Shortcuts>>,
) {
    let webview = trigger.event_target();
    let Ok(mut capture) = views.get_mut(webview) else {
        return;
    };
    capture.set_if_neq(RebindCapture(trigger.event().payload.target.clone()));
}

fn clear_rebind_on_commit(
    trigger: On<UiEvent<RebindShortcutRequest>>,
    mut views: Query<&mut RebindCapture, With<Shortcuts>>,
) {
    let webview = trigger.event_target();
    if let Ok(mut capture) = views.get_mut(webview)
        && capture.0.is_some()
    {
        capture.0 = None;
    }
}

fn clear_rebind_on_reset_all(
    _trigger: On<UiEvent<ResetAllShortcutsRequest>>,
    mut views: Query<&mut RebindCapture, With<Shortcuts>>,
) {
    for mut capture in &mut views {
        if capture.0.is_some() {
            capture.0 = None;
        }
    }
}

fn publish_state(
    views: Populated<(
        Entity,
        Ref<Shortcuts>,
        Ref<ProbeSequence>,
        Ref<ProbeMatch>,
        Ref<CollectionView>,
        Ref<RebindCapture>,
        Option<Ref<KeyContext>>,
    )>,
    keymaps: Query<Ref<Keymap>>,
    definitions: Query<Ref<CommandDefinition>>,
    locales: Query<Ref<ResolvedLocale>>,
    overrides: Query<Ref<ShortcutOverridesDocument>>,
    mut commands: Commands,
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
    for (entity, marker, sequence, phase, collection_view, recording, context) in &views {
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
        let state =
            ShortcutUiState::from((&catalog, &*sequence, *phase, *collection_view, &*recording));
        commands.trigger(UiStateWrite::<ShortcutUiState>::from_event(entity, &state));
    }
}

fn normalize_alias(mut tasks: Populated<&mut PageOpenTask, Changed<PageOpenTask>>) {
    let canonical = ShortcutPlugin::url();
    let canonical_trimmed = canonical.trim_end_matches('/');
    for mut task in &mut tasks {
        let url = task.url.trim().trim_end_matches('/');
        if url == canonical_trimmed || matches!(url, "vmux://cheatsheet" | "vmux://cheetsheet") {
            task.url = canonical.to_string();
        }
    }
}
