use bevy_ecs::prelude::*;
use bevy_reflect::prelude::*;
use moonshine_save::prelude::Save;
use vmux_contract::{ArchivedPage, ArchivedTabPage};
use vmux_ecs::CreatedAt;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct TabGroup;

#[derive(
    Component, Reflect, Default, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct Origin {
    pub(in crate::host::archive) space_id: String,
    pub(in crate::host::archive) tab_index: Option<usize>,
}

pub(super) struct ValidateMembership {
    pub(super) root: Entity,
    pub(super) page: ArchivedPage,
    pub(super) tab: Option<ArchivedTabPage>,
}

impl Command for ValidateMembership {
    type Out = Result<(), String>;

    fn apply(self, world: &mut World) -> Self::Out {
        let Some(origin) = world.get::<Origin>(self.root) else {
            return Err("archive origin is missing".into());
        };
        if origin.space_id != self.page.space_id
            || origin.tab_index != self.page.tab_index
            || world
                .get::<CreatedAt>(self.root)
                .is_none_or(|time| time.0 != self.page.closed_at)
            || world.get::<InvalidTopology>(self.root).is_some()
        {
            return Err("archive group membership conflicts".into());
        }
        if let Some(tab) = self.tab
            && (world
                .get::<Name>(self.root)
                .is_none_or(|name| name.as_str() != tab.tab_name)
                || world
                    .get::<TabDirectory>(self.root)
                    .is_none_or(|directory| directory.0 != tab.tab_startup_dir))
        {
            return Err("archive tab metadata conflicts".into());
        }
        Ok(())
    }
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct TabDirectory(pub(in crate::host::archive) Option<String>);

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct Materialized;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_layout::archive"]
pub(in crate::host::archive) struct InvalidTopology(pub(in crate::host::archive) String);
