use bevy_app::{App, AppExit};

fn main() -> AppExit {
    #[cfg(all(feature = "dx", feature = "runtime"))]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "tui" || arg == "start")
    {
        let mut app = App::new();
        app.add_plugins((
            vmux_dx::ManifestPlugin,
            vmux_tui::TuiPlugin,
            vmux_cli::CliRuntimePlugin,
        ));
        return app.run();
    }
    #[cfg(feature = "dx")]
    if let Some(code) = vmux_dx::updates::UpdatesPlugin::automatic() {
        return if code == 0 {
            AppExit::Success
        } else {
            AppExit::Error(std::num::NonZero::new(code).unwrap())
        };
    }
    #[cfg(feature = "dx")]
    {
        let args = std::env::args_os().skip(1);
        if vmux_dx::DxPlugin::selected(args) {
            let mut app = App::new();
            app.add_plugins((
                vmux_dx::DxPlugin,
                vmux_cli::ProductDxPlugin,
                vmux_cli::CliRuntimePlugin,
            ));
            return app.run();
        }
    }
    run()
}

#[cfg(feature = "runtime")]
fn run() -> AppExit {
    let snapshot_path = extract_inspect_snapshot_path();
    vmux_cli::CliRuntime::block_on(async {
        let mut app = App::new();
        app.world_mut().spawn((
            bevy_ecs::name::Name::new("CLI runtime"),
            vmux_inspect::RuntimeIdentity::from(vmux_api::inspect::RuntimeKind::Cli),
        ));
        app.add_plugins((vmux_inspect::InspectProbePlugin, vmux_cli::CliPlugin));
        let exit = app.run();
        if let Some(path) = snapshot_path {
            let correlation_id = 0x504d_0001;
            app.world_mut()
                .write_message(vmux_inspect::InspectRuntimesRequest { correlation_id });
            app.world_mut()
                .write_message(vmux_inspect::InspectGraphRequest { correlation_id });
            app.world_mut()
                .write_message(vmux_inspect::InspectSnapshotCaptureRequest {
                    correlation_id,
                    label: Some("postmortem".to_string()),
                });
            app.world_mut()
                .write_message(vmux_inspect::InspectTraceQueryRequest {
                    correlation_id,
                    query: vmux_api::inspect::TraceQuery::default(),
                });
            app.update();
            let runtime = app
                .world_mut()
                .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectRuntimesResponse>>(
                )
                .drain()
                .find(|resp| resp.correlation_id == correlation_id)
                .and_then(|resp| resp.runtimes.into_iter().next())
                .unwrap_or_else(|| {
                    vmux_api::inspect::RuntimeTargetRow::from(&vmux_inspect::RuntimeIdentity::from(
                        vmux_api::inspect::RuntimeKind::Cli,
                    ))
                });
            let graph = app
                .world_mut()
                .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectGraphResponse>>()
                .drain()
                .find(|resp| resp.correlation_id == correlation_id)
                .map(|resp| resp.graph)
                .unwrap_or_default();
            let trace = app
                .world_mut()
                .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectTraceQueryResponse>>()
                .drain()
                .find(|resp| resp.correlation_id == correlation_id)
                .map(|resp| resp.page)
                .unwrap_or_default();
            let snap_id = app
                .world_mut()
                .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectSnapshotCaptured>>(
                )
                .drain()
                .find(|resp| resp.correlation_id == correlation_id)
                .and_then(|resp| resp.result.ok())
                .map(|summary| summary.id);
            let snapshot = if let Some(id) = snap_id {
                app.world_mut()
                    .write_message(vmux_inspect::InspectDiffPrepareRequest {
                        correlation_id,
                        before_id: id.clone(),
                        after_id: Some(id),
                        live: false,
                    });
                app.update();
                app.world_mut()
                    .resource_mut::<bevy_ecs::message::Messages<vmux_inspect::InspectDiffPrepared>>(
                    )
                    .drain()
                    .find(|resp| resp.correlation_id == correlation_id)
                    .and_then(|resp| resp.result.ok())
                    .map(|(before, _)| (*before).clone())
                    .unwrap_or_default()
            } else {
                vmux_api::inspect::SnapshotData::default()
            };
            let archive =
                vmux_inspect::PostMortemArchive::from_parts(runtime, graph, snapshot, trace);
            if let Ok(bytes) = archive.encode() {
                let _ = vmux_path::AtomicFile::write_private(&path, &bytes);
            }
        }
        exit
    })
}

#[cfg(feature = "runtime")]
fn extract_inspect_snapshot_path() -> Option<std::path::PathBuf> {
    if let Ok(raw) = std::env::var("VMUX_INSPECT_SNAPSHOT")
        && !raw.trim().is_empty()
    {
        return Some(std::path::PathBuf::from(raw));
    }
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--inspect-snapshot" {
            return args.next().map(std::path::PathBuf::from);
        }
        if let Some(value) = arg
            .to_str()
            .and_then(|s| s.strip_prefix("--inspect-snapshot="))
            && !value.is_empty()
        {
            return Some(std::path::PathBuf::from(value));
        }
    }
    None
}

#[cfg(not(feature = "runtime"))]
fn run() -> AppExit {
    let mut app = App::new();
    app.add_plugins((
        vmux_dx::DxPlugin,
        vmux_cli::ProductDxPlugin,
        vmux_cli::CliRuntimePlugin,
    ));
    app.run()
}
