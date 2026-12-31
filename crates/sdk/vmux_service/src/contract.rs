use bevy_ecs::prelude::Component;
use vmux_transport::service::{RemoteDriverHandle, RemoteOperationHandle, ServiceProtocolHandle};

#[derive(Component, Clone)]
pub struct Operations(pub RemoteOperationHandle);

#[derive(Component, Default)]
pub struct Protocols(pub Vec<ServiceProtocolHandle>);

#[derive(Component, Default)]
pub struct Remote(pub Option<RemoteDriverHandle>);
