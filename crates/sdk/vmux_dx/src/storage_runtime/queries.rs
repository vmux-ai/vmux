use super::Captured;
use super::Complete;
use super::Failed;
use super::Phase;
use super::Spec;
use crate::Settings;
use crate::repository::Checkout;
use crate::storage::Storage;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::OperationState;

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct RequestRow {
    pub(super) entity: Entity,
    pub(super) spec: &'static Spec,
    pub(super) captured: &'static Captured,
    pub(super) phase: &'static mut Phase,
}

#[derive(QueryFilter)]
pub(super) struct ActiveRequest {
    _complete: Without<Complete>,
    _failed: Without<Failed>,
}

#[derive(QueryData)]
pub(super) struct FactRow {
    pub(super) checkout: &'static Checkout,
    pub(super) settings: &'static Settings,
    pub(super) storage: &'static Storage,
    pub(super) state: &'static OperationState,
}
