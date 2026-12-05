pub use vmux_artifact::store::{PackageStore, Receipt, Resolution};

pub fn lsp_store() -> PackageStore {
    PackageStore::at(vmux_ecs::profile::ProfilePaths::current().lsp())
}
