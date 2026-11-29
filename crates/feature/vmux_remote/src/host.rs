use std::path::Path;
use std::time::{Duration, Instant};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, futures_lite::future};
use bevy_cef::prelude::UiInput;
use vmux_api::remote::{
    Live, RemoteCopyEvent, RemoteDevice, RemotePairingDismissRequest, RemotePairingShowRequest,
    RemotePhase, RemoteProjectionSet, RemoteRequest, RemoteRevokeRequest, UiRemote,
};
use vmux_ecs::service::{
    ServiceConnected, ServiceInbound, ServiceMessageIngressSet, ServiceRequest,
};
use vmux_ecs::{Active, CreatedAt, Order, Ready};
use vmux_feature::flag::Decision;
use vmux_service::{AccountRelayCredential, DeviceId, RemoteAuthorizationStore, RemotePaths};

pub struct RemotePlugin;

impl Plugin for RemotePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::RemoteDomainPlugin>() {
            app.add_plugins(crate::RemoteDomainPlugin);
        }
        app.add_message::<EnableRequest>()
            .add_message::<DisableRequest>()
            .add_message::<ServiceInbound>()
            .add_message::<ServiceRequest>()
            .add_observer(reconcile_devices)
            .add_observer(request)
            .add_observer(show_pairing)
            .add_observer(dismiss_pairing)
            .add_observer(copy)
            .add_observer(revoke)
            .add_systems(Startup, spawn_runtime)
            .add_systems(
                Update,
                (
                    subscribe,
                    observe,
                    sync_account_credential,
                    reconcile,
                    begin_enable,
                    disable,
                    poll_enable,
                    poll_registration,
                    poll_authorizations,
                    expire_pairing,
                )
                    .chain()
                    .after(crate::RemoteDomainSet::Publish)
                    .after(ServiceMessageIngressSet),
            )
            .add_systems(PostUpdate, project.in_set(RemoteProjectionSet));
    }
}

fn spawn_runtime(mut commands: Commands) {
    let authorizations = RemoteAuthorizationStore::current();
    let devices = authorizations.devices().unwrap_or_default();
    let persisted = std::fs::read_to_string(RemotePaths::current().state()).ok();
    let enabled = persisted.as_deref().map(str::trim) == Some("enabled");
    let reconcile_on_startup = persisted.is_some();
    let entity = commands
        .spawn((
            Name::new("Remote runtime"),
            RemoteState {
                enabled,
                phase: if reconcile_on_startup {
                    RemotePhase::Starting
                } else {
                    RemotePhase::Disabled
                },
                error: String::new(),
                operation_generation: 0,
                authorization_checked_at: Instant::now(),
                reconcile_on_startup,
            },
            PairingVisibility::default(),
            ObservedAvailability(false),
            authorizations,
        ))
        .id();
    commands.trigger(AuthorizedSnapshot { entity, devices });
}

fn copy(_trigger: On<UiInput<RemoteCopyEvent>>, state: Query<(&RemoteState, &RemotePairingInfo)>) {
    let Ok((state, pairing)) = state.single() else {
        return;
    };
    if state.phase == RemotePhase::Enabled {
        vmux_clipboard::Clipboard::write(pairing.pairing_url.clone());
    }
}

fn revoke(
    trigger: On<UiInput<RemoteRevokeRequest>>,
    mut states: Query<(Entity, &mut RemoteState, &RemoteAuthorizationStore)>,
    devices: Query<(Entity, &Name, &ChildOf), With<Authorized>>,
    mut commands: Commands,
) {
    let Ok((runtime, mut state, authorizations)) = states.single_mut() else {
        return;
    };
    let client_id = DeviceId::new(&trigger.event().payload.client_id);
    match authorizations.revoke(&client_id) {
        Ok(true) => {
            for (entity, device, owner) in &devices {
                if owner.parent() == runtime && device.as_str() == client_id.as_str() {
                    commands.entity(entity).despawn();
                }
            }
            state.error.clear();
        }
        Ok(false) => {}
        Err(error) => {
            state.error = error.to_string();
        }
    }
}

#[derive(Component)]
struct Authorized;

#[derive(EntityEvent)]
struct AuthorizedSnapshot {
    entity: Entity,
    devices: Vec<vmux_service::AuthorizedDevice>,
}

#[derive(SystemParam)]
struct Devices<'w, 's> {
    devices: Query<'w, 's, (&'static Name, &'static ChildOf, &'static Order), With<Authorized>>,
}

impl Devices<'_, '_> {
    fn paired(&self, runtime: Entity) -> bool {
        self.devices
            .iter()
            .any(|(_, owner, _)| owner.parent() == runtime)
    }

    fn rows(&self, runtime: Entity) -> Vec<RemoteDevice> {
        let mut devices = Vec::new();
        for (device, owner, order) in &self.devices {
            if owner.parent() == runtime {
                devices.push((order.0, device.as_str()));
            }
        }
        devices.sort_by_key(|(order, _)| *order);
        let mut rows = Vec::with_capacity(devices.len());
        for (_, id) in devices {
            rows.push(RemoteDevice { id: id.to_string() });
        }
        rows
    }
}

fn reconcile_devices(
    trigger: On<AuthorizedSnapshot>,
    runtimes: Query<(), With<RemoteState>>,
    devices: Query<(Entity, &Name, &ChildOf), With<Authorized>>,
    mut commands: Commands,
) {
    let snapshot = trigger.event();
    if !runtimes.contains(snapshot.entity) {
        return;
    }
    for (entity, device, owner) in &devices {
        if owner.parent() != snapshot.entity {
            continue;
        }
        if !snapshot
            .devices
            .iter()
            .any(|incoming| incoming.id.as_str() == device.as_str())
        {
            commands.entity(entity).despawn();
        }
    }
    for (index, incoming) in snapshot.devices.iter().enumerate() {
        if snapshot.devices[..index]
            .iter()
            .any(|device| device.id == incoming.id)
        {
            continue;
        }
        let mut existing = None;
        for (entity, device, owner) in &devices {
            if owner.parent() == snapshot.entity && device.as_str() == incoming.id.as_str() {
                existing = Some(entity);
                break;
            }
        }
        let fields = (
            Order(index as u32),
            CreatedAt(incoming.authorized_at_unix.saturating_mul(1000)),
        );
        if let Some(entity) = existing {
            commands.entity(entity).insert(fields);
        } else {
            commands.spawn((
                Name::new(incoming.id.as_str().to_string()),
                Authorized,
                ChildOf(snapshot.entity),
                fields,
            ));
        }
    }
}

#[derive(Component, Clone, Debug)]
struct RemotePairingInfo {
    pairing_url: String,
    pairing_deep_link: String,
    relay_token: String,
    pairing_token: String,
}

#[derive(Component)]
struct RemotePairingRegistration {
    relay: vmux_service::pairing::Relay,
    relay_token: String,
    pairing_token: String,
    deadline: Instant,
    next_check: Instant,
}

#[derive(Message, Clone, Copy)]
struct EnableRequest {
    target: Entity,
    generation: u64,
}

#[derive(Message, Clone, Copy)]
struct DisableRequest {
    target: Entity,
    generation: u64,
}

#[derive(Component)]
struct EnableOperation {
    target: Entity,
    generation: u64,
    task: Task<Result<RemotePairingRegistration, String>>,
}

#[derive(Component, Default)]
struct PairingVisibility(Option<Instant>);

impl PairingVisibility {
    const DURATION: Duration = Duration::from_secs(120);
}

#[derive(Component)]
struct ObservedAvailability(bool);

#[derive(Component, Default)]
struct PublishedAssertion(Option<(uuid::Uuid, String)>);

type ActiveAccountRoots<'w, 's> = Query<
    'w,
    's,
    (Entity, Option<&'static vmux_account::RelayAssertion>),
    (With<vmux_account::Root>, With<Active>, With<Ready>),
>;

type AccountBindings<'w, 's> = Query<
    'w,
    's,
    (&'static ChildOf, Option<&'static vmux_account::Binding>),
    With<vmux_account::Account>,
>;

#[derive(SystemParam)]
struct AccountRelayAccess<'w, 's> {
    roots: ActiveAccountRoots<'w, 's>,
    accounts: AccountBindings<'w, 's>,
}

impl AccountRelayAccess<'_, '_> {
    fn signed_in(&self) -> bool {
        let Ok((root, _)) = self.roots.single() else {
            return false;
        };
        self.accounts.iter().any(|(owner, binding)| {
            owner.parent() == root
                && binding.is_some_and(|binding| binding.is_linked() && binding.is_valid())
        })
    }

    fn assertion(&self) -> Option<&vmux_account::RelayAssertion> {
        if !self.signed_in() {
            return None;
        }
        let (_, assertion) = self.roots.single().ok()?;
        assertion
    }
}

fn sync_account_credential(
    account: AccountRelayAccess,
    mut runtimes: Query<(Entity, Option<&mut PublishedAssertion>), With<RemoteState>>,
    mut commands: Commands,
) {
    let desired = account
        .assertion()
        .map(|assertion| (assertion.device_id, assertion.compact.clone()));
    for (entity, published) in &mut runtimes {
        let changed = match &published {
            Some(existing) => existing.0 != desired,
            None => desired.is_some(),
        };
        if !changed {
            continue;
        }
        match &desired {
            Some((device_id, compact)) => {
                if let Err(error) = AccountRelayCredential::write_current(
                    &DeviceId::new(device_id.to_string()),
                    compact,
                ) {
                    bevy::log::warn!(%error, "remote: failed to persist account relay assertion");
                    continue;
                }
            }
            None => {
                AccountRelayCredential::clear_current();
            }
        }
        if let Some(mut existing) = published {
            existing.0 = desired.clone();
        } else {
            commands
                .entity(entity)
                .insert(PublishedAssertion(desired.clone()));
        }
    }
}

#[derive(Component, Default)]
struct ServiceObservation {
    epoch: uuid::Uuid,
    revision: u64,
}

impl ServiceObservation {
    fn known(observation: Option<&Self>) -> bool {
        observation.is_some_and(|observation| !observation.epoch.is_nil())
    }
}

fn subscribe(
    connected: Query<(), Added<ServiceConnected>>,
    runtimes: Query<Entity, With<RemoteState>>,
    mut requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if connected.is_empty() {
        return;
    }
    for runtime in &runtimes {
        commands
            .entity(runtime)
            .insert(ServiceObservation::default());
    }
    requests.write(ServiceRequest(
        vmux_api::protocol::ClientMessage::SubscribeRemoteObservations,
    ));
}

fn observe(
    mut incoming: MessageReader<ServiceInbound>,
    mut runtimes: Query<(Entity, &mut RemoteState, Option<&mut ServiceObservation>)>,
    mut commands: Commands,
) {
    for incoming in incoming.read() {
        let vmux_api::protocol::ServiceMessage::RemoteObserved(observed) = &incoming.0 else {
            continue;
        };
        if observed.epoch.is_nil() {
            continue;
        }
        let Ok((entity, mut state, history)) = runtimes.single_mut() else {
            continue;
        };
        if let Some(mut history) = history {
            if !history.epoch.is_nil() && history.epoch != observed.epoch
                || !history.epoch.is_nil() && history.revision >= observed.revision
            {
                continue;
            }
            history.epoch = observed.epoch;
            history.revision = observed.revision;
        } else {
            commands.entity(entity).insert(ServiceObservation {
                epoch: observed.epoch,
                revision: observed.revision,
            });
        }
        state.phase = observed.phase;
        if observed.phase == RemotePhase::Unentitled {
            state.error.clear();
            commands
                .entity(entity)
                .remove::<(RemotePairingRegistration, RemotePairingInfo)>();
        }
    }
}

#[derive(Component)]
struct RemoteState {
    enabled: bool,
    phase: RemotePhase,
    error: String,
    operation_generation: u64,
    authorization_checked_at: Instant,
    reconcile_on_startup: bool,
}

fn reconcile(
    mut states: Query<(
        Entity,
        &mut RemoteState,
        &mut ObservedAvailability,
        Option<&ServiceObservation>,
    )>,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
    mut enable: MessageWriter<EnableRequest>,
    mut disable: MessageWriter<DisableRequest>,
    mut commands: Commands,
) {
    let available = decision.single().is_ok_and(|decision| decision.value) && account.signed_in();
    for (entity, mut state, mut observed, service) in &mut states {
        if observed.0 == available {
            continue;
        }
        observed.0 = available;
        state.operation_generation = state.operation_generation.wrapping_add(1);
        commands
            .entity(entity)
            .remove::<(RemotePairingInfo, RemotePairingRegistration)>();
        if !available {
            if !account.signed_in() && state.enabled {
                state.enabled = false;
                let _ = std::fs::remove_file(RemotePaths::current().state());
            }
            if !ServiceObservation::known(service) {
                state.phase = if !account.signed_in() {
                    RemotePhase::Disabled
                } else {
                    RemotePhase::Stopping
                };
            }
            continue;
        }
        if !state.reconcile_on_startup && !state.enabled {
            continue;
        }
        state.reconcile_on_startup = false;
        if !ServiceObservation::known(service) {
            state.phase = if state.enabled {
                RemotePhase::Starting
            } else {
                RemotePhase::Stopping
            };
        }
        if state.enabled {
            enable.write(EnableRequest {
                target: entity,
                generation: state.operation_generation,
            });
        } else {
            disable.write(DisableRequest {
                target: entity,
                generation: state.operation_generation,
            });
        }
    }
}

fn request(
    trigger: On<UiInput<RemoteRequest>>,
    mut states: Query<(
        Entity,
        &mut RemoteState,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
    )>,
    mut enable: MessageWriter<EnableRequest>,
    mut disable: MessageWriter<DisableRequest>,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
) {
    let Ok((entity, mut state, mut visibility, service)) = states.single_mut() else {
        return;
    };
    let enabled = trigger.event().payload.enabled;
    if enabled && !decision.single().is_ok_and(|decision| decision.value) {
        state.error = "Live is unavailable for this installation".into();
        return;
    }
    if enabled && !account.signed_in() {
        state.error = "Sign in to your Vmux account to enable Live".into();
        return;
    }
    if enabled == state.enabled
        && !matches!(state.phase, RemotePhase::Error | RemotePhase::Unentitled)
    {
        return;
    }
    state.enabled = enabled;
    if !ServiceObservation::known(service) {
        state.phase = if enabled {
            RemotePhase::Starting
        } else {
            RemotePhase::Stopping
        };
    }
    state.error.clear();
    if !enabled {
        visibility.0 = None;
    }
    if let Err(error) = persist_enabled(enabled) {
        state.error = error.to_string();
        if enabled {
            state.phase = RemotePhase::Error;
            return;
        }
    }
    state.operation_generation = state.operation_generation.wrapping_add(1);
    if enabled {
        enable.write(EnableRequest {
            target: entity,
            generation: state.operation_generation,
        });
    } else {
        disable.write(DisableRequest {
            target: entity,
            generation: state.operation_generation,
        });
    }
}

fn show_pairing(
    _trigger: On<UiInput<RemotePairingShowRequest>>,
    mut states: Query<(
        &RemoteState,
        Option<&RemotePairingInfo>,
        &mut PairingVisibility,
    )>,
) {
    let Ok((state, pairing, mut visibility)) = states.single_mut() else {
        return;
    };
    if state.phase == RemotePhase::Enabled && pairing.is_some() {
        visibility.0 = Some(Instant::now() + PairingVisibility::DURATION);
    }
}

fn dismiss_pairing(
    _trigger: On<UiInput<RemotePairingDismissRequest>>,
    mut visibility: Single<&mut PairingVisibility>,
) {
    visibility.0 = None;
}

fn begin_enable(
    mut requests: MessageReader<EnableRequest>,
    states: Query<(&RemoteState, &RemoteAuthorizationStore)>,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((state, authorizations)) = states.get(request.target) else {
            continue;
        };
        if !state.enabled
            || request.generation != state.operation_generation
            || !decision.single().is_ok_and(|decision| decision.value)
            || !account.signed_in()
        {
            continue;
        }
        let authorizations = authorizations.clone();
        let task = IoTaskPool::get().spawn(async move { prepare_remote_pairing(&authorizations) });
        commands.spawn((
            Name::new("Enable remote"),
            EnableOperation {
                target: request.target,
                generation: request.generation,
                task,
            },
        ));
    }
}

fn disable(
    mut requests: MessageReader<DisableRequest>,
    mut states: Query<(
        &mut RemoteState,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
    )>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((mut state, mut visibility, service)) = states.get_mut(request.target) else {
            continue;
        };
        if state.enabled || request.generation != state.operation_generation {
            continue;
        }
        commands
            .entity(request.target)
            .remove::<(RemotePairingInfo, RemotePairingRegistration)>();
        visibility.0 = None;
        if let Err(error) = remove_if_exists(&RemotePaths::current().state()) {
            if !ServiceObservation::known(service) {
                state.phase = RemotePhase::Error;
            }
            state.error = format!("Remote is off, but its state could not be saved: {error}");
        } else {
            if !ServiceObservation::known(service) {
                state.phase = RemotePhase::Disabled;
            }
            state.error.clear();
        }
    }
}

fn poll_enable(
    mut operations: Query<(Entity, &mut EnableOperation)>,
    mut states: Query<(&mut RemoteState, Option<&ServiceObservation>)>,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
    mut commands: Commands,
) {
    for (operation_entity, mut operation) in &mut operations {
        let Some(result) = future::block_on(future::poll_once(&mut operation.task)) else {
            continue;
        };
        commands.entity(operation_entity).despawn();
        let Ok((mut state, service)) = states.get_mut(operation.target) else {
            continue;
        };
        if operation.generation != state.operation_generation
            || !state.enabled
            || !decision.single().is_ok_and(|decision| decision.value)
            || !account.signed_in()
        {
            continue;
        }
        match result {
            Ok(registration) => {
                commands
                    .entity(operation.target)
                    .insert(registration)
                    .remove::<RemotePairingInfo>();
            }
            Err(error) => {
                commands
                    .entity(operation.target)
                    .remove::<(RemotePairingInfo, RemotePairingRegistration)>();
                if !ServiceObservation::known(service) {
                    state.phase = RemotePhase::Error;
                }
                state.error = error;
            }
        }
    }
}

fn poll_registration(
    devices: Devices,
    mut states: Query<(
        Entity,
        &mut RemoteState,
        &mut RemotePairingRegistration,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
    )>,
    mut commands: Commands,
) {
    let now = Instant::now();
    for (entity, mut state, mut registration, mut visibility, service) in &mut states {
        if now < registration.next_check {
            continue;
        }
        registration.next_check = now + Duration::from_millis(100);
        match registration
            .relay
            .pairing(&registration.relay_token, &registration.pairing_token)
        {
            Ok(Some(pairing)) => {
                if !ServiceObservation::known(service) {
                    state.phase = RemotePhase::Enabled;
                }
                state.error.clear();
                if !devices.paired(entity) {
                    visibility.0 = Some(now + PairingVisibility::DURATION);
                }
                commands
                    .entity(entity)
                    .insert(RemotePairingInfo {
                        pairing_url: pairing.url,
                        pairing_deep_link: pairing.deep_link,
                        relay_token: registration.relay_token.clone(),
                        pairing_token: registration.pairing_token.clone(),
                    })
                    .remove::<RemotePairingRegistration>();
            }
            Ok(None) if now >= registration.deadline => {
                if !ServiceObservation::known(service) {
                    state.phase = RemotePhase::Error;
                }
                state.error = format!(
                    "{} has not allocated a port for this desktop yet",
                    registration.relay.url()
                );
                commands
                    .entity(entity)
                    .remove::<RemotePairingRegistration>();
            }
            Ok(None) => {}
            Err(error) => {
                if !ServiceObservation::known(service) {
                    state.phase = RemotePhase::Error;
                }
                state.error = error;
                commands
                    .entity(entity)
                    .remove::<RemotePairingRegistration>();
            }
        }
    }
}

fn poll_authorizations(
    mut states: Query<(
        Entity,
        &mut RemoteState,
        &RemoteAuthorizationStore,
        Option<&RemotePairingInfo>,
        &mut PairingVisibility,
    )>,
    mut commands: Commands,
    devices_before: Devices,
) {
    let Ok((entity, mut state, authorizations, pairing, mut visibility)) = states.single_mut()
    else {
        return;
    };
    if state.authorization_checked_at.elapsed() < Duration::from_secs(1) {
        return;
    }
    state.authorization_checked_at = Instant::now();
    let Ok(devices) = authorizations.devices() else {
        return;
    };
    let paired = !devices.is_empty();
    let was_paired = devices_before.paired(entity);
    let Ok(pairing_token) = authorizations.pairing_token() else {
        return;
    };
    let became_paired = !was_paired && paired;
    commands.trigger(AuthorizedSnapshot { entity, devices });
    if became_paired {
        visibility.0 = None;
    }
    let Some(pairing) = pairing else {
        return;
    };
    if state.phase != RemotePhase::Enabled || pairing.pairing_token == pairing_token {
        return;
    }
    let relay = vmux_service::pairing::Relay::configured();
    let Ok(Some(updated)) = relay.pairing(&pairing.relay_token, &pairing_token) else {
        return;
    };
    commands.entity(entity).insert(RemotePairingInfo {
        pairing_url: updated.url,
        pairing_deep_link: updated.deep_link,
        relay_token: pairing.relay_token.clone(),
        pairing_token,
    });
    if !paired {
        visibility.0 = Some(Instant::now() + PairingVisibility::DURATION);
    }
}

fn expire_pairing(mut visibility: Single<&mut PairingVisibility>) {
    if visibility
        .0
        .is_some_and(|deadline| deadline <= Instant::now())
    {
        visibility.0 = None;
    }
}

type HostSnapshots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static RemoteState,
        Option<&'static RemotePairingInfo>,
        &'static PairingVisibility,
        Option<&'static UiRemote>,
    ),
>;

fn project(
    mut commands: Commands,
    states: HostSnapshots,
    devices: Devices,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
) {
    let flag_enabled = decision.single().is_ok_and(|decision| decision.value);
    let signed_in = account.signed_in();
    let available = flag_enabled && signed_in;
    for (entity, state, pairing, visibility, previous) in &states {
        let (pairing_url, pairing_deep_link) = pairing
            .map(|p| (p.pairing_url.clone(), p.pairing_deep_link.clone()))
            .unwrap_or_default();
        let payload = UiRemote {
            available,
            requested: state.enabled,
            phase: state.phase,
            pairing_url,
            pairing_deep_link,
            paired: devices.paired(entity),
            pairing_visible: visibility
                .0
                .is_some_and(|deadline| deadline > Instant::now()),
            account_required: !signed_in,
            devices: devices.rows(entity),
            error: state.error.clone(),
        };
        if previous != Some(&payload) {
            commands.entity(entity).insert(payload);
        }
    }
}

fn prepare_remote_pairing(
    authorizations: &RemoteAuthorizationStore,
) -> Result<RemotePairingRegistration, String> {
    let _credential =
        AccountRelayCredential::wait(Duration::from_secs(5)).map_err(|error| error.to_string())?;
    let pairing_token = authorizations
        .pairing_token()
        .map_err(|error| error.to_string())?;
    let relay = vmux_service::pairing::Relay::from_env();
    relay.persist().map_err(|error| error.to_string())?;
    let now = Instant::now();
    Ok(RemotePairingRegistration {
        relay,
        relay_token: String::new(),
        pairing_token,
        deadline: now + Duration::from_secs(20),
        next_check: now,
    })
}

fn persist_enabled(enabled: bool) -> std::io::Result<()> {
    let path = RemotePaths::current().state();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, if enabled { "enabled\n" } else { "disabled\n" })
}

fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        app: App,
        runtime: Entity,
    }

    impl Fixture {
        fn new(requested: bool) -> Self {
            let mut app = App::new();
            app.add_plugins(RemotePlugin);
            let runtime = app
                .world_mut()
                .spawn((
                    Name::new("Remote host"),
                    RemoteState {
                        enabled: requested,
                        phase: RemotePhase::Enabled,
                        error: String::new(),
                        operation_generation: 1,
                        authorization_checked_at: Instant::now(),
                        reconcile_on_startup: false,
                    },
                    ObservedAvailability(false),
                    PairingVisibility(Some(Instant::now() - Duration::from_millis(1))),
                ))
                .id();
            Self { app, runtime }
        }

        fn project(&mut self) -> UiRemote {
            self.app.world_mut().run_schedule(Update);
            self.app.world_mut().run_schedule(PostUpdate);
            self.app
                .world()
                .get::<UiRemote>(self.runtime)
                .unwrap()
                .clone()
        }
    }

    #[test]
    fn unavailable_enable_intent_preserves_the_preference_and_queues_no_native_work() {
        let mut fixture = Fixture::new(false);
        let webview = fixture.app.world_mut().spawn_empty().id();
        fixture.app.world_mut().trigger(UiInput {
            webview,
            payload: RemoteRequest { enabled: true },
        });
        let view = fixture.project();
        assert!(!view.available);
        assert!(!view.requested);
        assert!(!view.error.is_empty());
        assert!(
            fixture
                .app
                .world()
                .resource::<Messages<EnableRequest>>()
                .is_empty()
        );
    }

    #[test]
    fn hiding_expired_pairing_details_does_not_change_the_requested_preference() {
        let mut fixture = Fixture::new(true);
        let view = fixture.project();
        assert!(view.requested);
        assert!(!view.pairing_visible);
    }

    #[test]
    fn observed_shutdown_preserves_preference_and_refuses_stale_or_foreign_runtime_phases() {
        let mut fixture = Fixture::new(true);
        let epoch = uuid::Uuid::new_v4();
        fixture.app.world_mut().write_message(ServiceInbound(
            vmux_api::protocol::ServiceMessage::RemoteObserved(vmux_api::remote::Observation {
                epoch,
                revision: 1,
                phase: RemotePhase::Stopping,
            }),
        ));
        assert_eq!(fixture.project().phase, RemotePhase::Stopping);
        fixture.app.world_mut().write_message(ServiceInbound(
            vmux_api::protocol::ServiceMessage::RemoteObserved(vmux_api::remote::Observation {
                epoch,
                revision: 2,
                phase: RemotePhase::Disabled,
            }),
        ));
        let stopped = fixture.project();
        assert_eq!(stopped.phase, RemotePhase::Disabled);
        assert!(stopped.requested);
        for (epoch, revision) in [(epoch, 1), (epoch, 2), (uuid::Uuid::new_v4(), 100)] {
            fixture.app.world_mut().write_message(ServiceInbound(
                vmux_api::protocol::ServiceMessage::RemoteObserved(vmux_api::remote::Observation {
                    epoch,
                    revision,
                    phase: RemotePhase::Enabled,
                }),
            ));
        }
        assert_eq!(fixture.project().phase, RemotePhase::Disabled);
    }

    #[test]
    fn signed_out_enable_intent_is_refused_and_marks_account_required() {
        let mut fixture = Fixture::new(false);
        fixture.app.world_mut().spawn((
            Live,
            Decision {
                value: vmux_feature::flag::Value::Boolean(true),
                details: vmux_feature::flag::Details {
                    variant: None,
                    reason: vmux_feature::flag::Reason::Default,
                    source: vmux_feature::flag::Source::Default,
                    snapshot: None,
                    context_generation: 0,
                    declaration_expiry: None,
                    retained_revision: None,
                },
            },
        ));
        fixture.app.world_mut().run_schedule(Update);
        let webview = fixture.app.world_mut().spawn_empty().id();
        fixture.app.world_mut().trigger(UiInput {
            webview,
            payload: RemoteRequest { enabled: true },
        });
        let view = fixture.project();
        assert!(!view.available);
        assert!(view.account_required);
        assert!(!view.requested);
        assert!(!view.error.is_empty());
        assert!(
            fixture
                .app
                .world()
                .resource::<Messages<EnableRequest>>()
                .is_empty()
        );
    }

    #[test]
    fn signed_in_account_satisfies_relay_gate_and_sign_out_disables_remote() {
        let mut fixture = Fixture::new(true);
        fixture.app.world_mut().spawn((
            Live,
            Decision {
                value: vmux_feature::flag::Value::Boolean(true),
                details: vmux_feature::flag::Details {
                    variant: None,
                    reason: vmux_feature::flag::Reason::Default,
                    source: vmux_feature::flag::Source::Default,
                    snapshot: None,
                    context_generation: 0,
                    declaration_expiry: None,
                    retained_revision: None,
                },
            },
        ));
        let root = fixture
            .app
            .world_mut()
            .spawn((vmux_account::Root, Active, Ready))
            .id();
        let account = fixture
            .app
            .world_mut()
            .spawn((
                vmux_account::Account,
                vmux_account::Binding {
                    server: "accounts.vmux.ai:443".into(),
                    account_id: Some(uuid::Uuid::new_v4().to_string()),
                    credential_generation: 1,
                },
                ChildOf(root),
            ))
            .id();
        let view = fixture.project();
        assert!(view.available);
        assert!(!view.account_required);

        fixture
            .app
            .world_mut()
            .entity_mut(account)
            .remove::<vmux_account::Binding>();
        let after_sign_out = fixture.project();
        assert!(!after_sign_out.available);
        assert!(after_sign_out.account_required);
        assert!(!after_sign_out.requested);
    }

    #[test]
    fn observed_unentitled_surfaces_in_ui_and_clears_pending_pairing() {
        let mut fixture = Fixture::new(true);
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.runtime)
            .insert(RemotePairingRegistration {
                relay: vmux_service::pairing::Relay::from_env(),
                relay_token: String::new(),
                pairing_token: "pairing".into(),
                deadline: Instant::now() + Duration::from_secs(20),
                next_check: Instant::now() + Duration::from_secs(20),
            });
        let epoch = uuid::Uuid::new_v4();
        fixture.app.world_mut().write_message(ServiceInbound(
            vmux_api::protocol::ServiceMessage::RemoteObserved(vmux_api::remote::Observation {
                epoch,
                revision: 1,
                phase: RemotePhase::Unentitled,
            }),
        ));
        let view = fixture.project();
        assert_eq!(view.phase, RemotePhase::Unentitled);
        assert!(view.error.is_empty());
        assert!(
            fixture
                .app
                .world()
                .get::<RemotePairingRegistration>(fixture.runtime)
                .is_none()
        );
    }
}
