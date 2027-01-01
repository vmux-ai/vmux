use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::Duration;

use vmux_path::{AtomicPublication, BoundedRegular, FileCodecError};

use super::media::{DemosRonSync, EncodeJob};
use super::process::{IsolatedVmBoot, ProcessControl};
use super::publish::{DemoEnvConfig, PublishStore, R2EnvDefaults};
use super::seed::{AgentHomeSeeder, WorkspaceSeeder};
use crate::Result;
use crate::demo::run::DemoOptions;
use crate::demo::run::batch::DemoSessionConnector;
use crate::demo::run::publish::{DemoCdnManifest, R2Credentials};
use crate::demo::run::quality::RawSegment;
use crate::demo::run::session::DemoSession;
use crate::demo::run::spec::{
    CatalogSettingsRon, DemoSpec, ManifestSummary, ScenarioCatalog, ValidatedCatalog,
};
use crate::demo::run::stage::{DemoEnvMap, LayoutBuilder, ResolvedDemoPath};
use crate::demo::run::stale::{StaleAuditReport, StaleAuditor, WatchedFilesHasher};
use crate::demo::run::steps::DemoRecorder;
use crate::demo::run::sync::RecordedDemo;
use crate::demo::run::telemetry::{DemoTelemetry, ProcessSample, StepLatency};
use crate::platform::demo::{AppStopped, DisplayUnlocked, MatchingPids, SampledProcesses};

pub(crate) struct DemoRunner<'a> {
    pub(crate) root: &'a Path,
    pub(crate) options: &'a DemoOptions,
    pub(crate) env_config: &'a DemoEnvConfig,
}

impl TryFrom<(&Path, &Path)> for ScenarioCatalog {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((spec, demos_ron): (&Path, &Path)) -> Result<Self> {
        let raw = String::try_from(BoundedRegular(spec.as_ref(), 4 * 1024 * 1024))
            .map_err(|error| format!("Failed to read {}: {error}", spec.display()))?;
        let catalog: Self = raw
            .parse()
            .map_err(|error| format!("Failed to parse {}: {error}", spec.display()))?;
        let manifest = if demos_ron.is_file() {
            ManifestSummary::from(
                String::try_from(BoundedRegular(demos_ron.as_ref(), 4 * 1024 * 1024))?.as_str(),
            )
        } else {
            ManifestSummary::default()
        };
        ValidatedCatalog::try_from((&catalog, &manifest))?;
        Ok(catalog)
    }
}

impl TryFrom<DemoRunner<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        DemoRunner {
            root,
            options,
            env_config,
        }: DemoRunner<'_>,
    ) -> Result<Self> {
        let spec_path = PathBuf::from(ResolvedDemoPath(root, &options.spec));
        let demos_ron_path = PathBuf::from(ResolvedDemoPath(root, &options.demos_ron));
        let catalog = ScenarioCatalog::try_from((spec_path.as_path(), demos_ron_path.as_path()))?;
        println!(
            "Validated {} demos & {} screenshots from {}.",
            catalog.demos.len(),
            catalog.screenshots.len(),
            spec_path.display()
        );
        if options.check_stale {
            return StaleCheckReport::try_from((root, &catalog, options, env_config)).map(|_| ());
        }
        if options.verify_cdn {
            return DemoCdnManifest::try_from(demos_ron_path.as_path()).map(|_| ());
        }
        if options.publish_manifest.is_none() && options.sync_manifest.is_none() {
            return Ok(());
        }
        let groups = WatchGroups::from(&catalog).0;
        let mut hashes = BTreeMap::try_from(WatchHasher {
            root,
            groups: &groups,
        })?;
        let ui_hash = hashes.remove("").unwrap_or_default();
        let fps = BTreeMap::from(StaleAuditor(&catalog, &ui_hash, &hashes));
        if let Some(manifest_path) = options.publish_manifest.as_deref() {
            let resolved = PathBuf::from(ResolvedDemoPath(root, manifest_path));
            let defaults = R2EnvDefaults {
                bucket: &catalog.defaults.r2_bucket,
                media_base_url: &catalog.defaults.media_base_url,
            };
            let creds = R2Credentials::try_from((&defaults, env_config))?;
            return Self::try_from(PublishStore {
                demos_ron_path: &demos_ron_path,
                manifest_path: &resolved,
                creds: &creds,
                fingerprints: &fps,
            });
        }
        if let Some(manifest_path) = options.sync_manifest.as_deref() {
            let resolved = PathBuf::from(ResolvedDemoPath(root, manifest_path));
            let mut entries: Vec<RecordedDemo> =
                String::try_from(BoundedRegular(resolved.as_ref(), 4 * 1024 * 1024))
                    .map_err(FileCodecError::Io)
                    .and_then(|text| {
                        let raw: &str = &text;
                        ({ serde_json::from_str(raw) }).map_err(FileCodecError::Decode)
                    })?;
            for entry in &mut entries {
                if entry.ui_fingerprint.is_none() {
                    entry.ui_fingerprint = fps.get(&entry.slug).cloned();
                }
            }
            Self::try_from(DemosRonSync {
                path: &demos_ron_path,
                manifest: &entries,
            })?;
            println!(
                "Synced {} entries into {}",
                entries.len(),
                demos_ron_path.display()
            );
        }
        Ok(())
    }
}

struct WatchGroups<'a>(Vec<(&'a str, &'a [String])>);

impl<'a> From<&'a ScenarioCatalog> for WatchGroups<'a> {
    fn from(catalog: &'a ScenarioCatalog) -> Self {
        let mut groups: Vec<(&'a str, &'a [String])> =
            vec![("", catalog.defaults.watch_paths.as_slice())];
        for demo in &catalog.demos {
            if !demo.watch_paths.is_empty() {
                groups.push((demo.slug.as_str(), demo.watch_paths.as_slice()));
            }
        }
        Self(groups)
    }
}

pub(super) struct WatchHasher<'a> {
    pub(super) root: &'a Path,
    pub(super) groups: &'a [(&'a str, &'a [String])],
}

struct StaleCheckReport(());

impl TryFrom<(&Path, &ScenarioCatalog, &DemoOptions, &DemoEnvConfig)> for StaleCheckReport {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, catalog, options, env_config): (
            &Path,
            &ScenarioCatalog,
            &DemoOptions,
            &DemoEnvConfig,
        ),
    ) -> Result<Self> {
        let demos_ron_path = PathBuf::from(ResolvedDemoPath(root, &options.demos_ron));
        let manifest = if demos_ron_path.is_file() {
            ManifestSummary::from(
                String::try_from(BoundedRegular(demos_ron_path.as_ref(), 4 * 1024 * 1024))?
                    .as_str(),
            )
        } else {
            ManifestSummary::default()
        };
        let groups = WatchGroups::from(catalog).0;
        let mut hashes = BTreeMap::try_from(WatchHasher {
            root,
            groups: &groups,
        })?;
        let ui_hash = hashes.remove("").unwrap_or_default();
        let report = StaleAuditReport::from((StaleAuditor(catalog, &ui_hash, &hashes), &manifest));
        println!(
            "Demo freshness (ui_hash={}): {} fresh, {} stale.",
            report.current_ui_hash,
            report.fresh.len(),
            report.stale.len()
        );
        for item in &report.stale {
            println!(
                "  [stale] {} (recorded={}, current={})",
                item.slug,
                item.recorded_fingerprint.as_deref().unwrap_or("none"),
                item.current_fingerprint
            );
        }
        if let Some(summary_path) = env_config.github_step_summary.as_deref()
            && let Ok(mut f) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(summary_path)
        {
            let _ = f.write_all(report.to_string().as_bytes());
        }
        if !report.stale.is_empty() && !options.warn_only {
            return Err(format!(
                "{} demo(s) are stale after UI/scenario changes: {}. Run `vmux dx demo --only-stale` on macOS.",
                report.stale.len(),
                Vec::<String>::from(&report).join(", ")
            )
            .into());
        }
        Ok(Self(()))
    }
}

impl TryFrom<WatchHasher<'_>> for BTreeMap<String, String> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(WatchHasher { root, groups }: WatchHasher<'_>) -> Result<Self> {
        let mut file_cache = BTreeMap::<PathBuf, (String, Vec<u8>)>::new();
        let mut out = Self::new();
        for &(key, watch_paths) in groups {
            let mut stack = Vec::<PathBuf>::new();
            for raw in watch_paths {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    stack.push(root.join(trimmed));
                }
            }
            let mut files = Vec::<PathBuf>::new();
            while let Some(target) = stack.pop() {
                if target.is_file() {
                    files.push(target);
                } else if target.is_dir() {
                    for entry in fs::read_dir(&target)? {
                        stack.push(entry?.path());
                    }
                }
            }
            files.sort();
            files.dedup();
            let mut entries = Vec::with_capacity(files.len());
            for path in files {
                let entry = match file_cache.get(&path) {
                    Some(entry) => entry.clone(),
                    None => {
                        let rel = path
                            .strip_prefix(root)
                            .unwrap_or(&path)
                            .to_string_lossy()
                            .replace('\\', "/");
                        let bytes =
                            Vec::<u8>::try_from(BoundedRegular(path.as_ref(), 8 * 1024 * 1024))?;
                        file_cache.insert(path.clone(), (rel.clone(), bytes.clone()));
                        (rel, bytes)
                    }
                };
                entries.push(entry);
            }
            out.insert(key.to_owned(), String::from(WatchedFilesHasher(&entries)));
        }
        Ok(out)
    }
}

pub(super) struct ConfigSeeder<'a> {
    pub(super) data_dir: &'a Path,
    pub(super) catalog: &'a ScenarioCatalog,
    pub(super) demo: Option<&'a DemoSpec>,
    pub(super) env_config: &'a DemoEnvConfig,
}

impl TryFrom<ConfigSeeder<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        ConfigSeeder {
            data_dir,
            catalog,
            demo,
            env_config,
        }: ConfigSeeder<'_>,
    ) -> Result<Self> {
        let cfg_dir = data_dir.join("test/config");
        let nu_dir = data_dir.join(format!(
            "test/profiles/{}/home/Library/Application Support/nushell",
            catalog.defaults.profile
        ));
        let knowledge_dir = cfg_dir.join("knowledge");
        for dir in [&cfg_dir, &nu_dir, &knowledge_dir] {
            fs::create_dir_all(dir)?;
        }
        let engine = demo.and_then(|item| item.search_engine.as_deref());
        let settings = CatalogSettingsRon::from((catalog, engine)).0;
        for (path, bytes) in [
            (cfg_dir.join("settings.ron"), settings.as_bytes()),
            (
                nu_dir.join("config.nu"),
                b"$env.config.show_banner = false\n".as_slice(),
            ),
            (
                nu_dir.join("env.nu"),
                b"$env.PROMPT_COMMAND = {|| \"$ \" }\n$env.PROMPT_COMMAND_RIGHT = {|| \"\" }\n"
                    .as_slice(),
            ),
            (
                knowledge_dir.join("AGENTS.md"),
                b"Respond concisely in clear English.\n".as_slice(),
            ),
        ] {
            AtomicPublication::from((path.as_ref(), bytes.as_ref(), 0o644)).result?;
        }
        if let Some(home_dir) = env_config.home_dir.clone() {
            let src_agents = home_dir.join("Library/Application Support/Vmux/agents");
            let dst_agents = data_dir.join("test/agents");
            if src_agents.is_dir() && !dst_agents.exists() {
                let _ = Command::new("cp")
                    .args(["-c", "-R"])
                    .arg(&src_agents)
                    .arg(&dst_agents)
                    .status();
            }
            Self::try_from(&AgentHomeSeeder {
                home_dir,
                agent_home: data_dir.join("demo-agent-home"),
            })?;
        }
        if let Some(note) = demo.and_then(|item| item.seed_note.as_ref()) {
            let kdir = knowledge_dir.join("projects");
            fs::create_dir_all(&kdir)?;
            AtomicPublication::from((
                (kdir.join(&note.filename)).as_ref(),
                note.content.as_bytes(),
                0o644,
            ))
            .result?;
        }
        Ok(())
    }
}

pub(super) struct RawDemoCapture<'a> {
    pub(super) demo_app: &'a Path,
    pub(super) root: &'a Path,
    pub(super) wallpaper: &'a Path,
    pub(super) raw_dir: &'a Path,
    pub(super) demo: &'a DemoSpec,
    pub(super) catalog: &'a ScenarioCatalog,
    pub(super) env_config: &'a DemoEnvConfig,
}

impl TryFrom<RawDemoCapture<'_>> for EncodeJob {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(capture: RawDemoCapture<'_>) -> Result<Self> {
        let _ = DisplayUnlocked::try_from(())?;
        let demo = capture.demo;
        let catalog = capture.catalog;
        let env_config = capture.env_config;
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-run-{}", demo.slug));
        let _ = fs::remove_dir_all(&data_dir);
        fs::create_dir_all(&data_dir)?;
        <()>::try_from(ConfigSeeder {
            data_dir: &data_dir,
            catalog,
            demo: Some(demo),
            env_config,
        })?;
        let mut env_map = BTreeMap::from(DemoEnvMap(
            &data_dir,
            &catalog.defaults.profile,
            capture.wallpaper,
            env_config,
        ));
        let cli_bin = capture
            .demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let raw_mp4 = capture.raw_dir.join(format!("{}.mp4", demo.slug));
        let _ = fs::remove_file(&raw_mp4);
        let step_result = LiveDemoOutcome::try_from((&capture, &mut env_map));
        if demo.boot_vm {
            let _ = Command::new(&cli_bin)
                .args(["container", "stop"])
                .envs(&env_map)
                .status();
        }
        let _ = fs::remove_dir_all(&data_dir);

        let LiveDemoOutcome((marks, segments, latencies), samples, leaked_pids) = step_result?;
        let telemetry = DemoTelemetry::try_from((
            samples.as_slice(),
            latencies,
            leaked_pids,
            catalog.defaults.resource_budget.as_ref(),
            demo.resource_budget.as_ref(),
            demo.slug.as_str(),
        ))?;
        let agent_label = demo.agent.as_deref().and_then(|id| {
            catalog
                .agents
                .iter()
                .find(|a| a.id == id)
                .map(|a| a.label.clone())
        });
        Ok(Self {
            slug: demo.slug.clone(),
            raw_mp4,
            marks,
            segments,
            target_duration_sec: catalog.defaults.target_duration_sec,
            max_width: catalog.defaults.max_width,
            agent_id: demo.agent.clone(),
            agent_label,
            telemetry: Some(telemetry),
        })
    }
}

struct LiveDemoOutcome(
    (Vec<f64>, Vec<RawSegment>, Vec<StepLatency>),
    Vec<ProcessSample>,
    Vec<u32>,
);

impl TryFrom<(&RawDemoCapture<'_>, &mut BTreeMap<String, String>)> for LiveDemoOutcome {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (cfg, env_map): (&RawDemoCapture<'_>, &mut BTreeMap<String, String>),
    ) -> Result<Self> {
        let demo = cfg.demo;
        let catalog = cfg.catalog;
        let env_config = cfg.env_config;
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-run-{}", demo.slug));
        let macos_dir = cfg.demo_app.join("Contents/MacOS");
        let cli_bin = macos_dir.join(&catalog.defaults.cli_binary);
        let app_bin = macos_dir.join(&catalog.defaults.desktop_binary);
        let docker_sock = if demo.boot_vm {
            let sock = IsolatedVmBoot::try_from((
                cli_bin.as_path(),
                data_dir.as_path(),
                cfg.root,
                &*env_map,
                env_config.home_dir.as_deref(),
            ))?
            .0
            .display()
            .to_string();
            env_map.insert("DOCKER_HOST".into(), format!("unix://{sock}"));
            sock
        } else {
            String::new()
        };
        let workspace_dir = data_dir.join("projects").join(
            if matches!(demo.slug.as_str(), "framework" | "extend-vmux") {
                "counter-app"
            } else {
                "pulse-api"
            },
        );
        fs::create_dir_all(&workspace_dir)?;
        if demo.seed_git_repo {
            <()>::try_from(WorkspaceSeeder::GitWorkspace(&workspace_dir))?;
        }
        let builder = LayoutBuilder {
            repo: cfg.root,
            workspace: workspace_dir,
            docker_sock: &docker_sock,
        };
        let app_cwd = demo.seed_git_repo.then_some(builder.workspace.as_path());
        let app = Child::try_from(ProcessControl {
            app_bin: &app_bin,
            env_map,
            cwd: app_cwd,
        })?;
        let app_pid = app.id();
        let mut samples: Vec<ProcessSample> = Vec::new();
        let outcome = DemoSession::try_from(DemoSessionConnector {
            catalog,
            cli_bin: &cli_bin,
            env_map,
            max_attempts: 96,
        })
        .and_then(|mut session| {
            let mut sampler = |phase| {
                samples.extend(
                    SampledProcesses::from((
                        app_pid,
                        cfg.demo_app,
                        data_dir.as_path(),
                        catalog.defaults.desktop_binary.as_str(),
                        phase,
                    ))
                    .0,
                );
            };
            <(Vec<f64>, Vec<RawSegment>, Vec<StepLatency>)>::try_from(DemoRecorder {
                session: &mut session,
                builder: &builder,
                internal_scheme: &catalog.defaults.internal_scheme,
                demo,
                raw_dir: cfg.raw_dir,
                sampler: &mut sampler,
            })
        });
        let _ = AppStopped::from((app, cfg.demo_app, data_dir.as_path()));
        thread::sleep(Duration::from_millis(200));
        let leaked_pids = MatchingPids::from((cfg.demo_app, data_dir.as_path())).0;
        Ok(Self(outcome?, samples, leaked_pids))
    }
}
