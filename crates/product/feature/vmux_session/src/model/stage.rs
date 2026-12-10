use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::{
    ExternalIdentityIndex, ExternalIdentityIndexPlugin, ExternalIdentityIndexSet, Order,
};

use super::{
    ProviderKind, ProviderSessionId, ProviderSessionKey, ProviderStage, ProviderStageChangeRequest,
    SourceUpdatedAt, Stage, StageChangeRequest, StageChangedAt, StageDefinition, StageId,
};

pub(crate) struct StagePlugin;

impl Plugin for StagePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::mutation::MutationPlugin>() {
            app.add_plugins(crate::mutation::MutationPlugin);
        }
        app.add_plugins(ExternalIdentityIndexPlugin::<
            ProviderKind,
            ProviderSessionId,
            ProviderStage,
        >::default())
            .configure_sets(
                Update,
                ExternalIdentityIndexSet::of::<ProviderKind, ProviderSessionId, ProviderStage>()
                    .before(crate::mutation::ReceiveSet),
            )
            .init_resource::<Configuration>()
            .register_stored::<Stage>()
            .register_stored::<StageChangedAt>()
            .register_type::<StageId>()
            .register_type::<StageDefinition>()
            .add_message::<StageChangeRequest>()
            .add_message::<ProviderStageChangeRequest>()
            .add_systems(
                Update,
                (ensure, (change, change_provider))
                    .chain()
                    .in_set(crate::mutation::ReceiveSet),
            );
    }
}

#[derive(Resource)]
pub(super) struct Configuration {
    pub(super) default_stage: StageId,
    stages: Vec<StageSeed>,
}

impl Default for Configuration {
    fn default() -> Self {
        Self::load()
    }
}

impl Configuration {
    fn load() -> Self {
        let session: SessionConfiguration = vmux_feature::manifest::FeatureManifestOps(
            vmux_feature::manifest::FeatureManifestOps::of::<crate::Feature>(),
        )
        .session()
        .expect("embedded Session configuration must be valid RON")
        .expect("Session feature declares its configuration");
        session.validate();
        Self {
            default_stage: StageId(session.default_stage),
            stages: session.stages,
        }
    }
}

#[derive(Deserialize)]
struct SessionConfiguration {
    default_stage: String,
    stages: Vec<StageSeed>,
}

impl SessionConfiguration {
    fn validate(&self) {
        let mut ids = HashSet::new();
        let mut orders = HashSet::new();
        for stage in &self.stages {
            assert!(
                !stage.id.trim().is_empty(),
                "Session stage ID must not be empty"
            );
            assert!(ids.insert(stage.id.as_str()), "duplicate Session stage ID");
            assert!(orders.insert(stage.order), "duplicate Session stage order");
        }
        assert!(
            ids.contains(self.default_stage.as_str()),
            "default Session stage must reference a configured stage"
        );
    }
}

#[derive(Clone, Deserialize)]
struct StageSeed {
    id: String,
    name: String,
    terminal: bool,
    order: u32,
}

fn ensure(
    configuration: Res<Configuration>,
    definitions: Query<
        (Entity, &StageId, &Name, &Order, Has<vmux_ecs::Terminal>),
        With<StageDefinition>,
    >,
    mut commands: Commands,
) {
    for stage in &configuration.stages {
        if definitions.iter().any(|(_, id, _, _, _)| id.0 == stage.id) {
            continue;
        }
        let mut entity = commands.spawn((
            StageDefinition,
            StageId(stage.id.clone()),
            Name::new(stage.name.clone()),
            Order(stage.order),
        ));
        if stage.terminal {
            entity.insert(vmux_ecs::Terminal);
        }
    }
}

fn change(
    mut requests: MessageReader<StageChangeRequest>,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for request in requests.read() {
        mutations.write(crate::mutation::Request::local(
            request.id.clone(),
            crate::mutation::Mutation::change_stage(request.stage.clone()),
        ));
    }
}

fn change_provider(
    mut requests: MessageReader<ProviderStageChangeRequest>,
    definitions: Query<&StageId, With<StageDefinition>>,
    index: Res<ExternalIdentityIndex<ProviderKind, ProviderSessionId, ProviderStage>>,
    mut stages: Query<(&mut Stage, &mut StageChangedAt, &mut SourceUpdatedAt), With<ProviderStage>>,
    mut commands: Commands,
) {
    let mut latest = HashMap::<ProviderSessionKey, ProviderStageChangeRequest>::new();
    for request in requests.read() {
        latest.insert(
            ProviderSessionKey::from_components(&request.kind, &request.id),
            request.clone(),
        );
    }
    for request in latest.into_values() {
        if !definitions.iter().any(|id| id == &request.stage) {
            continue;
        }
        let now = vmux_ecs::UnixMillis::now().0;
        let entity =
            match vmux_ecs::ExternalIdentityIndexOps(&index).entity(&request.kind, &request.id) {
                Ok(entity) => entity,
                Err(error) => {
                    tracing::warn!("provider stage refused: {error}");
                    continue;
                }
            };
        if let Some(entity) = entity {
            let Ok((mut stage, mut changed_at, mut source_updated_at)) = stages.get_mut(entity)
            else {
                continue;
            };
            if stage.0 != request.stage {
                stage.0.clone_from(&request.stage);
            }
            super::types::StageChangedAtMut(&mut changed_at).record_transition(now);
            source_updated_at.0 = request.source_updated_at;
        } else {
            commands.spawn((
                ProviderStage,
                request.kind.clone(),
                request.id.clone(),
                Stage(request.stage.clone()),
                StageChangedAt(now),
                SourceUpdatedAt(request.source_updated_at),
            ));
        }
    }
}
