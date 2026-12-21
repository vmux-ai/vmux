use bevy::prelude::*;
use moonshine_save::prelude::Save;
use vmux_ecs::{ArchivedPage, ArchivedTabPage, CreatedAt};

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

impl super::Materializer<'_, '_> {
    pub(super) fn validate_membership(
        world: &World,
        root: Entity,
        page: &ArchivedPage,
        tab: Option<&ArchivedTabPage>,
    ) -> Result<(), String> {
        let Some(origin) = world.get::<Origin>(root) else {
            return Err("archive origin is missing".into());
        };
        if origin.space_id != page.space_id
            || origin.tab_index != page.tab_index
            || world
                .get::<CreatedAt>(root)
                .is_none_or(|time| time.0 != page.closed_at)
            || world.get::<InvalidTopology>(root).is_some()
        {
            return Err("archive group membership conflicts".into());
        }
        if let Some(tab) = tab
            && (world
                .get::<Name>(root)
                .is_none_or(|name| name.as_str() != tab.tab_name)
                || world
                    .get::<TabDirectory>(root)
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
