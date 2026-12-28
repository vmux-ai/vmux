use std::env;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};

use crate::Stage;

pub use model::{
    DemoCliAsync, DemoCliCheck, DemoCliOutput, DemoCliParsed, DemoCliPublish, DemoCliRecord,
    DemoCliReportOutput, DemoCliReview,
};

mod execute;
mod model;

pub struct DemoCliPlugin;

impl Plugin for DemoCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(execute::ExecutePlugin)
            .configure_sets(
                Update,
                (
                    DemoCliSet::Parse,
                    DemoCliSet::Execute,
                    DemoCliSet::Fallback,
                    DemoCliSet::Report,
                )
                    .chain()
                    .before(Stage::Initialize),
            )
            .add_systems(
                Update,
                (check_review, record_publish).in_set(DemoCliSet::Parse),
            )
            .add_systems(Update, report.in_set(DemoCliSet::Report));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DemoCliSet {
    Parse,
    Execute,
    Fallback,
    Report,
}

fn check_review(
    requests: Query<(Entity, &CliInvocation), (Without<DemoCliParsed>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        if !matches!(
            invocation.command.as_str(),
            "dx.demo.check" | "dx.demo.review"
        ) {
            continue;
        }
        let root = match CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(env::current_dir, Ok)
        {
            Ok(root) => root,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((DemoCliParsed, CliOutcome(Err(error.to_string()))));
                continue;
            }
        };
        let spec = CliArgOsValue::from((invocation, "spec"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demo-scenarios.ron"));
        let demos_ron = CliArgOsValue::from((invocation, "demos-ron"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demos.ron"));
        let slugs = CliArgValue::from((invocation, "slug"))
            .0
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let json = CliFlag::from((invocation, "json")).0;
        if invocation.command == "dx.demo.check" {
            commands.entity(entity).insert((
                DemoCliParsed,
                DemoCliCheck {
                    root,
                    spec,
                    demos_ron,
                    slugs,
                    stale: CliFlag::from((invocation, "stale")).0,
                    warn_only: CliFlag::from((invocation, "warn-only")).0,
                    json,
                },
            ));
        } else {
            let out_dir = CliArgOsValue::from((invocation, "out"))
                .0
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp/vmux-demos-review"));
            let media_dir = CliArgOsValue::from((invocation, "media-dir"))
                .0
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp/vmux-demos-out"));
            commands.entity(entity).insert((
                DemoCliParsed,
                DemoCliReview {
                    root,
                    spec,
                    demos_ron,
                    media_dir,
                    out_dir,
                    slugs,
                    json,
                },
            ));
        }
    }
}

fn record_publish(
    requests: Query<(Entity, &CliInvocation), (Without<DemoCliParsed>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        if !matches!(
            invocation.command.as_str(),
            "dx.demo.record" | "dx.demo.publish"
        ) {
            continue;
        }
        let root = match CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(env::current_dir, Ok)
        {
            Ok(root) => root,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((DemoCliParsed, CliOutcome(Err(error.to_string()))));
                continue;
            }
        };
        let spec = CliArgOsValue::from((invocation, "spec"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demo-scenarios.ron"));
        let demos_ron = CliArgOsValue::from((invocation, "demos-ron"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demos.ron"));
        let slugs = CliArgValue::from((invocation, "slug"))
            .0
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if invocation.command == "dx.demo.record" {
            let out_dir = CliArgOsValue::from((invocation, "out-dir"))
                .0
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp/vmux-demos-out"));
            let jobs = CliArgValue::from((invocation, "jobs"))
                .0
                .and_then(|r| r.parse::<usize>().ok())
                .filter(|n| *n >= 1)
                .unwrap_or(2);
            commands.entity(entity).insert((
                DemoCliParsed,
                DemoCliRecord {
                    root,
                    spec,
                    demos_ron,
                    slugs,
                    out_dir,
                    app_bundle: CliArgOsValue::from((invocation, "app-bundle"))
                        .0
                        .map(PathBuf::from),
                    web_dist: CliArgOsValue::from((invocation, "web-dist"))
                        .0
                        .map(PathBuf::from),
                    wallpaper: CliArgOsValue::from((invocation, "wallpaper"))
                        .0
                        .map(PathBuf::from),
                    jobs,
                    screenshots: CliFlag::from((invocation, "screenshots")).0,
                    only_stale: CliFlag::from((invocation, "only-stale")).0,
                },
            ));
        } else {
            commands.entity(entity).insert((
                DemoCliParsed,
                DemoCliPublish {
                    root,
                    spec,
                    demos_ron,
                    slugs,
                    manifest: CliArgOsValue::from((invocation, "manifest"))
                        .0
                        .map(PathBuf::from),
                    verify_cdn: CliFlag::from((invocation, "verify-cdn")).0,
                },
            ));
        }
    }
}

fn report(requests: Query<(Entity, &DemoCliOutput), Without<CliOutcome>>, mut commands: Commands) {
    for (entity, output) in &requests {
        println!("{}", output.rendered);
        let code = if output.ok { 0 } else { 1 };
        commands.entity(entity).insert((
            DemoCliReportOutput(output.rendered.clone()),
            CliOutcome(Ok(code)),
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn demo_cli_check_and_review_emit_json_reports() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("website/public/demos")).expect("demos dir");
        std::fs::write(
            root.join("website/public/demos/sample.jpg"),
            b"poster-bytes",
        )
        .expect("poster");
        std::fs::write(
            root.join("website/demos.ron"),
            r#"(
                media_base_url: "https://cdn.example.com",
                hero: (
                    slug: "sample",
                    title: "Sample Flow",
                    lead: "Verify sample demo.",
                    prompt: "",
                    video: "",
                    poster: "/demos/sample.jpg",
                    duration_sec: 5.0,
                    chapters: [
                        (start_sec: 0.0, title: "Overview", detail: "Inspect workspace."),
                    ],
                ),
            )"#,
        )
        .expect("demos.ron");
        std::fs::write(
            root.join("website/demo-scenarios.ron"),
            r#"(
                defaults: (
                    target_duration_sec: 5.0,
                    max_width: 1440,
                    profile: "gregor",
                    appearance_mode: "light",
                    appearance_preset: "default",
                    locale: "en-US",
                    desktop_binary: "vmux_desktop",
                    cli_binary: "vmux",
                    internal_scheme: "vmux://",
                ),
                agents: [(id: "codex", label: "Codex", command: "npx", args: [])],
                demos: [(
                    slug: "sample",
                    space_name: "Workspace",
                    steps: [(action: "open_page", url: "vmux://start/", hold_sec: 2.0)],
                )],
            )"#,
        )
        .expect("demo-scenarios.ron");

        let mut app = App::new();
        app.add_plugins(DemoCliPlugin);
        let check_entity = app
            .world_mut()
            .spawn(CliInvocation {
                command: "dx.demo.check".into(),
                arguments: BTreeMap::from([
                    ("root".into(), vec![root.as_os_str().to_os_string()]),
                    ("json".into(), vec!["true".into()]),
                ]),
            })
            .id();
        app.update();

        assert_eq!(
            app.world()
                .get::<CliOutcome>(check_entity)
                .expect("result")
                .0,
            Ok(0)
        );
        let check_out = &app
            .world()
            .get::<DemoCliReportOutput>(check_entity)
            .expect("output")
            .0;
        let check_json: serde_json::Value =
            serde_json::from_str(check_out).expect("valid check json");
        assert_eq!(check_json.get("ok").and_then(|v| v.as_bool()), Some(true));

        let stale_entity = app
            .world_mut()
            .spawn(CliInvocation {
                command: "dx.demo.check".into(),
                arguments: BTreeMap::from([
                    ("root".into(), vec![root.as_os_str().to_os_string()]),
                    ("stale".into(), vec!["true".into()]),
                    ("json".into(), vec!["true".into()]),
                ]),
            })
            .id();
        app.update();
        assert_eq!(
            app.world()
                .get::<CliOutcome>(stale_entity)
                .expect("stale result")
                .0,
            Ok(1)
        );
        let stale_out = &app
            .world()
            .get::<DemoCliReportOutput>(stale_entity)
            .expect("stale output")
            .0;
        let stale_json: serde_json::Value =
            serde_json::from_str(stale_out).expect("valid stale json");
        assert_eq!(stale_json.get("ok").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(
            stale_json
                .get("stale")
                .and_then(|v| v.as_array())
                .map(Vec::len),
            Some(1)
        );
    }
}
