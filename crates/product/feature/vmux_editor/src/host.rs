use bevy_app::prelude::*;

pub use crate::tool::FileToolPlugin;
pub use contract::ContractPlugin;
pub use editor::FileView;
pub use explorer::{GlobalSearchRequest, StackExplorerVisibility};
pub use lsp::LspPlugin;
pub use status::FileViewModeRequest;

#[vmux_page::page]
pub struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins((
            crate::ui::FilePage::plugin(),
            crate::ui::ProjectsPage::plugin(),
            crate::ui::PdfPage::plugin(),
            crate::ui::KnowledgePage::plugin(),
        ));
        app.add_plugins((
            vmux_feature::settings::SettingsSectionPlugin::<crate::EditorSettings>::default(),
            ContractPlugin,
            FileToolPlugin,
            LspPlugin,
            app_key::KeyPlugin,
            search::SearchPlugin,
            directory::DirectoryPlugin,
            command_bar::CommandBarPlugin,
        ))
        .add_plugins(panel::PanelPlugin)
        .add_plugins((
            page_open::PageOpenPlugin,
            project::ProjectPagePlugin,
            file_lifecycle::FileLifecyclePlugin,
            fold_store::FoldStorePlugin,
            workspace_edit::WorkspaceEditPlugin,
            feedback::FeedbackPlugin,
            status::StatusPlugin,
            address::AddressPlugin,
            viewport::ViewportPlugin,
            media::MediaPlugin,
            note::NotePlugin,
            editing::EditorPlugin,
            language::LanguagePlugin,
            shape::ShapePlugin,
            encoding::EncodingPlugin,
        ))
        .add_plugins((
            config_form::ConfigFormPlugin,
            navigation::NavigationPlugin,
            history::HistoryPlugin,
            explorer::ExplorerPlugin,
            knowledge_board::KnowledgeBoardPlugin,
            markdown_diff::MarkdownDiffPlugin,
            vmux_ecs::UiStatePlugin::<vmux_ecs::event::FileUiState>::default(),
        ))
        .add_plugins((
            vmux_ecs::page::PageManifestPlugin::new(Self::manifest())
                .route(vmux_ecs::host_spawn::HostSpawnRoute::scheme("file")),
            vmux_ecs::page::PageManifestPlugin::new(ProjectsPage::manifest()).hosted(
                vmux_ecs::page::HostedPage::subtree(
                    ProjectsPage::url(),
                    ProjectsPage::manifest().title,
                ),
            ),
            vmux_ecs::page::PageManifestPlugin::new(PdfPage::manifest()).hosted(
                vmux_ecs::page::HostedPage::subtree(PdfPage::url(), PdfPage::manifest().title),
            ),
        ));
    }
}

#[vmux_page::page(page = "projects")]
struct ProjectsPage;

#[vmux_page::page(page = "pdf")]
struct PdfPage;

pub mod contract;
pub mod edit;
pub mod encoding;
pub mod fold;
pub(crate) mod fold_filesystem;
pub(crate) mod fold_preferences;
mod fold_store;
pub(crate) mod highlight;
pub mod keymap;
pub mod lsp;
pub mod markdown;
pub mod shape;

mod address;
pub(crate) mod app_key;
mod command_bar;
pub(crate) mod config_form;
mod delivery;
pub(crate) mod directory;
pub(crate) mod editing;
pub(crate) mod editor;
pub(crate) mod explorer;
pub(crate) mod feedback;
mod file_jobs;
pub(crate) mod file_lifecycle;
mod file_loading;
mod file_watch;
mod file_writes;
pub(crate) mod history;
mod knowledge_board;
pub(crate) mod language;
mod markdown_diff;
pub(crate) mod media;
pub(crate) mod navigation;
pub(crate) mod note;
pub(crate) mod page_open;
pub(crate) mod panel;
mod parked_edits;
pub(crate) mod picker;
pub(crate) mod preview;
pub(crate) mod project;
mod project_form;
pub(crate) mod project_store;
pub(crate) mod search;
pub(crate) mod status;
pub(crate) mod viewport;
pub(crate) mod workspace_edit;
pub(crate) mod wrap;

#[cfg(test)]
mod tests {
    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::*;

    fn assert_sparse_set<T: Component>(world: &mut World) {
        let id = world.register_component::<T>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet,
            "expected {} to use StorageType::SparseSet",
            std::any::type_name::<T>(),
        );
    }

    #[test]
    fn transient_marker_components_use_sparse_set_storage() {
        let mut world = World::new();

        assert_sparse_set::<super::language::LspEditDirty>(&mut world);
        assert_sparse_set::<super::viewport::FoldsDirty>(&mut world);
        assert_sparse_set::<super::explorer::OutlineDirty>(&mut world);
        assert_sparse_set::<super::explorer::ExplorerPanelSent>(&mut world);
        assert_sparse_set::<super::explorer::OpenEditorsDirty>(&mut world);
        assert_sparse_set::<super::explorer::ExplorerTreeDirty>(&mut world);
        assert_sparse_set::<super::explorer::ExplorerDirectoryExpanded>(&mut world);
        assert_sparse_set::<super::explorer::ExplorerDirectoryLoading>(&mut world);
        assert_sparse_set::<super::note::NoteSent>(&mut world);
        assert_sparse_set::<super::note::NoteRevealLine>(&mut world);
        assert_sparse_set::<super::note::NoteEditing>(&mut world);
        assert_sparse_set::<super::status::FileInitialMetaSent>(&mut world);
        assert_sparse_set::<super::status::FileThemeSent>(&mut world);
        assert_sparse_set::<super::status::FileViewModeSent>(&mut world);
        assert_sparse_set::<super::status::FileKeymapSent>(&mut world);
        assert_sparse_set::<super::config_form::ConfigFormSent>(&mut world);
        assert_sparse_set::<super::file_lifecycle::MissingFileView>(&mut world);
        assert_sparse_set::<super::navigation::PendingGoto>(&mut world);
        assert_sparse_set::<super::parked_edits::Parked>(&mut world);
        assert_sparse_set::<super::lsp::manager::LspOpened>(&mut world);
        assert_sparse_set::<super::lsp::manager::LintRan>(&mut world);
    }
}
