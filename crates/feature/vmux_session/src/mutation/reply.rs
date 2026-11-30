use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::revision::Revision;

use super::Request;
use crate::SessionId;

#[derive(Message, Clone, Debug)]
pub struct Committed {
    pub operation: String,
    pub session: SessionId,
    pub revision: Revision,
}

#[derive(Message, Clone, Debug)]
pub struct Rejected {
    pub operation: String,
    pub session: SessionId,
    pub reason: Rejection,
    pub expected: Option<Revision>,
    pub actual: Option<Revision>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    Canceled,
    InvalidOperation,
    OperationConflict,
    MissingSession,
    DuplicateSession,
    SessionExists,
    MissingStage,
    Stale,
    RevisionExhausted,
}

#[derive(SystemParam)]
pub(super) struct Replies<'w> {
    committed: MessageWriter<'w, Committed>,
    rejected: MessageWriter<'w, Rejected>,
}

impl Replies<'_> {
    pub(super) fn reject(&mut self, request: &Request, reason: Rejection) {
        self.reject_with_revisions(request, reason, None);
    }

    pub(super) fn reject_with_revisions(
        &mut self,
        request: &Request,
        reason: Rejection,
        stale: Option<(Revision, Revision)>,
    ) {
        self.rejected.write(Rejected {
            operation: request.operation.clone(),
            session: request.session.clone(),
            reason,
            expected: stale.map(|(expected, _)| expected),
            actual: stale.map(|(_, actual)| actual),
        });
    }

    pub(super) fn commit(&mut self, request: &Request, revision: Revision) {
        self.committed.write(Committed {
            operation: request.operation.clone(),
            session: request.session.clone(),
            revision,
        });
    }
}
