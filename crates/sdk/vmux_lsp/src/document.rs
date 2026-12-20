use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use crate::{
    Document, DocumentBinding, DocumentConnection, DocumentPath, DocumentUri, DocumentViews,
    Server, ServerFailure, ServerKey, Set, Stopped, Transport, TransportClient,
};

pub(crate) struct DocumentsPlugin;

impl Plugin for DocumentsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ChangeDocument>()
            .add_message::<CloseDocument>()
            .add_systems(
                Update,
                (close, cleanup, open, change, cleanup)
                    .chain()
                    .in_set(Set::Documents),
            );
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

type Unowned<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static DocumentPath,
        &'static ChildOf,
        &'static DocumentConnection,
        Option<&'static DocumentViews>,
    ),
    (With<Document>, Without<Closed>),
>;

fn cleanup(documents: Unowned, transports: Query<&Transport>, mut commands: Commands) {
    for (entity, path, parent, connection, views) in &documents {
        if views.is_some_and(|views| !views.0.is_empty()) {
            continue;
        }
        if let Ok(transport) = transports.get(parent.parent())
            && connection.0 == Some(transport.identity)
            && let Some(uri) = Option::<String>::from(DocumentUri(&path.0))
        {
            TransportClient(transport).did_close(&uri);
        }
        commands
            .entity(entity)
            .remove::<(Contents, crate::DiagnosticPath)>()
            .insert(Closed);
    }
}

type Servers<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static Transport>,
        &'static ServerKey,
        Has<Stopped>,
        Has<ServerFailure>,
    ),
    With<Server>,
>;

type Existing<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static DocumentPath,
        &'static mut Document,
        &'static ChildOf,
        &'static DocumentConnection,
        Has<Closed>,
        Option<&'static Contents>,
    ),
>;

#[derive(SystemParam)]
struct DocumentOpener<'w, 's> {
    documents: Existing<'w, 's>,
    commands: Commands<'w, 's>,
}

impl DocumentOpener<'_, '_> {
    fn fail(&mut self, owner: Entity, message: impl Into<String>) {
        self.commands
            .entity(owner)
            .remove::<OpenDocument>()
            .insert(DocumentFailure(message.into()));
    }

    fn apply_existing(
        &mut self,
        request: &OpenDocument,
        transport: &Transport,
        uri: &str,
        pending: &mut Vec<(Entity, PathBuf, Entity, i32, String, String)>,
    ) -> Result<Option<(Entity, i32)>, &'static str> {
        let client = TransportClient(transport);
        for (entity, candidate, mut document, parent, connection, closed, contents) in
            &mut self.documents
        {
            if candidate.0 != request.path
                || parent.parent() != request.server
                || connection.0 != Some(transport.identity)
            {
                continue;
            }
            if !closed && contents.is_some_and(|contents| contents.language != request.language) {
                return Err("document already has another language");
            }
            if closed || contents.is_none_or(|contents| contents.text != request.text) {
                let Some(version) = document.version.checked_add(1) else {
                    return Err("document version exhausted");
                };
                if closed {
                    client.did_open(uri, &request.language, version, &request.text);
                } else {
                    client.did_change(uri, version, &request.text);
                }
                document.version = version;
                self.commands
                    .entity(entity)
                    .remove::<Closed>()
                    .insert(Contents {
                        language: request.language.clone(),
                        text: request.text.clone(),
                    });
            }
            pending.push((
                request.server,
                request.path.clone(),
                entity,
                document.version,
                request.language.clone(),
                request.text.clone(),
            ));
            return Ok(Some((entity, document.version)));
        }
        Ok(None)
    }

    fn spawn_new(
        &mut self,
        request: &OpenDocument,
        transport: &Transport,
        uri: &str,
        path: DocumentPath,
        pending: &mut Vec<(Entity, PathBuf, Entity, i32, String, String)>,
    ) -> (Entity, i32) {
        TransportClient(transport).did_open(uri, &request.language, 1, &request.text);
        let entity = self
            .commands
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
        (entity, 1)
    }
}

type PendingUpdate = (Entity, i32, Option<(String, String)>);

struct PendingDocuments<'a>(&'a mut [(Entity, PathBuf, Entity, i32, String, String)]);

impl PendingDocuments<'_> {
    fn apply(
        &mut self,
        request: &OpenDocument,
        transport: &Transport,
        uri: &str,
    ) -> Result<Option<PendingUpdate>, &'static str> {
        for (server, candidate, entity, version, language, text) in self.0.iter_mut() {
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
                TransportClient(transport).did_change(uri, next, &request.text);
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
    requests: Query<(Entity, &OpenDocument, Option<&DocumentBinding>)>,
    servers: Servers,
    mut opener: DocumentOpener,
) {
    let mut pending = Vec::<(Entity, PathBuf, Entity, i32, String, String)>::new();
    for (owner, request, binding) in &requests {
        let Ok((transport, _, stopped, failed)) = servers.get(request.server) else {
            opener.fail(owner, "language server no longer exists");
            continue;
        };
        if stopped || failed {
            opener.fail(owner, "language server is unavailable");
            continue;
        }
        let Some(transport) = transport else { continue };
        let path = DocumentPath(request.path.clone());
        let Some(uri) = Option::<String>::from(DocumentUri(&path.0)) else {
            opener.fail(owner, "document path must identify an absolute file URI");
            continue;
        };
        let target = match PendingDocuments(&mut pending).apply(request, transport, &uri) {
            Ok(Some((entity, version, updated))) => {
                if let Some((language, text)) = updated {
                    opener
                        .commands
                        .entity(entity)
                        .insert((Document { version }, Contents { language, text }));
                }
                Some((entity, version))
            }
            Ok(None) => match opener.apply_existing(request, transport, &uri, &mut pending) {
                Ok(target) => target,
                Err(error) => {
                    opener.fail(owner, error);
                    continue;
                }
            },
            Err(error) => {
                opener.fail(owner, error);
                continue;
            }
        };
        let (document, version) = match target {
            Some(target) => target,
            None => opener.spawn_new(request, transport, &uri, path, &mut pending),
        };
        let mut owner = opener.commands.entity(owner);
        if binding.is_none_or(|binding| binding.0 != document) {
            owner.insert(DocumentBinding::new(document));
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

type Editable<'w, 's> = Query<
    'w,
    's,
    (
        &'static DocumentPath,
        &'static mut Document,
        &'static ChildOf,
        &'static DocumentConnection,
        Option<&'static mut Contents>,
    ),
    Without<Closed>,
>;

fn change(
    mut requests: MessageReader<ChangeDocument>,
    bindings: Query<&DocumentBinding>,
    mut documents: Editable,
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
        TransportClient(transport).did_change(&uri, version, &request.text);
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
