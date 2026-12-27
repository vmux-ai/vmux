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
            PreUpdate,
            (PointerSet::Receive, PointerSet::Apply, PointerSet::Route).chain(),
        )
        .configure_sets(
            Update,
            (DomainSet::Command, DomainSet::Domain, DomainSet::Reconcile).chain(),
        )
        .configure_sets(
            Update,
            (CommandSet::WriteBarSnapshots, CommandSet::ReadRequests).chain(),
        )
        .configure_sets(
            Update,
            CommandSet::WriteBarSnapshots.before(DomainSet::Domain),
        )
        .configure_sets(
            Update,
            CommandSet::WriteBarRequests
                .in_set(DomainSet::Domain)
                .in_set(CommandSet::ReadRequests),
        )
        .configure_sets(
            Update,
            (SessionSet::CatalogPrepared, SessionSet::CatalogReady).chain(),
        )
        .configure_sets(
            Update,
            (
                SessionSet::HistoryPrepare,
                SessionSet::HistoryReady,
                SessionSet::TranscriptReady,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (LayoutSet::CefStateApply, LayoutSet::CefStateMirror).chain(),
        )
        .configure_sets(
            Update,
            (
                ToolCallSet::Resolve,
                ToolCallSet::Request,
                ToolCallSet::Dispatch,
                ToolCallSet::Flush,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (ToolQuerySet::Route, ToolQuerySet::Fallback).chain(),
        )
        .configure_sets(
            Update,
            (
                ToolOperationSet::Route,
                ToolOperationSet::Cancel,
                ToolOperationSet::Observe,
            )
                .chain(),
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
            PostUpdate,
            (
                LayoutProjectionSet::Source,
                LayoutProjectionSet::SourceFlush,
                LayoutProjectionSet::Derive,
                LayoutProjectionSet::DeriveFlush,
                LayoutProjectionSet::Publish,
            )
                .chain(),
        )
        .configure_sets(
            PostUpdate,
            (
                NativePresentationSet::Place,
                NativePresentationSet::Settle,
                NativePresentationSet::Sync,
                NativePresentationSet::Finalize,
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

#[crate::system_set]
pub enum ToolCallSet {
    Resolve,
    Request,
    Dispatch,
    Flush,
}

#[crate::system_set]
pub enum ToolQuerySet {
    Route,
    Fallback,
}

#[crate::system_set]
pub enum ToolOperationSet {
    Route,
    Cancel,
    Observe,
}

#[crate::system_set]
pub enum PointerSet {
    Receive,
    Apply,
    Route,
    Publish,
}

#[crate::system_set]
pub enum CommandSet {
    WriteBarSnapshots,
    ReadRequests,
    WriteBarRequests,
}

#[crate::system_set]
pub enum SessionSet {
    CatalogPrepared,
    CatalogReady,
    HistoryPrepare,
    HistoryReady,
    TranscriptReady,
    ModelSelection,
    ApprovalProjection,
}

#[crate::system_set]
pub enum LayoutSet {
    CurrentSpace,
    EffectiveStartup,
    TabDirectoryRebind,
    PrewarmPageOpen,
    PlacementCommit,
    CefStateApply,
    CefStateMirror,
    StackMotion,
}

#[crate::system_set]
pub enum LayoutProjectionSet {
    Source,
    SourceFlush,
    Derive,
    DeriveFlush,
    Publish,
}

#[crate::system_set]
pub enum NativePresentationSet {
    Place,
    Settle,
    Sync,
    Finalize,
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
        app.add_plugins((
            vmux_time::TimePlugin,
            PipelinePlugin,
            PrimitivesPlugin,
            PipelinePlugin,
        ));
        register_reversed_probes(&mut app);

        app.update();

        assert_eq!(app.world().resource::<StageTrace>().0, EXPECTED_STAGE_ORDER);
    }

    #[test]
    fn pipeline_executes_tool_stage_chains_in_strict_order() {
        let mut app = App::new();
        app.add_plugins(PipelinePlugin)
            .init_resource::<StageTrace>()
            .add_systems(Update, record("call_flush").in_set(ToolCallSet::Flush))
            .add_systems(
                Update,
                record("call_dispatch").in_set(ToolCallSet::Dispatch),
            )
            .add_systems(Update, record("call_request").in_set(ToolCallSet::Request))
            .add_systems(Update, record("call_resolve").in_set(ToolCallSet::Resolve))
            .add_systems(
                Update,
                record("query_fallback").in_set(ToolQuerySet::Fallback),
            )
            .add_systems(Update, record("query_route").in_set(ToolQuerySet::Route))
            .add_systems(
                Update,
                record("op_observe").in_set(ToolOperationSet::Observe),
            )
            .add_systems(Update, record("op_cancel").in_set(ToolOperationSet::Cancel))
            .add_systems(Update, record("op_route").in_set(ToolOperationSet::Route));

        app.update();

        let trace = &app.world().resource::<StageTrace>().0;
        let position = |label: &str| trace.iter().position(|item| *item == label).unwrap();
        assert!(position("call_resolve") < position("call_request"));
        assert!(position("call_request") < position("call_dispatch"));
        assert!(position("call_dispatch") < position("call_flush"));
        assert!(position("query_route") < position("query_fallback"));
        assert!(position("op_route") < position("op_cancel"));
        assert!(position("op_cancel") < position("op_observe"));
    }

    #[test]
    fn pipeline_executes_shared_feature_stage_chains_in_strict_order() {
        let mut app = App::new();
        app.add_plugins(PipelinePlugin)
            .init_resource::<StageTrace>()
            .add_systems(PreUpdate, record("ptr_route").in_set(PointerSet::Route))
            .add_systems(PreUpdate, record("ptr_apply").in_set(PointerSet::Apply))
            .add_systems(PreUpdate, record("ptr_receive").in_set(PointerSet::Receive))
            .add_systems(Update, record("cmd_read").in_set(CommandSet::ReadRequests))
            .add_systems(
                Update,
                record("cmd_bar_req").in_set(CommandSet::WriteBarRequests),
            )
            .add_systems(
                Update,
                record("cmd_snap").in_set(CommandSet::WriteBarSnapshots),
            )
            .add_systems(Update, record("cat_ready").in_set(SessionSet::CatalogReady))
            .add_systems(
                Update,
                record("cat_prep").in_set(SessionSet::CatalogPrepared),
            )
            .add_systems(
                Update,
                record("tr_ready").in_set(SessionSet::TranscriptReady),
            )
            .add_systems(
                Update,
                record("hist_ready").in_set(SessionSet::HistoryReady),
            )
            .add_systems(
                Update,
                record("hist_prep").in_set(SessionSet::HistoryPrepare),
            )
            .add_systems(
                Update,
                record("cef_mirror").in_set(LayoutSet::CefStateMirror),
            )
            .add_systems(Update, record("cef_apply").in_set(LayoutSet::CefStateApply))
            .add_systems(
                PostUpdate,
                record("proj_publish").in_set(LayoutProjectionSet::Publish),
            )
            .add_systems(
                PostUpdate,
                record("proj_derive_flush").in_set(LayoutProjectionSet::DeriveFlush),
            )
            .add_systems(
                PostUpdate,
                record("proj_derive").in_set(LayoutProjectionSet::Derive),
            )
            .add_systems(
                PostUpdate,
                record("proj_source_flush").in_set(LayoutProjectionSet::SourceFlush),
            )
            .add_systems(
                PostUpdate,
                record("proj_source").in_set(LayoutProjectionSet::Source),
            )
            .add_systems(
                PostUpdate,
                record("nat_finalize").in_set(NativePresentationSet::Finalize),
            )
            .add_systems(
                PostUpdate,
                record("nat_sync").in_set(NativePresentationSet::Sync),
            )
            .add_systems(
                PostUpdate,
                record("nat_settle").in_set(NativePresentationSet::Settle),
            )
            .add_systems(
                PostUpdate,
                record("nat_place").in_set(NativePresentationSet::Place),
            );

        app.update();

        let trace = &app.world().resource::<StageTrace>().0;
        let position = |label: &str| trace.iter().position(|item| *item == label).unwrap();
        assert!(position("ptr_receive") < position("ptr_apply"));
        assert!(position("ptr_apply") < position("ptr_route"));
        assert!(position("cmd_snap") < position("cmd_read"));
        assert!(position("cmd_snap") < position("cmd_bar_req"));
        assert!(position("cat_prep") < position("cat_ready"));
        assert!(position("hist_prep") < position("hist_ready"));
        assert!(position("hist_ready") < position("tr_ready"));
        assert!(position("cef_apply") < position("cef_mirror"));
        assert!(position("proj_source") < position("proj_source_flush"));
        assert!(position("proj_source_flush") < position("proj_derive"));
        assert!(position("proj_derive") < position("proj_derive_flush"));
        assert!(position("proj_derive_flush") < position("proj_publish"));
        assert!(position("nat_place") < position("nat_settle"));
        assert!(position("nat_settle") < position("nat_sync"));
        assert!(position("nat_sync") < position("nat_finalize"));
    }
}
