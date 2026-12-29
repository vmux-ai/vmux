use super::Scope;
use super::state::Complete;
use super::state::Failed;
use super::state::Io;
use super::state::Owner;
use super::state::Phase;
use super::state::Purpose;
use super::state::PurposeKind;
use super::state::Received;
use crate::Settings;
use crate::package::storage::package_jobs::Copy;
use crate::package::storage::package_jobs::Write;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::Capture;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use std::ffi::OsString;
use std::path::PathBuf;
use vmux_ecs::OperationBundle;

pub(super) type RequestRow = (Entity, &'static Scope, &'static mut Phase);
pub(super) type ReplyRow<T> = (Entity, &'static Owner, &'static Purpose, &'static T);

#[derive(QueryFilter)]
pub(super) struct ActiveRequest {
    _failed: Without<Failed>,
    _complete: Without<Complete>,
}

#[derive(QueryFilter)]
pub(super) struct PendingFilter {
    _io: With<Io>,
    _received: Without<Received>,
}

pub(super) type CaptureRequest = IoRequest<Capture>;
pub(super) type WriteRequest = IoRequest<Write>;
pub(super) type CopyRequest = IoRequest<Copy>;

#[derive(Bundle)]
pub(super) struct IoRequest<J: Component> {
    io: Io,
    owner: Owner,
    purpose: Purpose,
    job: J,
    operation: OperationBundle,
    parent: ChildOf,
}

impl<J: Component> From<(Entity, Purpose, J)> for IoRequest<J> {
    fn from((root, purpose, job): (Entity, Purpose, J)) -> Self {
        Self {
            io: Io,
            owner: Owner(root),
            purpose,
            job,
            operation: OperationBundle::named("dx.package.io"),
            parent: ChildOf(root),
        }
    }
}

impl From<(Entity, PathBuf, Vec<u8>)> for IoRequest<Write> {
    fn from((entity, path, bytes): (Entity, PathBuf, Vec<u8>)) -> Self {
        Self::from((
            entity,
            Purpose::new(PurposeKind::Copy),
            Write {
                path,
                bytes,
                mode: 0o644,
            },
        ))
    }
}

impl From<(Entity, PathBuf, PathBuf)> for IoRequest<Copy> {
    fn from((entity, source, destination): (Entity, PathBuf, PathBuf)) -> Self {
        Self::from((
            entity,
            Purpose::new(PurposeKind::Copy),
            Copy {
                source,
                destination,
            },
        ))
    }
}

impl<P: Into<OsString>> From<(Entity, Purpose, &Checkout, &Settings, P, Vec<OsString>)>
    for IoRequest<Capture>
{
    fn from(
        (root, purpose, checkout, settings, program, arguments): (
            Entity,
            Purpose,
            &Checkout,
            &Settings,
            P,
            Vec<OsString>,
        ),
    ) -> Self {
        Self::from((
            root,
            purpose,
            Capture {
                environment: settings.0.clone(),
                directory: checkout.root.clone(),
                program: program.into(),
                arguments,
            },
        ))
    }
}

impl From<(Entity, &Checkout, &Settings, PathBuf)> for IoRequest<Capture> {
    fn from((entity, checkout, settings, path): (Entity, &Checkout, &Settings, PathBuf)) -> Self {
        Self::from((
            entity,
            Purpose::new(PurposeKind::Copy),
            checkout,
            settings,
            "rm",
            vec![path.into_os_string()],
        ))
    }
}
