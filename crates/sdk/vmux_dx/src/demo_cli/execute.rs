use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vmux_ecs::cli::CliOutcome;
use vmux_path::BoundedFile;

#[cfg(feature = "demo")]
use super::DemoCliAsync;
use super::{
    DemoCliCheck, DemoCliOutput, DemoCliPublish, DemoCliRecord, DemoCliReview, DemoCliSet,
};

pub(super) struct ExecutePlugin;

impl Plugin for ExecutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (check, review, record, publish).in_set(DemoCliSet::Execute),
        );
    }
}

const MAX_RON_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Deserialize)]
struct ScenariosSummary {
    #[serde(default)]
    defaults: ScenariosDefaults,
    #[serde(default)]
    demos: Vec<ScenarioDemoSummary>,
    #[serde(default)]
    screenshots: Vec<ScenarioShotSummary>,
}

#[derive(Default, Deserialize)]
struct ScenariosDefaults {
    #[serde(default)]
    watch_paths: Vec<String>,
}

#[derive(Deserialize)]
struct ScenarioDemoSummary {
    slug: String,
    #[serde(default)]
    watch_paths: Vec<String>,
    #[serde(default)]
    steps: Vec<ScenarioStepSummary>,
}

#[derive(Deserialize)]
struct ScenarioStepSummary {
    #[serde(default)]
    mark: bool,
}

#[derive(Deserialize)]
struct ScenarioShotSummary {
    slug: String,
}

#[derive(Deserialize)]
struct DemosManifestSummary {
    #[serde(default)]
    hero: Option<ManifestDemoSummary>,
    #[serde(default)]
    use_cases: Vec<ManifestDemoSummary>,
    #[serde(default)]
    features: Vec<ManifestDemoSummary>,
    #[serde(default)]
    feature_demos: Vec<ManifestDemoSummary>,
    #[serde(default)]
    demos: Vec<ManifestDemoSummary>,
}

#[derive(Deserialize)]
struct ManifestDemoSummary {
    slug: String,
    #[serde(default)]
    chapters: Vec<ron::Value>,
    #[serde(default)]
    ui_fingerprint: Option<String>,
}

#[derive(Serialize)]
struct DemoCheckJsonReport {
    ok: bool,
    demos_validated: usize,
    screenshots_validated: usize,
    stale_checked: bool,
    fresh: Vec<String>,
    stale: Vec<String>,
    details: Vec<String>,
}

struct LoadedCheckRon {
    scenarios: Option<ScenariosSummary>,
    manifest: Option<DemosManifestSummary>,
    details: Vec<String>,
}

impl From<(&Path, &Path)> for LoadedCheckRon {
    fn from((spec_path, demos_path): (&Path, &Path)) -> Self {
        let mut details = Vec::new();
        let ron_opts = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
        let scenarios =
            match BoundedFile::read_following_symlinks_to_string(spec_path, MAX_RON_BYTES) {
                Ok(src) => ron_opts.from_str(&src).map_or_else(
                    |e| {
                        details.push(format!("demo-scenarios ({}): {e}", spec_path.display()));
                        None
                    },
                    Some,
                ),
                Err(e) => {
                    details.push(format!("demo-scenarios ({}): {e}", spec_path.display()));
                    None
                }
            };
        let manifest =
            match BoundedFile::read_following_symlinks_to_string(demos_path, MAX_RON_BYTES) {
                Ok(src) => ron_opts.from_str(&src).map_or_else(
                    |e| {
                        details.push(format!("demos ({}): {e}", demos_path.display()));
                        None
                    },
                    Some,
                ),
                Err(e) => {
                    details.push(format!("demos ({}): {e}", demos_path.display()));
                    None
                }
            };
        Self {
            scenarios,
            manifest,
            details,
        }
    }
}

struct DemoCheckOutcome(std::result::Result<DemoCliOutput, String>);

impl From<&DemoCliCheck> for DemoCheckOutcome {
    fn from(req: &DemoCliCheck) -> Self {
        let resolve = |p: &Path| {
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                req.root.join(p)
            }
        };
        let (spec_path, demos_path) = (resolve(&req.spec), resolve(&req.demos_ron));
        let LoadedCheckRon {
            scenarios,
            manifest,
            mut details,
        } = LoadedCheckRon::from((spec_path.as_path(), demos_path.as_path()));
        let (mut demos_validated, mut screenshots_validated) = (0usize, 0usize);
        let (mut fresh, mut stale) = (Vec::new(), Vec::new());
        if let Some(sc) = scenarios {
            demos_validated = sc.demos.len();
            screenshots_validated = sc.screenshots.len();
            let selected: BTreeSet<&str> = req.slugs.iter().map(String::as_str).collect();
            let mut manifest_map = BTreeMap::new();
            if let Some(m) = manifest {
                for entry in m
                    .hero
                    .into_iter()
                    .chain(m.use_cases)
                    .chain(m.features)
                    .chain(m.feature_demos)
                    .chain(m.demos)
                {
                    manifest_map.insert(entry.slug, (entry.chapters.len(), entry.ui_fingerprint));
                }
            }
            for &slug in &selected {
                if !sc.demos.iter().any(|d| d.slug == slug)
                    && !sc.screenshots.iter().any(|s| s.slug == slug)
                {
                    details.push(format!("unknown demo or screenshot slug `{slug}`"));
                }
            }
            let base_hash =
                WatchDigest::from((req.root.as_path(), sc.defaults.watch_paths.as_slice())).0;
            for demo in sc
                .demos
                .iter()
                .filter(|d| selected.is_empty() || selected.contains(d.slug.as_str()))
            {
                let marked = 1 + demo.steps.iter().filter(|s| s.mark).count();
                if let Some((chapters, fp)) = manifest_map.get(&demo.slug) {
                    if *chapters > 0 && *chapters != marked {
                        details.push(format!("demo `{}` chapter count mismatch ({chapters} vs {marked} marked steps)", demo.slug));
                    }
                    if req.stale {
                        let scope_hash = if demo.watch_paths.is_empty() {
                            "-".to_owned()
                        } else {
                            WatchDigest::from((req.root.as_path(), demo.watch_paths.as_slice())).0
                        };
                        let prefix = format!("{base_hash}:{scope_hash}:");
                        if fp.as_deref().is_some_and(|v| v.starts_with(&prefix)) {
                            fresh.push(demo.slug.clone());
                        } else {
                            stale.push(demo.slug.clone());
                        }
                    }
                } else if req.stale {
                    stale.push(demo.slug.clone());
                }
            }
        }
        let ok = details.is_empty() && (!req.stale || stale.is_empty() || req.warn_only);
        let report = DemoCheckJsonReport {
            ok,
            demos_validated,
            screenshots_validated,
            stale_checked: req.stale,
            fresh,
            stale,
            details,
        };
        let rendered = if req.json {
            match serde_json::to_string_pretty(&report) {
                Ok(text) => text,
                Err(e) => return Self(Err(e.to_string())),
            }
        } else {
            RenderedCheck::from(&report).0
        };
        Self(Ok(DemoCliOutput { ok, rendered }))
    }
}

struct WatchDigest(String);

impl From<(&Path, &[String])> for WatchDigest {
    fn from((root, paths): (&Path, &[String])) -> Self {
        let mut stack: Vec<PathBuf> = paths
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| root.join(s))
            .collect();
        let mut files = Vec::new();
        while let Some(target) = stack.pop() {
            if target.is_file() {
                files.push(target);
            } else if target.is_dir()
                && let Ok(rd) = std::fs::read_dir(&target)
            {
                stack.extend(rd.flatten().map(|e| e.path()));
            }
        }
        files.sort();
        files.dedup();
        let mut hasher = Sha256::new();
        for path in files {
            if let Ok(bytes) = BoundedFile::read_regular(&path, 8 * 1024 * 1024) {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                hasher.update(rel.as_bytes());
                hasher.update([0u8]);
                hasher.update(&bytes);
                hasher.update([0u8]);
            }
        }
        let mut hex = String::with_capacity(16);
        for byte in hasher.finalize().iter().take(8) {
            hex.push_str(&format!("{byte:02x}"));
        }
        Self(hex)
    }
}

struct RenderedCheck(String);

impl From<&DemoCheckJsonReport> for RenderedCheck {
    fn from(r: &DemoCheckJsonReport) -> Self {
        let mut lines = vec![format!(
            "Validated {} demo(s) and {} screenshot(s).",
            r.demos_validated, r.screenshots_validated
        )];
        if r.stale_checked {
            lines.push(format!(
                "Freshness: {} fresh, {} stale.",
                r.fresh.len(),
                r.stale.len()
            ));
            for slug in &r.stale {
                lines.push(format!("  [stale] {slug}"));
            }
        }
        for detail in &r.details {
            lines.push(format!("  [error] {detail}"));
        }
        Self(lines.join("\n"))
    }
}

#[cfg(feature = "demo")]
struct RenderedReviewPack(String);

#[cfg(feature = "demo")]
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

#[cfg(not(feature = "demo"))]
struct FallbackDelegateResult(std::result::Result<u8, String>);

#[cfg(not(feature = "demo"))]
impl From<&Path> for FallbackDelegateResult {
    fn from(root: &Path) -> Self {
        let env = crate::environment::Environment::current();
        let checkout = crate::repository::Checkout {
            root: root.to_path_buf(),
            target: root.join("target"),
            build_target: None,
        };
        let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        let outcome = crate::native::NativeWeb(crate::native::Native::new(&checkout, env))
            .run_demo_delegate(&args)
            .map(|()| 0u8)
            .map_err(|error| error.to_string());
        Self(outcome)
    }
}

fn check(
    requests: Query<(Entity, &DemoCliCheck), (Without<DemoCliOutput>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, req) in &requests {
        match DemoCheckOutcome::from(req).0 {
            Ok(output) => {
                commands.entity(entity).insert(output);
            }
            Err(error) => {
                commands.entity(entity).insert(CliOutcome(Err(error)));
            }
        }
    }
}

fn review(
    requests: Query<(Entity, &DemoCliReview), (Without<DemoCliOutput>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (entity, req) in &requests {
        #[cfg(feature = "demo")]
        {
            let outcome = vmux_demo::DemoReviewPack::try_from(&vmux_demo::DemoReviewRequest {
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
        #[cfg(not(feature = "demo"))]
        {
            commands.entity(entity).insert(CliOutcome(
                FallbackDelegateResult::from(req.root.as_path()).0,
            ));
        }
    }
}

fn record(
    requests: Query<(Entity, &DemoCliRecord), Without<CliOutcome>>,
    #[cfg(feature = "demo")] active: Query<(), With<DemoCliAsync>>,
    mut commands: Commands,
) {
    for (entity, req) in &requests {
        #[cfg(feature = "demo")]
        {
            if active.contains(entity) {
                continue;
            }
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
                vmux_demo::DemoRunRequest {
                    root_op: entity,
                    attempt: 1,
                    root: req.root.clone(),
                    options,
                },
            ));
        }
        #[cfg(not(feature = "demo"))]
        {
            commands.entity(entity).insert(CliOutcome(
                FallbackDelegateResult::from(req.root.as_path()).0,
            ));
        }
    }
}

fn publish(
    requests: Query<(Entity, &DemoCliPublish), Without<CliOutcome>>,
    #[cfg(feature = "demo")] active: Query<(), With<DemoCliAsync>>,
    mut commands: Commands,
) {
    for (entity, req) in &requests {
        #[cfg(feature = "demo")]
        {
            if active.contains(entity) {
                continue;
            }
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
                vmux_demo::DemoRunRequest {
                    root_op: entity,
                    attempt: 1,
                    root: req.root.clone(),
                    options,
                },
            ));
        }
        #[cfg(not(feature = "demo"))]
        {
            commands.entity(entity).insert(CliOutcome(
                FallbackDelegateResult::from(req.root.as_path()).0,
            ));
        }
    }
}
