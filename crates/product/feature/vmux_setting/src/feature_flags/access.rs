use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use super::host::client::Endpoint;
use vmux_ecs::Revision;
use vmux_flag::Now;
use vmux_flag::http::{Credential, CredentialSource};

#[derive(SystemParam)]
pub(crate) struct Access<'w, 's> {
    sources: Query<'w, 's, &'static CredentialSource>,
    credentials: Query<'w, 's, (&'static Credential, &'static Revision)>,
    now: Query<'w, 's, &'static Now>,
}

impl Access<'_, '_> {
    pub(crate) fn credential(
        &self,
        provider: Entity,
        endpoint: &Endpoint,
    ) -> Result<Option<&Credential>, String> {
        let now = self.now.single().map_or(0, |now| now.0);
        let source = self.sources.get(provider).ok();
        match (source, endpoint.source) {
            (None, None) => Ok(None),
            (Some(source), Some((expected, revision))) if source.0 == expected => {
                let (credential, current) = self
                    .credentials
                    .get(expected)
                    .map_err(|_| "features-authorization-unavailable")?;
                if current.0 != revision
                    || credential.as_ref().environment != endpoint.environment
                    || credential.as_ref().expires_at <= now
                {
                    return Err("features-authorization-unavailable".into());
                }
                Ok(Some(credential))
            }
            _ => Err("features-authorization-unavailable".into()),
        }
    }

    pub(crate) fn capture(
        &self,
        provider: Entity,
        endpoint: &Endpoint,
    ) -> Result<Endpoint, String> {
        let mut next = endpoint.clone();
        next.captured = self
            .credential(provider, endpoint)?
            .map(|credential| credential.as_ref().token.clone());
        Ok(next)
    }

    pub(crate) fn current(&self, provider: Entity, endpoint: &Endpoint) -> bool {
        self.credential(provider, endpoint).is_ok()
    }
}
