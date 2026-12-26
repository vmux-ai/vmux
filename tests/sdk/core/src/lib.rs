pub mod counter;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use moonshine_save::prelude::*;
use std::collections::HashSet;
use vmux_app::VmuxEcsPlugin;
use vmux_app::ecs::store::SchemaPlugin;
use vmux_app::ecs::{
    Cwd, IdentityIndex, IdentityIndexPlugin, IdentityIndexSet, OperationCompleted, OperationState,
    Revision,
};

pub struct DocumentsPlugin;

impl Plugin for DocumentsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            VmuxEcsPlugin,
            IdentityIndexPlugin::<DocumentId, Document>::default(),
        ))
        .add_message::<RenameRequest>()
        .add_systems(
            Update,
            rename.after(IdentityIndexSet::of::<DocumentId, Document>()),
        );
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Hash, Reflect)]
#[component(immutable)]
#[reflect(Component)]
pub struct DocumentId(pub String);

#[derive(Component, Default, Reflect)]
#[reflect(Component)]
pub struct Document;

#[derive(Message)]
pub struct RenameRequest {
    pub operation: Entity,
    pub owner: Entity,
    pub id: DocumentId,
    pub name: String,
}

fn rename(
    mut requests: MessageReader<RenameRequest>,
    identities: Res<IdentityIndex<DocumentId, Document>>,
    operations: Query<&OperationState>,
    mut documents: Query<(&mut Name, &mut Revision), With<Document>>,
    mut commands: Commands,
) {
    let mut consumed = HashSet::new();
    for request in requests.read() {
        if !matches!(
            operations.get(request.operation),
            Ok(OperationState::Pending | OperationState::Running)
        ) {
            continue;
        }
        if !consumed.insert(request.operation) {
            continue;
        }
        let entity = match identities
            .scoped
            .entity(&(request.owner, request.id.clone()))
            .map_err(|vmux_app::ecs::IdentityLookupError::Duplicate((_, id))| {
                vmux_app::ecs::IdentityLookupError::Duplicate(id)
            }) {
            Ok(Some(entity)) => entity,
            _ => {
                commands.trigger(OperationCompleted {
                    entity: request.operation,
                    result: Err("document identity is unavailable".into()),
                });
                continue;
            }
        };
        let Ok((mut name, mut revision)) = documents.get_mut(entity) else {
            commands.trigger(OperationCompleted {
                entity: request.operation,
                result: Err("document was removed".into()),
            });
            continue;
        };
        let Some(next) = revision.next() else {
            commands.trigger(OperationCompleted {
                entity: request.operation,
                result: Err("document revision is exhausted".into()),
            });
            continue;
        };
        *name = Name::new(request.name.clone());
        *revision = next;
        commands.trigger(OperationCompleted {
            entity: request.operation,
            result: Ok(()),
        });
    }
}

pub struct DocumentStorePlugin;

impl Plugin for DocumentStorePlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<Document, Save>()
            .add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                bevy_asset::AssetPlugin::default(),
                SchemaPlugin::<DocumentStore>::default(),
            ))
            .add_observer(save_on::<SaveWorld<With<Document>>>)
            .add_observer(load_on::<LoadWorld>);
    }
}

#[vmux_ecs::store(Document, DocumentId, Name, Cwd, Revision)]
struct DocumentStore;

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_app::ecs::store::Types;
    use vmux_app::ecs::{IdentityLookupError, OperationBundle};

    #[test]
    fn independent_roots_share_components_and_complete_operations_without_a_ui() {
        let mut app = App::new();
        app.add_plugins(DocumentsPlugin);
        let first_root = app
            .world_mut()
            .spawn(Name::new("First application root"))
            .id();
        let second_root = app
            .world_mut()
            .spawn(Name::new("Second application root"))
            .id();
        let id = DocumentId("shared".into());
        let first = app
            .world_mut()
            .spawn((
                Document,
                id.clone(),
                Name::new("First"),
                Cwd("/first".into()),
                Revision(0),
                ChildOf(first_root),
            ))
            .id();
        let second = app
            .world_mut()
            .spawn((
                Document,
                id.clone(),
                Name::new("Second"),
                Cwd("/second".into()),
                Revision(0),
                ChildOf(second_root),
            ))
            .id();
        let operation = app
            .world_mut()
            .spawn(OperationBundle::try_new("document.rename").unwrap().running())
            .id();
        app.world_mut().write_message(RenameRequest {
            operation,
            owner: first_root,
            id: id.clone(),
            name: "Renamed".into(),
        });
        app.world_mut().write_message(RenameRequest {
            operation,
            owner: second_root,
            id: id.clone(),
            name: "Same-frame replay".into(),
        });
        app.update();
        let index = app
            .world()
            .resource::<IdentityIndex<DocumentId, Document>>();
        assert_eq!(
            index.scoped.entity(&(first_root, id.clone())).map_err(
                |IdentityLookupError::Duplicate((_, id))| { IdentityLookupError::Duplicate(id) }
            ),
            Ok(Some(first))
        );
        assert_eq!(
            index.scoped.entity(&(second_root, id.clone())).map_err(
                |IdentityLookupError::Duplicate((_, id))| { IdentityLookupError::Duplicate(id) }
            ),
            Ok(Some(second))
        );
        assert_eq!(
            index.identities.entity(&id),
            Err(IdentityLookupError::Duplicate(id))
        );
        assert_eq!(app.world().get::<Name>(first).unwrap().as_str(), "Renamed");
        assert_eq!(app.world().get::<Revision>(first).unwrap().0, 1);
        assert_eq!(app.world().get::<Name>(second).unwrap().as_str(), "Second");
        assert_eq!(app.world().get::<Revision>(second).unwrap().0, 0);
        assert_eq!(
            app.world().get::<OperationState>(operation),
            Some(&OperationState::Succeeded)
        );
        app.world_mut().write_message(RenameRequest {
            operation,
            owner: first_root,
            id: DocumentId("shared".into()),
            name: "Late replay".into(),
        });
        app.update();
        assert_eq!(app.world().get::<Name>(first).unwrap().as_str(), "Renamed");
        assert_eq!(app.world().get::<Revision>(first).unwrap().0, 1);
    }

    #[test]
    fn store_scope_is_selected_by_the_feature_instead_of_the_shared_data() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("documents.ron");
        let mut app = App::new();
        app.add_plugins((DocumentsPlugin, DocumentStorePlugin));
        let transient = app
            .world_mut()
            .spawn((
                Name::new("Transient"),
                Cwd("/temporary".into()),
                Revision(3),
            ))
            .id();
        assert!(app.world().get::<Save>(transient).is_none());
        app.world_mut().spawn((
            Document,
            DocumentId("saved".into()),
            Name::new("Saved"),
            Cwd("/saved".into()),
            Revision(4),
        ));
        let mut save = SaveWorld::<With<Document>>::into_file(path.clone());
        let filter = app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<Types<DocumentStore>>())
            .unwrap()
            .filter
            .clone();
        save.components = filter.clone();
        save.resources = filter;
        app.world_mut().trigger_save(save);
        app.update();
        let mut restored = App::new();
        restored.add_plugins((DocumentsPlugin, DocumentStorePlugin));
        restored
            .world_mut()
            .trigger_load(LoadWorld::default_from_file(path));
        restored.update();
        let mut documents = restored
            .world_mut()
            .query::<(&DocumentId, &Name, &Cwd, &Revision)>();
        let rows = documents.iter(restored.world()).collect::<Vec<_>>();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.0, "saved");
        assert_eq!(rows[0].1.as_str(), "Saved");
        assert_eq!(rows[0].2.0, std::path::PathBuf::from("/saved"));
        assert_eq!(rows[0].3.0, 4);
    }

    #[test]
    fn custom_app_composes_splits_side_panel_and_positioned_overlays_without_cef() {
        use vmux_app::prelude::*;

        let mut app = App::new();
        app.add_plugins((VmuxEcsPlugin, LayoutPlugin::default()));
        let root = app
            .world_mut()
            .spawn((
                Name::new("SDK Workspace"),
                OverlayViewport {
                    width: 1200.0,
                    height: 800.0,
                },
            ))
            .id();
        let panel = app
            .world_mut()
            .spawn((
                SidePanel,
                SidePanelEdge::Right,
                SidePanelMode::Docked,
                SidePanelOpen(false),
                SidePanelSize {
                    current: 260.0,
                    min: 180.0,
                    max: 400.0,
                },
                ChildOf(root),
            ))
            .id();
        let modal = app
            .world_mut()
            .spawn((
                Overlay,
                OverlayId("corner-modal".into()),
                OverlayOpen(false),
                OverlayPlacement::Viewport {
                    anchor: ViewportAnchor::BottomRight,
                    inset: OverlayInset { x: 20.0, y: 20.0 },
                },
                OverlaySize {
                    width: 300.0,
                    height: 180.0,
                },
                OverlayBehavior::default(),
                ChildOf(root),
            ))
            .id();

        app.world_mut().write_message(ToggleSidePanel { panel });
        app.world_mut()
            .write_message(ResizeSidePanel { panel, size: 500.0 });
        app.world_mut().write_message(OpenOverlay {
            overlay: modal,
            previous_focus: Some(panel),
        });
        app.update();

        assert!(app.world().get::<SidePanelOpen>(panel).unwrap().0);
        assert_eq!(
            app.world().get::<SidePanelSize>(panel).unwrap().current,
            400.0
        );
        assert_eq!(
            app.world().get::<OverlayBounds>(modal),
            Some(&OverlayBounds {
                x: 880.0,
                y: 600.0,
                width: 300.0,
                height: 180.0,
            })
        );
    }
}
