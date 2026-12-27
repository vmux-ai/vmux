use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_dx::ExecutionSet;
use vmux_dx::demo_cli::{
    DemoCliAsync, DemoCliOutput, DemoCliPublish, DemoCliRecord, DemoCliReview, DemoCliSet,
};
use vmux_dx::host_steps::{NativeRunner, NativeStep, ReadyNativeStep};
use vmux_dx::steps::{DemoCommandStep, ScreenshotCommandStep};
use vmux_ecs::cli::CliOutcome;

pub struct DemoDxPlugin;

impl Plugin for DemoDxPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_demo::DemoPlugin)
            .add_systems(
                Update,
                (start_demo, complete_demo, run_screenshot).in_set(ExecutionSet::Dispatch),
            )
            .add_systems(
                Update,
                (review, record, publish).in_set(DemoCliSet::Execute),
            )
            .add_systems(Update, collect_async.in_set(DemoCliSet::Report));
    }
}

struct RenderedReviewPack(String);

impl From<&vmux_demo::DemoReviewPack> for RenderedReviewPack {
    fn from(pack: &vmux_demo::DemoReviewPack) -> Self {
        let mut lines = vec![format!("Review pack written to {}", pack.pack_path)];
        for d in &pack.demos {
            let extracted = d.keyframes.iter().filter(|kf| kf.extracted).count();
            lines.push(format!(
                "  [demo] {} — {} chapter(s) ({extracted} keyframe(s)), {} checklist item(s)",
                d.slug,
                d.keyframes.len(),
                d.user_impact_checklist.len()
            ));
        }
        for s in &pack.screenshots {
            let state = if s.exists { "ready" } else { "missing" };
            lines.push(format!(
                "  [shot] {} ({state}, {} bytes) — {}",
                s.slug, s.bytes, s.output_path
            ));
        }
        if !pack.ffmpeg_available {
            lines.push("  [note] ffmpeg not found; keyframes fell back to poster paths".into());
        }
        Self(lines.join("\n"))
    }
}

fn start_demo(
    steps: Query<(&DemoCommandStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
    mut commands: Commands,
) {
    let Some((step, target)) = steps.iter().next() else {
        return;
    };
    runner.mark_submitted(target.entity);
    commands
        .entity(target.entity)
        .insert(vmux_demo::DemoRunSpec {
            root_op: target.captured.root,
            attempt: target.attempt.0,
            root: target.checkout.root.clone(),
            options: vmux_demo::DemoOptions::from(&step.0),
        });
}

fn complete_demo(
    mut completed: MessageReader<vmux_demo::DemoRunCompleted>,
    submitted: Query<(), With<DemoCommandStep>>,
    runner: NativeRunner,
) {
    for event in completed.read() {
        if !submitted.contains(event.entity) {
            continue;
        }
        runner.complete(
            event.entity,
            event.context,
            event.attempt,
            event.result.clone(),
        );
    }
}

fn run_screenshot(
    steps: Query<(&ScreenshotCommandStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let plan = match vmux_demo::StudioScreenshotPlan::try_from(&step.0) {
            Ok(plan) => plan,
            Err(error) => {
                runner.mark_submitted(target.entity);
                runner.complete(
                    target.entity,
                    target.captured.root,
                    target.attempt.0,
                    Err(error.to_string()),
                );
                break;
            }
        };
        if runner.spawn(
            &target,
            "Capture studio screenshot",
            move |checkout, _, _, _, _| plan.run(&checkout.root),
        ) {
            break;
        }
    }
}

fn review(
    requests: Query<(Entity, &DemoCliReview), (Without<DemoCliOutput>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, req) in &requests {
        let outcome = vmux_demo::DemoReviewPack::try_from(&vmux_demo::DemoReviewSpec {
            root: req.root.clone(),
            spec: req.spec.clone(),
            demos_ron: req.demos_ron.clone(),
            media_dir: req.media_dir.clone(),
            out_dir: req.out_dir.clone(),
            slugs: req.slugs.clone(),
            ffmpeg_bin: None,
        });
        match outcome {
            Ok(pack) => match if req.json {
                serde_json::to_string_pretty(&pack).map_err(|e| e.to_string())
            } else {
                Ok(RenderedReviewPack::from(&pack).0)
            } {
                Ok(rendered) => {
                    commands
                        .entity(entity)
                        .insert(DemoCliOutput { ok: true, rendered });
                }
                Err(e) => {
                    commands.entity(entity).insert(CliOutcome(Err(e)));
                }
            },
            Err(e) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(e.to_string())));
            }
        }
    }
}

fn record(
    requests: Query<(Entity, &DemoCliRecord), (Without<CliOutcome>, Without<DemoCliAsync>)>,
    mut commands: Commands,
) {
    for (entity, req) in &requests {
        let options = vmux_demo::DemoOptions {
            spec: req.spec.clone(),
            demos_ron: req.demos_ron.clone(),
            app_bundle: req.app_bundle.clone(),
            web_dist: req.web_dist.clone(),
            out_dir: req.out_dir.clone(),
            wallpaper: req.wallpaper.clone(),
            only: req.slugs.clone(),
            jobs: req.jobs,
            screenshots: req.screenshots,
            only_stale: req.only_stale,
            ..Default::default()
        };
        commands.entity(entity).insert((
            DemoCliAsync,
            vmux_demo::DemoRunSpec {
                root_op: entity,
                attempt: 1,
                root: req.root.clone(),
                options,
            },
        ));
    }
}

fn publish(
    requests: Query<(Entity, &DemoCliPublish), (Without<CliOutcome>, Without<DemoCliAsync>)>,
    mut commands: Commands,
) {
    for (entity, req) in &requests {
        let default_manifest = PathBuf::from("/tmp/vmux-demos-out/manifest.json");
        let publish_manifest = req.manifest.clone().or_else(|| {
            (!req.verify_cdn && default_manifest.is_file()).then_some(default_manifest)
        });
        let verify_cdn = req.verify_cdn || publish_manifest.is_none();
        let options = vmux_demo::DemoOptions {
            spec: req.spec.clone(),
            demos_ron: req.demos_ron.clone(),
            only: req.slugs.clone(),
            publish_manifest,
            verify_cdn,
            ..Default::default()
        };
        commands.entity(entity).insert((
            DemoCliAsync,
            vmux_demo::DemoRunSpec {
                root_op: entity,
                attempt: 1,
                root: req.root.clone(),
                options,
            },
        ));
    }
}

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
    use std::fs;

    use vmux_dx::DxPlugin;
    use vmux_dx::demo_cli::DemoCliReportOutput;
    use vmux_ecs::cli::CliInvocation;
    use vmux_ecs::time::TimePlugin;

    use super::*;

    #[test]
    fn demo_cli_review_emits_json_review_pack() {
        let dir = vmux_test::TestTempDir::new("vmux-cli-demo-review").expect("tempdir");
        let root = dir.path();
        fs::create_dir_all(root.join("website/public/demos")).expect("demos dir");
        fs::write(
            root.join("website/public/demos/sample.jpg"),
            b"poster-bytes",
        )
        .expect("poster");
        fs::write(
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
        fs::write(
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
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_dx::JobsPlugin,
            vmux_feature::RegistryPlugin,
            DxPlugin,
            DemoDxPlugin,
        ));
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
