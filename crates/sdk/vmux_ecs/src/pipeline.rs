use bevy_app::{App, Last, Plugin, PostUpdate, PreUpdate, Update};
use bevy_ecs::prelude::IntoScheduleConfigs;

pub struct PipelinePlugin;

impl Plugin for PipelinePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PreUpdate,
            (
                IngressSet::ChannelDrain,
                IngressSet::Input,
                IngressSet::UiIpcDispatch,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (DomainSet::Command, DomainSet::Domain, DomainSet::Reconcile).chain(),
        )
        .configure_sets(
            PostUpdate,
            (
                PresentSet::Layout,
                PresentSet::ProjectUi,
                PresentSet::Present,
            )
                .chain(),
        )
        .configure_sets(
            Last,
            (
                FinalizeSet::Persist,
                FinalizeSet::Shutdown,
                FinalizeSet::Cleanup,
            )
                .chain(),
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[crate::system_set]
pub enum IngressSet {
    ChannelDrain,
    Input,
    UiIpcDispatch,
}

#[crate::system_set]
pub enum DomainSet {
    Command,
    Domain,
    Reconcile,
}

#[crate::system_set]
pub enum PresentSet {
    Layout,
    ProjectUi,
    Present,
}

#[crate::system_set]
pub enum FinalizeSet {
    Persist,
    Shutdown,
    Cleanup,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PrimitivesPlugin;
    use bevy_ecs::prelude::{ResMut, Resource};

    #[derive(Resource, Default)]
    struct StageTrace(Vec<&'static str>);

    fn record(label: &'static str) -> impl FnMut(ResMut<StageTrace>) {
        move |mut trace: ResMut<StageTrace>| {
            trace.0.push(label);
        }
    }

    fn register_reversed_probes(app: &mut App) {
        app.init_resource::<StageTrace>()
            .add_systems(Last, record("cleanup").in_set(FinalizeSet::Cleanup))
            .add_systems(Last, record("shutdown").in_set(FinalizeSet::Shutdown))
            .add_systems(Last, record("persist").in_set(FinalizeSet::Persist))
            .add_systems(PostUpdate, record("present").in_set(PresentSet::Present))
            .add_systems(
                PostUpdate,
                record("project_ui").in_set(PresentSet::ProjectUi),
            )
            .add_systems(PostUpdate, record("layout").in_set(PresentSet::Layout))
            .add_systems(Update, record("reconcile").in_set(DomainSet::Reconcile))
            .add_systems(Update, record("domain").in_set(DomainSet::Domain))
            .add_systems(Update, record("command").in_set(DomainSet::Command))
            .add_systems(
                PreUpdate,
                record("ui_ipc_dispatch").in_set(IngressSet::UiIpcDispatch),
            )
            .add_systems(PreUpdate, record("input").in_set(IngressSet::Input))
            .add_systems(
                PreUpdate,
                record("channel_drain").in_set(IngressSet::ChannelDrain),
            );
    }

    const EXPECTED_STAGE_ORDER: &[&str] = &[
        "channel_drain",
        "input",
        "ui_ipc_dispatch",
        "command",
        "domain",
        "reconcile",
        "layout",
        "project_ui",
        "present",
        "persist",
        "shutdown",
        "cleanup",
    ];

    #[test]
    fn pipeline_executes_all_schedule_stages_in_strict_order() {
        let mut app = App::new();
        app.add_plugins(PipelinePlugin);
        register_reversed_probes(&mut app);

        app.update();

        assert_eq!(app.world().resource::<StageTrace>().0, EXPECTED_STAGE_ORDER);
    }

    #[test]
    fn pipeline_plugin_is_idempotent_and_acyclic_with_primitives_plugin() {
        let mut app = App::new();
        app.add_plugins((PipelinePlugin, PrimitivesPlugin, PipelinePlugin));
        register_reversed_probes(&mut app);

        app.update();

        assert_eq!(app.world().resource::<StageTrace>().0, EXPECTED_STAGE_ORDER);
    }
}
