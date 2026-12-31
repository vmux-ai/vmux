use bevy_app::prelude::{App, AppExit, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    Commands, Component, DetectChanges, Entity, If, IntoScheduleConfigs, Message, MessageWriter,
    Name, PopulatedMessageReader, Query, Ref, RemovedComponents, Res, Single, With,
};
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::schedule::common_conditions::{any_with_component, not, on_message};
use bevy_math::prelude::Vec2;
use bevy_window::PrimaryWindow;
use std::collections::HashSet;
use vmux_cef::prelude::{
    PrivatePreloadScripts, ShutdownCefState, WebviewMaxFrameRate, WebviewSet, WebviewSize,
    WebviewSource,
};
use vmux_contract::browser::{InfrastructureWebview, RetiredInfrastructureWebview};
use vmux_flex::prelude::*;

use super::ExtensionEnvConfig;
use super::bridge::ExtensionBridgeServer;
use super::load::PreparedExtensions;
use super::runtime::BridgeConfig;

pub(crate) struct ExtensionBridgePagePlugin;

impl Plugin for ExtensionBridgePagePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ReconcileBridgePages>()
            .add_systems(Startup, spawn_reconcile_state)
            .add_systems(
                Update,
                (
                    stop_bridge_pages.run_if(on_message::<AppExit>),
                    ApplyDeferred,
                    check_bridge_reconcile
                        .run_if(not(any_with_component::<ExtensionBridgeStopping>)),
                    spawn_bridge_pages.run_if(not(any_with_component::<ExtensionBridgeStopping>)),
                )
                    .chain()
                    .before(WebviewSet::CreateAndResize),
            );
    }
}

#[derive(Message, Clone, Copy)]
struct ReconcileBridgePages;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ExtensionBridgeWebview {
    pub extension_id: String,
    pub role: ExtensionBridgeRole,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum ExtensionBridgeRole {
    Transport,
    ConformanceEcho,
}

#[derive(Component)]
struct ExtensionBridgeStopping;

#[derive(Component, Default)]
struct BridgeReconcileState {
    initialized: bool,
}

fn spawn_reconcile_state(mut commands: Commands) {
    commands.spawn((
        Name::new("Extension bridge reconcile state"),
        BridgeReconcileState::default(),
    ));
}

fn stop_bridge_pages(
    pages: Query<Entity, With<ExtensionBridgeWebview>>,
    stopping: Query<(), With<ExtensionBridgeStopping>>,
    mut commands: Commands,
) {
    if stopping.is_empty() {
        commands.spawn(ExtensionBridgeStopping);
    }
    for entity in &pages {
        commands.spawn(RetiredInfrastructureWebview(entity));
        commands.entity(entity).despawn();
    }
}

fn check_bridge_reconcile(
    prepared: Single<Ref<PreparedExtensions>>,
    If(_bridge): If<Single<&ExtensionBridgeServer>>,
    primary_windows: Query<Ref<PrimaryWindow>>,
    mut removed_pages: RemovedComponents<ExtensionBridgeWebview>,
    shutdown: Option<Res<ShutdownCefState>>,
    mut state: Single<&mut BridgeReconcileState>,
    mut trigger: MessageWriter<ReconcileBridgePages>,
) {
    let page_removed = removed_pages.read().count() > 0;
    let first_run = !state.initialized;
    state.initialized = true;
    let added_primary_window = primary_windows.iter().any(|window| window.is_added());
    let should_reconcile = first_run
        || prepared.is_changed()
        || added_primary_window
        || page_removed
        || shutdown.as_ref().is_some_and(|state| state.is_changed());
    if !should_reconcile
        || shutdown.is_some_and(|state| state.started)
        || primary_windows.is_empty()
    {
        return;
    }
    trigger.write(ReconcileBridgePages);
}

fn spawn_bridge_pages(
    mut triggers: PopulatedMessageReader<ReconcileBridgePages>,
    mut commands: Commands,
    prepared: Single<&PreparedExtensions>,
    If(bridge): If<Single<&ExtensionBridgeServer>>,
    env_config: Option<Res<ExtensionEnvConfig>>,
    pages: Query<(Entity, &ExtensionBridgeWebview)>,
) {
    let _ = triggers.read().count();
    let endpoint = bridge.endpoint.as_str();
    let conformance = env_config.is_some_and(|env| env.conformance);
    let roles: &[ExtensionBridgeRole] = if conformance {
        &[
            ExtensionBridgeRole::Transport,
            ExtensionBridgeRole::ConformanceEcho,
        ]
    } else {
        &[ExtensionBridgeRole::Transport]
    };
    let mut desired: HashSet<_> = prepared
        .0
        .iter()
        .flat_map(|r| {
            roles
                .iter()
                .map(move |&role| (r.extension_id.clone(), role))
        })
        .collect();
    for (entity, page) in &pages {
        if !desired.remove(&(page.extension_id.clone(), page.role)) {
            commands.spawn(RetiredInfrastructureWebview(entity));
            commands.entity(entity).despawn();
        }
    }
    for runtime in &prepared.0 {
        let Some(identity) = bridge.identities.get(&runtime.extension_id) else {
            bevy_log::warn!(
                "skipping bridge page for '{}' with missing identity",
                runtime.extension_id
            );
            continue;
        };
        for &role in roles {
            if !desired.remove(&(runtime.extension_id.clone(), role)) {
                continue;
            }
            match role {
                ExtensionBridgeRole::Transport => {
                    let script = match String::try_from(&BridgeConfig {
                        endpoint: endpoint.to_string(),
                        extension: identity.extension_id.clone(),
                        profile: identity.profile_id.clone(),
                        token: identity.token.clone(),
                        conformance,
                    }) {
                        Ok(script) => script,
                        Err(error) => {
                            bevy_log::error!(
                                %error,
                                extension_id = %runtime.extension_id,
                                "failed to render extension bridge preload script"
                            );
                            continue;
                        }
                    };
                    commands.spawn((
                        ExtensionBridgeWebview {
                            extension_id: runtime.extension_id.clone(),
                            role,
                        },
                        InfrastructureWebview,
                        WebviewSize(Vec2::ONE),
                        WebviewMaxFrameRate(1),
                        Visibility::Hidden,
                        WebviewSource::from(format!(
                            "chrome-extension://{}/vmux_bridge.html",
                            runtime.extension_id
                        )),
                        PrivatePreloadScripts::from([script]),
                    ));
                }
                ExtensionBridgeRole::ConformanceEcho => {
                    commands.spawn((
                        ExtensionBridgeWebview {
                            extension_id: runtime.extension_id.clone(),
                            role,
                        },
                        InfrastructureWebview,
                        WebviewSize(Vec2::ONE),
                        WebviewMaxFrameRate(1),
                        Visibility::Hidden,
                        WebviewSource::from(format!(
                            "chrome-extension://{}/echo.html",
                            runtime.extension_id
                        )),
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::bridge::{
        BridgeAuthorization, BridgeRegistration, ExtensionBridgePlugin, ExtensionBridgeServer,
    };
    use crate::host::load::PreparedExtensions;
    use crate::host::runtime::PreparedRuntime;
    use bevy_ecs::message::Messages;
    use bevy_window::PrimaryWindow;
    use vmux_cef::prelude::{
        PrivatePreloadScripts, WebviewMaxFrameRate, WebviewSize, WebviewSource,
    };
    use vmux_contract::layout::surface::Browser;

    #[test]
    fn spawns_bridge_for_separately_owned_runtime_and_server() {
        let extension_id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let mut app = App::new();
        let runtime = PreparedRuntime {
            extension_id: extension_id.into(),
            dir: PathBuf::from("runtime"),
            runtime_hash: "runtime-hash".into(),
            source_hash: "source-hash".into(),
            permissions: Vec::new(),
            optional_permissions: Vec::new(),
            host_permissions: Vec::new(),
            optional_host_permissions: Vec::new(),
            granted_permissions: Vec::new(),
            granted_host_permissions: Vec::new(),
        };
        app.world_mut().spawn(PreparedExtensions(vec![runtime]));
        app.add_message::<AppExit>().add_plugins((
            ExtensionBridgePlugin::new(
                "personal".into(),
                vec![BridgeRegistration {
                    extension_id: extension_id.into(),
                    authorization: BridgeAuthorization::default(),
                }],
            ),
            ExtensionBridgePagePlugin,
        ));

        app.update();
        let bridge = app
            .world_mut()
            .query::<&ExtensionBridgeServer>()
            .single(app.world())
            .unwrap();
        let identity = bridge.identities.get(extension_id).unwrap().clone();
        let endpoint = bridge.endpoint.clone();
        assert!(
            app.world_mut()
                .query::<&ExtensionBridgeWebview>()
                .iter(app.world())
                .next()
                .is_none()
        );

        app.world_mut().spawn(PrimaryWindow);
        app.update();
        app.update();

        let mut query = app.world_mut().query::<(
            Entity,
            &ExtensionBridgeWebview,
            &WebviewSource,
            &PrivatePreloadScripts,
            &WebviewSize,
            &WebviewMaxFrameRate,
            &Visibility,
        )>();
        let (entity, bridge, source, preload, size, frame_rate, visibility) =
            query.single(app.world()).unwrap();
        assert_eq!(bridge.extension_id, extension_id);
        assert_eq!(bridge.role, ExtensionBridgeRole::Transport);
        assert!(
            matches!(source, WebviewSource(url) if url == &format!("chrome-extension://{extension_id}/vmux_bridge.html"))
        );
        let [config] = preload.0.as_slice() else {
            panic!("expected one bridge preload script");
        };
        assert!(!config.contains("globalThis.__vmuxBridgeConfig"));
        assert!(config.contains(&endpoint));
        assert!(config.contains(&identity.extension_id));
        assert!(config.contains(&identity.profile_id));
        assert!(config.contains(&identity.token));
        assert_eq!(size.0, Vec2::ONE);
        assert_eq!(frame_rate.0, 1);
        assert_eq!(*visibility, Visibility::Hidden);
        assert!(app.world().get::<Browser>(entity).is_none());
        assert!(app.world().get::<InfrastructureWebview>(entity).is_some());
        assert_eq!(
            app.world_mut()
                .query::<&ExtensionBridgeWebview>()
                .iter(app.world())
                .count(),
            1
        );
        app.world_mut()
            .resource_mut::<Messages<AppExit>>()
            .write(AppExit::Success);
        app.update();
        app.update();

        assert_eq!(
            app.world_mut()
                .query::<&ExtensionBridgeWebview>()
                .iter(app.world())
                .count(),
            0
        );
        assert!(
            app.world_mut()
                .query::<&RetiredInfrastructureWebview>()
                .iter(app.world())
                .any(|retired| retired.0 == entity)
        );
    }

    #[test]
    fn missing_bridge_identity_and_missing_server_do_not_panic() {
        let mut app = App::new();
        let runtime = PreparedRuntime {
            extension_id: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
            dir: PathBuf::from("runtime"),
            runtime_hash: "runtime-hash".into(),
            source_hash: "source-hash".into(),
            permissions: Vec::new(),
            optional_permissions: Vec::new(),
            host_permissions: Vec::new(),
            optional_host_permissions: Vec::new(),
            granted_permissions: Vec::new(),
            granted_host_permissions: Vec::new(),
        };
        app.world_mut().spawn(PrimaryWindow);
        app.world_mut().spawn(PreparedExtensions(vec![runtime]));
        app.add_message::<AppExit>()
            .add_plugins(ExtensionBridgePagePlugin);

        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&ExtensionBridgeWebview>()
                .iter(app.world())
                .count(),
            0
        );

        let server = ExtensionBridgeServer::start("personal", ["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"])
            .expect("bridge server");
        app.world_mut().spawn(server);
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&ExtensionBridgeWebview>()
                .iter(app.world())
                .count(),
            0
        );
    }
}
