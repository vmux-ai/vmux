use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliOutcome;

use crate::Stage;

mod execute;
mod parse;

pub struct DemoCliPlugin;

impl Plugin for DemoCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((parse::ParsePlugin, execute::ExecutePlugin))
            .configure_sets(
                Update,
                (DemoCliSet::Parse, DemoCliSet::Execute, DemoCliSet::Report)
                    .chain()
                    .before(Stage::Initialize),
            )
            .add_systems(Update, report.in_set(DemoCliSet::Report));
        #[cfg(feature = "demo")]
        app.add_message::<vmux_demo::DemoRunCompleted>()
            .add_systems(Update, collect_async.in_set(DemoCliSet::Report));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum DemoCliSet {
    Parse,
    Execute,
    Report,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct DemoCliParsed;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliCheck {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub slugs: Vec<String>,
    pub stale: bool,
    pub warn_only: bool,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliRecord {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub slugs: Vec<String>,
    pub out_dir: PathBuf,
    pub app_bundle: Option<PathBuf>,
    pub web_dist: Option<PathBuf>,
    pub wallpaper: Option<PathBuf>,
    pub jobs: usize,
    pub screenshots: bool,
    pub only_stale: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliReview {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub media_dir: PathBuf,
    pub out_dir: PathBuf,
    pub slugs: Vec<String>,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliPublish {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub slugs: Vec<String>,
    pub manifest: Option<PathBuf>,
    pub verify_cdn: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliOutput {
    pub ok: bool,
    pub rendered: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliReportOutput(pub String);

#[cfg(feature = "demo")]
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct DemoCliAsync;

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

#[cfg(feature = "demo")]
fn collect_async(
    mut completed: MessageReader<vmux_demo::DemoRunCompleted>,
    pending: Query<(), With<DemoCliAsync>>,
    mut commands: Commands,
) {
    for event in completed.read() {
        if !pending.contains(event.entity) {
            continue;
        }
        let result = event.result.as_ref().map(|()| 0).map_err(Clone::clone);
        commands.entity(event.entity).insert(CliOutcome(result));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vmux_ecs::cli::CliInvocation;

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

        #[cfg(feature = "demo")]
        {
            let review_out_dir = root.join("review-pack");
            let review_entity = app
                .world_mut()
                .spawn(CliInvocation {
                    command: "dx.demo.review".into(),
                    arguments: BTreeMap::from([
                        ("root".into(), vec![root.as_os_str().to_os_string()]),
                        ("slug".into(), vec!["sample".into()]),
                        (
                            "media-dir".into(),
                            vec![root.join("website/public").as_os_str().to_os_string()],
                        ),
                        (
                            "out".into(),
                            vec![review_out_dir.as_os_str().to_os_string()],
                        ),
                        ("json".into(), vec!["true".into()]),
                    ]),
                })
                .id();
            app.update();

            assert_eq!(
                app.world()
                    .get::<CliOutcome>(review_entity)
                    .expect("result")
                    .0,
                Ok(0)
            );
            let review_out = &app
                .world()
                .get::<DemoCliReportOutput>(review_entity)
                .expect("review output")
                .0;
            let pack: vmux_demo::DemoReviewPack =
                serde_json::from_str(review_out).expect("valid review pack json");
            assert_eq!(pack.demos.len(), 1);
            assert_eq!(pack.demos[0].slug, "sample");
            assert!(
                review_out_dir
                    .join(vmux_demo::REVIEW_PACK_FILE_NAME)
                    .is_file()
            );
        }
    }
}
