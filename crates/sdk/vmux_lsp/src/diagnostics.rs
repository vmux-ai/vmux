use std::mem;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::Order;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

use crate::{Lookup, Set};

pub(crate) struct DiagnosticsPlugin;

impl Plugin for DiagnosticsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, receive.after(Set::Servers).before(Set::Documents))
            .add_systems(Update, (prune, apply).chain().in_set(Set::Diagnostics));
    }
}

pub struct ReceivedDiagnostics {
    pub path: PathBuf,
    pub diagnostics: Vec<lsp_types::Diagnostic>,
    pub version: Option<i32>,
    pub server: Option<Entity>,
    pub transport: Option<Uuid>,
}

#[derive(Clone)]
pub struct DiagnosticsSender {
    pub sender: ChannelSender<ReceivedDiagnostics>,
    pub server: Option<Entity>,
    pub transport: Option<Uuid>,
}

pub struct DiagnosticsChannel {
    pub sender: DiagnosticsSender,
    pub inbox: DiagnosticsInbox,
}

impl Default for DiagnosticsChannel {
    fn default() -> Self {
        let (sender, receiver) = ChannelSender::unbounded();
        Self {
            sender: DiagnosticsSender {
                sender,
                server: None,
                transport: None,
            },
            inbox: DiagnosticsInbox(receiver.0),
        }
    }
}

pub struct DiagnosticsSent;

impl From<(&DiagnosticsSender, ReceivedDiagnostics)> for DiagnosticsSent {
    fn from((sender, mut diagnostics): (&DiagnosticsSender, ReceivedDiagnostics)) -> Self {
        diagnostics.server = sender.server;
        diagnostics.transport = sender.transport;
        let _ = sender.sender.send(diagnostics);
        Self
    }
}

impl Default for DiagnosticsSender {
    fn default() -> Self {
        DiagnosticsChannel::default().sender
    }
}

#[derive(Component)]
pub struct DiagnosticsInbox(pub ChannelReceiver<ReceivedDiagnostics>);

#[derive(Component)]
#[component(immutable)]
pub struct DiagnosticPath(pub PathBuf);

#[derive(Component, Clone)]
pub(crate) struct Ticket {
    document: Entity,
    server: Entity,
    version: i32,
    transport: Uuid,
    alternate: Option<PathBuf>,
}

impl TryFrom<(&Lookup<'_, '_>, Entity, &Path, Uuid)> for Ticket {
    type Error = ();

    fn try_from(
        (lookup, server, path, transport): (&Lookup<'_, '_>, Entity, &Path, Uuid),
    ) -> Result<Self, Self::Error> {
        if !lookup.transport_current(server, transport) {
            return Err(());
        }
        for exact in [true, false] {
            let mut found = None;
            for (entity, candidate, document, parent, connection) in &lookup.documents {
                if parent.parent() != server || connection.0 != Some(transport) {
                    continue;
                }
                let matches = if exact {
                    candidate.0 == path
                } else {
                    lookup
                        .diagnostic_paths
                        .get(entity)
                        .is_ok_and(|alternate| alternate.0 == path)
                };
                if !matches {
                    continue;
                }
                if found.is_some() {
                    return Err(());
                }
                found = Some(Self {
                    document: entity,
                    server,
                    version: document.version,
                    transport,
                    alternate: (!exact).then(|| path.to_path_buf()),
                });
            }
            if let Some(ticket) = found {
                return Ok(ticket);
            }
        }
        Err(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TicketCurrent(pub(crate) bool);

impl From<(&Lookup<'_, '_>, &Ticket)> for TicketCurrent {
    fn from((lookup, ticket): (&Lookup<'_, '_>, &Ticket)) -> Self {
        let Ok((_, _, document, parent, connection)) = lookup.documents.get(ticket.document) else {
            return Self(false);
        };
        if document.version != ticket.version
            || parent.parent() != ticket.server
            || connection.0 != Some(ticket.transport)
            || !lookup.transport_current(ticket.server, ticket.transport)
        {
            return Self(false);
        }
        let Some(path) = &ticket.alternate else {
            return Self(true);
        };
        let Ok(current) =
            Ticket::try_from((lookup, ticket.server, path.as_path(), ticket.transport))
        else {
            return Self(false);
        };
        Self(current.document == ticket.document)
    }
}

#[derive(Component)]
pub struct Diagnostics(pub Vec<lsp_types::Diagnostic>);

#[derive(Component)]
struct Pending {
    version: Option<i32>,
    diagnostics: Vec<lsp_types::Diagnostic>,
}

fn receive(inboxes: Query<&DiagnosticsInbox>, lookup: Lookup, mut commands: Commands) {
    let mut sequence = 0_u32;
    for inbox in &inboxes {
        for input in inbox.0.drain() {
            let (Some(server), Some(transport)) = (input.server, input.transport) else {
                continue;
            };
            let Ok(ticket) = Ticket::try_from((&lookup, server, input.path.as_path(), transport))
            else {
                continue;
            };
            commands.spawn((
                Name::new("Language diagnostics"),
                ticket,
                Pending {
                    version: input.version,
                    diagnostics: input.diagnostics,
                },
                Order(sequence),
                ChildOf(server),
            ));
            sequence = sequence.saturating_add(1);
        }
    }
}

fn prune(
    tickets: Query<(Entity, &Ticket), Without<Pending>>,
    lookup: Lookup,
    mut commands: Commands,
) {
    for (entity, ticket) in &tickets {
        if !TicketCurrent::from((&lookup, ticket)).0 {
            commands.entity(entity).remove::<(Diagnostics, Ticket)>();
        }
    }
}

fn apply(
    mut pending: Query<(Entity, &Ticket, &mut Pending, &Order)>,
    lookup: Lookup,
    mut commands: Commands,
) {
    let mut ordered = Vec::new();
    for (entity, _, _, order) in &pending {
        ordered.push((order.0, entity));
    }
    ordered.sort_by_key(|(order, _)| *order);
    for (_, entity) in ordered {
        let Ok((_, ticket, mut pending, _)) = pending.get_mut(entity) else {
            continue;
        };
        if TicketCurrent::from((&lookup, ticket)).0
            && pending
                .version
                .is_none_or(|version| version == ticket.version)
        {
            commands.entity(ticket.document).insert((
                ticket.clone(),
                Diagnostics(mem::take(&mut pending.diagnostics)),
            ));
        }
        commands.entity(entity).despawn();
    }
}
