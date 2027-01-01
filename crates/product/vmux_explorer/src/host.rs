use bevy_app::prelude::*;
use vmux_ecs::page::{HostedPage, PageManifestPlugin};
use vmux_manifest::manifest::ManifestPlugin;

pub use explorer::StackExplorerVisibility;

pub struct ExplorerPlugin;

impl Plugin for ExplorerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            feedback::ExplorerFeedbackPlugin,
            project::ProjectPagePlugin,
            explorer::ExplorerHostPlugin,
            PageManifestPlugin::new(ProjectsPage::manifest()).hosted(HostedPage::subtree(
                ProjectsPage::url(),
                ProjectsPage::manifest().title,
            )),
        ));
    }
}

#[vmux_page::page(page = "projects")]
struct ProjectsPage;

pub(crate) mod explorer;
pub(crate) mod feedback;
pub(crate) mod project;
mod project_form;
pub(crate) mod project_store;

#[cfg(test)]
mod tests {
    use std::any::type_name;

    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::*;
    use vmux_contract::event::ExplorerDirectoryExpanded;
    use vmux_manifest::manifest::FeatureManifest;

    fn assert_sparse_set<T: Component>(world: &mut World) {
        let id = world.register_component::<T>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet,
            "expected {} to use StorageType::SparseSet",
            type_name::<T>(),
        );
    }

    #[test]
    fn transient_marker_components_use_sparse_set_storage() {
        let mut world = World::new();

        assert_sparse_set::<super::explorer::ExplorerPanelSent>(&mut world);
        assert_sparse_set::<vmux_ecs::Dirty<super::explorer::ExplorerTree>>(&mut world);
        assert_sparse_set::<ExplorerDirectoryExpanded>(&mut world);
        assert_sparse_set::<super::explorer::ExplorerDirectoryLoading>(&mut world);
    }

    #[test]
    fn projects_page_manifest_owns_subtree_and_declares_project_permissions() {
        let manifest = super::ProjectsPage::manifest();
        assert_eq!(manifest.url, "vmux://projects/");
        assert!(manifest.owns_subtree);
        let feature = FeatureManifest::try_from(crate::Feature::MANIFEST.source).unwrap();
        let page = feature
            .pages
            .iter()
            .find(|page| page.url == "vmux://projects/")
            .expect("projects page in feature manifest");
        for permission in [
            "ProjectUiState",
            "ProjectFormUiState",
            "ProjectCreateRequest",
            "ProjectImportRequest",
            "ProjectCloneRequest",
            "ProjectSaveRequest",
            "ProjectArchiveRequest",
            "ProjectDeleteRequest",
            "ProjectCollectionViewRequest",
            "ProjectFolderPickRequest",
            "SessionScopeUiState",
            "RepositorySummaryUiState",
        ] {
            assert!(
                page.permissions.iter().any(|entry| entry == permission),
                "Projects page manifest is missing permission {permission}"
            );
        }
    }
}
