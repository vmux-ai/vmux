use super::Captured;
use super::Complete;
use super::Failed;
use super::Phase;
use super::Spec;
use crate::Settings;
use crate::repository::Checkout;
use crate::storage::Storage;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;

pub(super) type RequestRow = (Entity, &'static Spec, &'static Captured, &'static mut Phase);

pub(super) type ActiveRequest = (Without<Complete>, Without<Failed>);

pub(super) type FactRow = (
    &'static Checkout,
    &'static Settings,
    &'static Storage,
    &'static OperationState,
);
