use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use super::host::client::Endpoint;
use vmux_ecs::Revision;
use vmux_flag::Now;
use vmux_flag::http::{AdminEndpointSchema, Credential, CredentialSource};
use vmux_job::JobSet;

pub(crate) struct AdministrationAccessPlugin;

impl Plugin for AdministrationAccessPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            bind.after(vmux_flag::Set::Clock).before(JobSet::Apply),
        );
    }
}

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

fn bind(
    endpoints: Query<(Entity, &Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (provider, endpoint, source) in &endpoints {
        let mut current = None;
        if let Some(source) = source
            && let Ok((credential, revision)) = credentials.get(source.0)
            && credential.as_ref().environment == endpoint.environment
            && credential.as_ref().expires_at > now
        {
            current = Some((source.0, revision.0));
        }
        if endpoint.source == current {
            continue;
        }
        let mut next = if current.is_some() {
            Endpoint::try_from(AdminEndpointSchema(endpoint.clone(), 2))
                .expect("supported administration schema")
        } else {
            endpoint.clone()
        };
        next.source = current;
        commands.entity(provider).insert(next);
    }
}
