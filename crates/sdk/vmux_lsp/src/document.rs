use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;

use crate::{
    Document, DocumentBinding, DocumentConnection, DocumentPath, DocumentUri, DocumentViews,
    Server, ServerFailure, ServerKey, Set, Stopped, Transport,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DocumentPhase {
    Close,
    Apply,
    Cleanup,
}

pub(crate) struct DocumentsPlugin;

impl Plugin for DocumentsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ChangeDocument>()
            .add_message::<CloseDocument>()
            .configure_sets(
                Update,
                (
                    DocumentPhase::Close,
                    DocumentPhase::Apply,
                    DocumentPhase::Cleanup,
                )
                    .chain()
                    .in_set(Set::Documents),
            )
            .add_systems(
                Update,
                (close, cleanup).chain().in_set(DocumentPhase::Close),
            )
            .add_systems(Update, (open, change).chain().in_set(DocumentPhase::Apply))
            .add_systems(Update, cleanup.in_set(DocumentPhase::Cleanup));
    }
}

#[derive(Component)]
pub struct OpenDocument {
    pub server: Entity,
    pub path: PathBuf,
    pub language: String,
    pub text: String,
    pub revision: Option<uuid::Uuid>,
}

#[derive(Message)]
pub struct ChangeDocument {
    pub owner: Entity,
    pub path: PathBuf,
    pub text: String,
    pub revision: Option<uuid::Uuid>,
}

#[derive(Message)]
pub struct CloseDocument {
    pub owner: Entity,
    pub path: PathBuf,
}

#[derive(Component, Clone, Copy)]
pub struct DocumentApplied {
    pub document: Entity,
    pub version: i32,
    pub revision: Option<uuid::Uuid>,
}

#[derive(Component)]
pub struct DocumentFailure(pub String);

#[derive(Component)]
pub(crate) struct Closed;

#[derive(Component)]
struct Contents {
    language: String,
    text: String,
}

fn close(
    mut requests: MessageReader<CloseDocument>,
    bindings: Query<&DocumentBinding>,
    openings: Query<Ref<OpenDocument>>,
    documents: Query<(&DocumentPath, &Document)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let bound = bindings.get(request.owner).ok().and_then(|binding| {
            let (path, document) = documents.get(binding.0).ok()?;
            (path.0 == request.path).then_some((binding.0, document.version))
        });
        let matching_open = openings
            .get(request.owner)
            .ok()
            .filter(|opening| opening.path == request.path);
        let Some((document, version)) = bound else {
            if matching_open.is_some() {
                commands
                    .entity(request.owner)
                    .remove::<(OpenDocument, DocumentFailure)>();
            }
            continue;
        };
        let mut owner = commands.entity(request.owner);
        owner
            .remove::<(DocumentBinding, DocumentFailure)>()
            .insert(DocumentApplied {
                document,
                version,
                revision: None,
            });
        if matching_open.is_some_and(|opening| !opening.is_added()) {
            owner.remove::<OpenDocument>();
        }
    }
}

fn cleanup(
    documents: Populated<
        (
            Entity,
            &DocumentPath,
            &ChildOf,
            &DocumentConnection,
            Option<&DocumentViews>,
        ),
        (With<Document>, Without<Closed>),
    >,
    transports: Query<&Transport>,
    mut commands: Commands,
) {
    for (entity, path, parent, connection, views) in &documents {
        if views.is_some_and(|views| !views.0.is_empty()) {
            continue;
        }
        if let Ok(transport) = transports.get(parent.parent())
            && connection.0 == Some(transport.identity)
            && let Some(uri) = Option::<String>::from(DocumentUri(&path.0))
        {
            let _ = crate::WireNotificationSent::from((&**transport, uri.as_str()));
        }
        commands
            .entity(entity)
            .remove::<(Contents, crate::DiagnosticPath)>()
            .insert(Closed);
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct OpenDocumentRow {
    entity: Entity,
    path: &'static DocumentPath,
    document: &'static mut Document,
    parent: &'static ChildOf,
    connection: &'static DocumentConnection,
    closed: Has<Closed>,
    contents: Option<&'static Contents>,
}

#[derive(Clone, Copy)]
struct ExistingOpenDocument(Option<(Entity, i32)>);

impl
    TryFrom<(
        &mut Query<'_, '_, OpenDocumentRow>,
        &mut Commands<'_, '_>,
        &OpenDocument,
        &Transport,
        &str,
        &mut Vec<(Entity, PathBuf, Entity, i32, String, String)>,
    )> for ExistingOpenDocument
{
    type Error = &'static str;

    fn try_from(
        (documents, commands, request, transport, uri, pending): (
            &mut Query<'_, '_, OpenDocumentRow>,
            &mut Commands<'_, '_>,
            &OpenDocument,
            &Transport,
            &str,
            &mut Vec<(Entity, PathBuf, Entity, i32, String, String)>,
        ),
    ) -> Result<Self, &'static str> {
        for mut row in documents {
            if row.path.0 != request.path
                || row.parent.parent() != request.server
                || row.connection.0 != Some(transport.identity)
            {
                continue;
            }
            let (entity, closed, contents) = (row.entity, row.closed, row.contents);
            if !closed && contents.is_some_and(|c| c.language != request.language) {
                return Err("document already has another language");
            }
            if closed || contents.is_none_or(|c| c.text != request.text) {
                let Some(version) = row.document.version.checked_add(1) else {
                    return Err("document version exhausted");
                };
                if closed {
                    let _ = crate::WireNotificationSent::from((
                        &**transport,
                        uri,
                        request.language.as_str(),
                        version,
                        request.text.as_str(),
                    ));
                } else {
                    let _ = crate::WireNotificationSent::from((
                        &**transport,
                        uri,
                        version,
                        request.text.as_str(),
                    ));
                }
                row.document.version = version;
                commands.entity(entity).remove::<Closed>().insert(Contents {
                    language: request.language.clone(),
                    text: request.text.clone(),
                });
            }
            pending.push((
                request.server,
                request.path.clone(),
                entity,
                row.document.version,
                request.language.clone(),
                request.text.clone(),
            ));
            return Ok(Self(Some((entity, row.document.version))));
        }
        Ok(Self(None))
    }
}

#[derive(Clone, Copy)]
struct SpawnedOpenDocument(Entity, i32);

impl
    From<(
        &mut Commands<'_, '_>,
        &OpenDocument,
        &Transport,
        &str,
        DocumentPath,
        &mut Vec<(Entity, PathBuf, Entity, i32, String, String)>,
    )> for SpawnedOpenDocument
{
    fn from(
        (commands, request, transport, uri, path, pending): (
            &mut Commands<'_, '_>,
            &OpenDocument,
            &Transport,
            &str,
            DocumentPath,
            &mut Vec<(Entity, PathBuf, Entity, i32, String, String)>,
        ),
    ) -> Self {
        let _ = crate::WireNotificationSent::from((
            &**transport,
            uri,
            request.language.as_str(),
            1,
            request.text.as_str(),
        ));
        let entity = commands
            .spawn((
                Name::new(request.path.to_string_lossy().into_owned()),
                path,
                Document { version: 1 },
                Contents {
                    language: request.language.clone(),
                    text: request.text.clone(),
                },
                ChildOf(request.server),
            ))
            .id();
        pending.push((
            request.server,
            request.path.clone(),
            entity,
            1,
            request.language.clone(),
            request.text.clone(),
        ));
        Self(entity, 1)
    }
}

type PendingUpdate = (Entity, i32, Option<(String, String)>);

struct PendingDocumentUpdate<'a>(
    &'a mut [(Entity, PathBuf, Entity, i32, String, String)],
    &'a OpenDocument,
    &'a Transport,
    &'a str,
);

impl TryFrom<PendingDocumentUpdate<'_>> for Option<PendingUpdate> {
    type Error = &'static str;

    fn try_from(
        PendingDocumentUpdate(pending, request, transport, uri): PendingDocumentUpdate<'_>,
    ) -> Result<Self, &'static str> {
        for (server, candidate, entity, version, language, text) in pending.iter_mut() {
            if *server != request.server || *candidate != request.path {
                continue;
            }
            if *language != request.language {
                return Err("document already has another language");
            }
            let mut updated = None;
            if *text != request.text {
                let Some(next) = version.checked_add(1) else {
                    return Err("document version exhausted");
                };
                let _ = crate::WireNotificationSent::from((
                    &**transport,
                    uri,
                    next,
                    request.text.as_str(),
                ));
                *version = next;
                text.clone_from(&request.text);
                updated = Some((language.clone(), text.clone()));
            }
            return Ok(Some((*entity, *version, updated)));
        }
        Ok(None)
    }
}

fn open(
    requests: Populated<(Entity, &OpenDocument, Option<&DocumentBinding>)>,
    servers: Query<
        (
            Option<&Transport>,
            &ServerKey,
            Has<Stopped>,
            Has<ServerFailure>,
        ),
        With<Server>,
    >,
    mut documents: Query<OpenDocumentRow>,
    mut commands: Commands,
) {
    let mut pending = Vec::<(Entity, PathBuf, Entity, i32, String, String)>::new();
    for (owner, request, binding) in &requests {
        let Ok((transport, _, stopped, failed)) = servers.get(request.server) else {
            commands
                .entity(owner)
                .remove::<OpenDocument>()
                .insert(DocumentFailure("language server no longer exists".into()));
            continue;
        };
        if stopped || failed {
            commands
                .entity(owner)
                .remove::<OpenDocument>()
                .insert(DocumentFailure("language server is unavailable".into()));
            continue;
        }
        let Some(transport) = transport else { continue };
        let path = DocumentPath(request.path.clone());
        let Some(uri) = Option::<String>::from(DocumentUri(&path.0)) else {
            commands
                .entity(owner)
                .remove::<OpenDocument>()
                .insert(DocumentFailure(
                    "document path must identify an absolute file URI".into(),
                ));
            continue;
        };
        let target = match Option::<PendingUpdate>::try_from(PendingDocumentUpdate(
            pending.as_mut_slice(),
            request,
            transport,
            uri.as_str(),
        )) {
            Ok(Some((entity, version, updated))) => {
                if let Some((language, text)) = updated {
                    commands
                        .entity(entity)
                        .insert((Document { version }, Contents { language, text }));
                }
                Some((entity, version))
            }
            Ok(None) => match ExistingOpenDocument::try_from((
                &mut documents,
                &mut commands,
                request,
                transport,
                uri.as_str(),
                &mut pending,
            )) {
                Ok(target) => target.0,
                Err(error) => {
                    commands
                        .entity(owner)
                        .remove::<OpenDocument>()
                        .insert(DocumentFailure(error.into()));
                    continue;
                }
            },
            Err(error) => {
                commands
                    .entity(owner)
                    .remove::<OpenDocument>()
                    .insert(DocumentFailure(error.into()));
                continue;
            }
        };
        let (document, version) = match target {
            Some(target) => target,
            None => {
                let spawned = SpawnedOpenDocument::from((
                    &mut commands,
                    request,
                    transport,
                    uri.as_str(),
                    path,
                    &mut pending,
                ));
                (spawned.0, spawned.1)
            }
        };
        let mut owner = commands.entity(owner);
        if binding.is_none_or(|binding| binding.0 != document) {
            owner.insert(DocumentBinding(document));
        }
        owner
            .remove::<(OpenDocument, DocumentFailure)>()
            .insert(DocumentApplied {
                document,
                version,
                revision: request.revision,
            });
    }
}

fn change(
    mut requests: PopulatedMessageReader<ChangeDocument>,
    bindings: Query<&DocumentBinding>,
    mut documents: Query<
        (
            &DocumentPath,
            &mut Document,
            &ChildOf,
            &DocumentConnection,
            Option<&mut Contents>,
        ),
        Without<Closed>,
    >,
    transports: Query<&Transport>,
    mut commands: Commands,
) {
    let mut ordered = Vec::new();
    let mut newest = HashMap::new();
    for request in requests.read() {
        newest.insert((request.owner, request.path.as_path()), ordered.len());
        ordered.push(request);
    }
    for (index, request) in ordered.into_iter().enumerate() {
        if newest.get(&(request.owner, request.path.as_path())) != Some(&index) {
            continue;
        }
        let Ok(binding) = bindings.get(request.owner) else {
            continue;
        };
        let Ok((path, mut document, parent, connection, contents)) = documents.get_mut(binding.0)
        else {
            continue;
        };
        if path.0 != request.path {
            continue;
        }
        let Ok(transport) = transports.get(parent.parent()) else {
            continue;
        };
        if connection.0 != Some(transport.identity) {
            continue;
        }
        let Some(uri) = Option::<String>::from(DocumentUri(&path.0)) else {
            continue;
        };
        let Some(version) = document.version.checked_add(1) else {
            commands
                .entity(request.owner)
                .insert(DocumentFailure("document version exhausted".into()));
            continue;
        };
        let _ = crate::WireNotificationSent::from((
            &**transport,
            uri.as_str(),
            version,
            request.text.as_str(),
        ));
        document.version = version;
        if let Some(mut contents) = contents {
            contents.text.clone_from(&request.text);
        }
        commands
            .entity(request.owner)
            .remove::<DocumentFailure>()
            .insert(DocumentApplied {
                document: binding.0,
                version,
                revision: request.revision,
            });
    }
}
