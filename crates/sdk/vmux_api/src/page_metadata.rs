pub use vmux_ecs::channel::wire::page_metadata::{PageIdentity, PageMetadata};

#[vmux_api::contract(Default, Eq)]
pub struct ActiveTask {
    pub name: String,
    pub description: String,
    pub stage: String,
    pub stage_name: String,
    pub runtime: String,
}
