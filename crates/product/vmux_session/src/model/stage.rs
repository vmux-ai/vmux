use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::{ExternalIdentityIndex, ExternalIdentityIndexSet, IdentityPlugin, Order};
use vmux_manifest::manifest::{FeatureManifest, ParsedManifestSection};

use super::{
    ProviderKind, ProviderSessionId, ProviderSessionKey, ProviderStage, ProviderStageChangeRequest,
    SourceUpdatedAt, Stage, StageChangeRequest, StageChangedAt, StageDefinition, StageId,
};

pub(crate) struct StagePlugin;

impl Plugin for StagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(IdentityPlugin::<
            ProviderKind,
            ProviderSessionId,
            ProviderStage,
        >::default())
            .configure_sets(
                Update,
                ExternalIdentityIndexSet::of::<ProviderKind, ProviderSessionId, ProviderStage>()
                    .before(crate::mutation::ReceiveSet),
            )
            .add_plugins((
                WorkspaceStoredPlugin::<Stage>::default(),
                WorkspaceStoredPlugin::<StageChangedAt>::default(),
            ))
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
        let world = app.world_mut();
        if world.query::<&Configuration>().iter(world).next().is_none() {
            world.spawn((
                Name::new("Session stage configuration"),
                Configuration::default(),
            ));
        }
    }
}

#[derive(Component)]
pub(super) struct Configuration {
    pub(super) default_stage: StageId,
    stages: Vec<StageSeed>,
}

impl Default for Configuration {
    fn default() -> Self {
        let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
        let session: SessionConfiguration = match ParsedManifestSection::try_from(&manifest.session)
        {
            Ok(ParsedManifestSection(Some(session))) => session,
            Ok(ParsedManifestSection(None)) => {
                panic!("Session feature declares its configuration")
            }
            Err(error) => panic!("embedded Session configuration must be valid RON: {error}"),
        };
        let mut ids = HashSet::new();
        let mut orders = HashSet::new();
        for stage in &session.stages {
            assert!(
                !stage.id.trim().is_empty(),
                "Session stage ID must not be empty"
            );
            assert!(ids.insert(stage.id.as_str()), "duplicate Session stage ID");
            assert!(orders.insert(stage.order), "duplicate Session stage order");
        }
        assert!(
            ids.contains(session.default_stage.as_str()),
            "default Session stage must reference a configured stage"
        );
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

#[derive(Clone, Deserialize)]
struct StageSeed {
    id: String,
    name: String,
    terminal: bool,
    order: u32,
}

fn ensure(
    If(configuration): If<Single<&Configuration>>,
    definitions: Query<
        (
            Entity,
            &StageId,
            &Name,
            &Order,
            Has<vmux_contract::Terminal>,
        ),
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
            entity.insert(vmux_contract::Terminal);
        }
    }
}

fn change(
    mut requests: PopulatedMessageReader<StageChangeRequest>,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for request in requests.read() {
        mutations.write(crate::mutation::Request::from((
            request.id.clone(),
            crate::mutation::Mutation {
                stage: Some(request.stage.clone()),
                ..crate::mutation::Mutation::from(crate::mutation::MutationKind::ChangeStage)
            },
        )));
    }
}

fn change_provider(
    mut requests: PopulatedMessageReader<ProviderStageChangeRequest>,
    definitions: Query<&StageId, With<StageDefinition>>,
    index: Res<ExternalIdentityIndex<ProviderKind, ProviderSessionId, ProviderStage>>,
    mut stages: Query<(&mut Stage, &mut StageChangedAt, &mut SourceUpdatedAt), With<ProviderStage>>,
    mut commands: Commands,
) {
    let mut latest = HashMap::<ProviderSessionKey, ProviderStageChangeRequest>::new();
    for request in requests.read() {
        latest.insert(
            ProviderSessionKey::from((&request.kind, &request.id)),
            request.clone(),
        );
    }
    for request in latest.into_values() {
        if !definitions.iter().any(|id| id == &request.stage) {
            continue;
        }
        let now = vmux_ecs::UnixMillis::now().0;
        let entity = match index.identities.entity(&vmux_ecs::ExternalIdentity {
            provider: request.kind.clone(),
            id: request.id.clone(),
        }) {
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
            changed_at.0 = now.max(changed_at.0.saturating_add(1));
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
