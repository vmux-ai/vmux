use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use vmux_path::{AtomicFile, BoundedFile};

use super::media::{DemosRonSync, EncodeJob};
use super::process::{IsolatedVmBoot, ProcessControl};
use super::publish::{DemoEnvConfig, PublishStore, R2EnvDefaults};
use super::seed::{AgentHomeSeeder, WorkspaceSeeder};
use crate::Result;
use crate::demo::run::DemoOptions;
use crate::demo::run::batch::DemoSessionConnector;
use crate::demo::run::quality::RawSegment;
use crate::demo::run::session::DemoSession;
use crate::demo::run::spec::{
    CatalogSettingsRon, DemoSpec, ManifestSummary, ScenarioCatalog, ValidatedCatalog,
};
use crate::demo::run::stage::{DemoEnvMap, LayoutBuilder, ResolvedDemoPath};
use crate::demo::run::stale::{StaleAuditor, WatchedFilesHasher};
use crate::demo::run::steps::DemoRecorder;
use crate::demo::run::sync::RecordedDemo;
use crate::demo::run::telemetry::{DemoTelemetry, ProcessSample, StepLatency};
use crate::platform::demo::{MatchingPids, SampledProcesses};

pub(crate) struct DemoRunner(pub(crate) PathBuf);

impl DemoRunner {
    pub(crate) fn execute_utility(
        &self,
        options: &DemoOptions,
        env_config: &DemoEnvConfig,
    ) -> Result<()> {
        let spec_path = PathBuf::from(ResolvedDemoPath(&self.0, &options.spec));
        let demos_ron_path = PathBuf::from(ResolvedDemoPath(&self.0, &options.demos_ron));
        let catalog = Self::load_and_validate(&spec_path, &demos_ron_path)?;
        println!(
            "Validated {} demos & {} screenshots from {}.",
            catalog.demos.len(),
            catalog.screenshots.len(),
            spec_path.display()
        );
        let hasher = WatchHasher(self.0.clone());
        if options.check_stale {
            return StaleCheckReport::try_from((&hasher, &catalog, options, env_config))
                .map(|_| ());
        }
        if options.verify_cdn {
            return PublishStore::new(&demos_ron_path).verify_cdn();
        }
        if options.publish_manifest.is_none() && options.sync_manifest.is_none() {
            return Ok(());
        }
        let groups = WatchGroups::from(&catalog).0;
        let mut hashes = hasher.hash_watch_groups(&groups)?;
        let ui_hash = hashes.remove("").unwrap_or_default();
        let fps = StaleAuditor(&catalog).fingerprints(&ui_hash, &hashes);
        if let Some(manifest_path) = options.publish_manifest.as_deref() {
            let resolved = PathBuf::from(ResolvedDemoPath(&self.0, manifest_path));
            let creds = R2EnvDefaults {
                bucket: &catalog.defaults.r2_bucket,
                media_base_url: &catalog.defaults.media_base_url,
            }
            .load_credentials(env_config)?;
            return PublishStore::new(&demos_ron_path).publish_manifest(&resolved, &creds, &fps);
        }
        if let Some(manifest_path) = options.sync_manifest.as_deref() {
            let resolved = PathBuf::from(ResolvedDemoPath(&self.0, manifest_path));
            let mut entries: Vec<RecordedDemo> =
                BoundedFile::read_decoded_str(&resolved, 4 * 1024 * 1024, |raw| {
                    serde_json::from_str(raw)
                })?;
            for entry in &mut entries {
                if entry.ui_fingerprint.is_none() {
                    entry.ui_fingerprint = fps.get(&entry.slug).cloned();
                }
            }
            <()>::try_from(DemosRonSync {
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

    pub(super) fn load_and_validate(spec: &Path, demos_ron: &Path) -> Result<ScenarioCatalog> {
        let raw = BoundedFile::read_regular_to_string(spec, 4 * 1024 * 1024)
            .map_err(|error| format!("Failed to read {}: {error}", spec.display()))?;
        let catalog: ScenarioCatalog = raw
            .parse()
            .map_err(|error| format!("Failed to parse {}: {error}", spec.display()))?;
        let manifest = if demos_ron.is_file() {
            ManifestSummary::parse_ron(&BoundedFile::read_regular_to_string(
                demos_ron,
                4 * 1024 * 1024,
            )?)
        } else {
            ManifestSummary::default()
        };
        ValidatedCatalog::try_from((&catalog, &manifest))?;
        Ok(catalog)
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

pub(super) struct WatchHasher(pub(super) PathBuf);

struct StaleCheckReport(());

impl TryFrom<(&WatchHasher, &ScenarioCatalog, &DemoOptions, &DemoEnvConfig)> for StaleCheckReport {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (hasher, catalog, options, env_config): (
            &WatchHasher,
            &ScenarioCatalog,
            &DemoOptions,
            &DemoEnvConfig,
        ),
    ) -> Result<Self> {
        let demos_ron_path = PathBuf::from(ResolvedDemoPath(&hasher.0, &options.demos_ron));
        let manifest = if demos_ron_path.is_file() {
            ManifestSummary::parse_ron(&BoundedFile::read_regular_to_string(
                demos_ron_path,
                4 * 1024 * 1024,
            )?)
        } else {
            ManifestSummary::default()
        };
        let groups = WatchGroups::from(catalog).0;
        let mut hashes = hasher.hash_watch_groups(&groups)?;
        let ui_hash = hashes.remove("").unwrap_or_default();
        let report = StaleAuditor(catalog).audit(&ui_hash, &hashes, &manifest);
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
            let _ = f.write_all(report.format_markdown().as_bytes());
        }
        if !report.stale.is_empty() && !options.warn_only {
            return Err(format!(
                "{} demo(s) are stale after UI/scenario changes: {}. Run `vmux dx demo --only-stale` on macOS.",
                report.stale.len(),
                report.stale_slugs().join(", ")
            )
            .into());
        }
        Ok(Self(()))
    }
}

impl WatchHasher {
    pub(super) fn hash_watch_groups(
        &self,
        groups: &[(&str, &[String])],
    ) -> Result<BTreeMap<String, String>> {
        let mut file_cache = BTreeMap::<PathBuf, (String, Vec<u8>)>::new();
        let mut out = BTreeMap::new();
        for &(key, watch_paths) in groups {
            let mut stack = Vec::<PathBuf>::new();
            for raw in watch_paths {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    stack.push(self.0.join(trimmed));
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
                            .strip_prefix(&self.0)
                            .unwrap_or(&path)
                            .to_string_lossy()
                            .replace('\\', "/");
                        let bytes = BoundedFile::read_regular(&path, 8 * 1024 * 1024)?;
                        file_cache.insert(path.clone(), (rel.clone(), bytes.clone()));
                        (rel, bytes)
                    }
                };
                entries.push(entry);
            }
            out.insert(key.to_owned(), WatchedFilesHasher(&entries).compute());
        }
        Ok(out)
    }
}

pub(super) struct BundleStager(pub(super) PathBuf);

impl BundleStager {
    pub(super) fn stage_app_bundle(
        &self,
        app_bundle: Option<&Path>,
        web_dist: Option<&Path>,
        demo_app: &Path,
    ) -> Result<()> {
        let src_app = app_bundle
            .map(|path| PathBuf::from(ResolvedDemoPath(&self.0, path)))
            .unwrap_or_else(|| self.0.join("target/debug/Vmux Dev.app"));
        let dist_dir = web_dist
            .map(|path| PathBuf::from(ResolvedDemoPath(&self.0, path)))
            .unwrap_or_else(|| self.0.join("crates/sdk/vmux_ui/dist"));
        let index_css = dist_dir.join("assets/index.css");
        let css_text = BoundedFile::read_regular_to_string(&index_css, 8 * 1024 * 1024)
            .map_err(|e| format!("missing compiled web bundle {}: {e}", index_css.display()))?;
        if css_text.len() <= 100_000 || !css_text.contains("vmux-side-sheet-left") {
            return Err("index.css failed bundle integrity assertion".into());
        }
        let _ = fs::remove_dir_all(demo_app);
        let cloned = Command::new("cp")
            .args(["-c", "-R"])
            .args([&src_app, &demo_app.to_path_buf()])
            .status()?;
        if !cloned.success() {
            return Err(format!("failed to clone {}", src_app.display()).into());
        }
        let shared = demo_app.join("Contents/Resources/webview-apps/_shared");
        fs::create_dir_all(&shared)?;
        let synced = Command::new("cp")
            .args(["-R", &format!("{}/.", dist_dir.display())])
            .arg(&shared)
            .status()?;
        if !synced.success() {
            return Err("failed to sync webview dist bundle".into());
        }
        Ok(())
    }
}

pub(super) struct ConfigSeeder(pub(super) PathBuf);

impl ConfigSeeder {
    pub(super) fn seed(
        &self,
        catalog: &ScenarioCatalog,
        demo: Option<&DemoSpec>,
        env_config: &DemoEnvConfig,
    ) -> Result<()> {
        let cfg_dir = self.0.join("test/config");
        let nu_dir = self.0.join(format!(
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
            AtomicFile::write_with_mode(path, bytes, 0o644)?;
        }
        if let Some(home_dir) = env_config.home_dir.clone() {
            let src_agents = home_dir.join("Library/Application Support/Vmux/agents");
            let dst_agents = self.0.join("test/agents");
            if src_agents.is_dir() && !dst_agents.exists() {
                let _ = Command::new("cp")
                    .args(["-c", "-R"])
                    .arg(&src_agents)
                    .arg(&dst_agents)
                    .status();
            }
            AgentHomeSeeder {
                home_dir,
                agent_home: self.0.join("demo-agent-home"),
            }
            .seed()?;
        }
        if let Some(note) = demo.and_then(|item| item.seed_note.as_ref()) {
            let kdir = knowledge_dir.join("projects");
            fs::create_dir_all(&kdir)?;
            AtomicFile::write_with_mode(kdir.join(&note.filename), note.content.as_bytes(), 0o644)?;
        }
        Ok(())
    }
}

pub(super) struct RawDemoCapture {
    pub(super) demo_app: PathBuf,
    pub(super) root: PathBuf,
    pub(super) wallpaper: PathBuf,
    pub(super) raw_dir: PathBuf,
}

impl RawDemoCapture {
    pub(super) fn capture(
        &self,
        demo: &DemoSpec,
        catalog: &ScenarioCatalog,
        env_config: &DemoEnvConfig,
    ) -> Result<EncodeJob> {
        ProcessControl::ensure_display_unlocked()?;
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-run-{}", demo.slug));
        let _ = fs::remove_dir_all(&data_dir);
        fs::create_dir_all(&data_dir)?;
        ConfigSeeder(data_dir.clone()).seed(catalog, Some(demo), env_config)?;
        let mut env_map = BTreeMap::from(DemoEnvMap(
            &data_dir,
            &catalog.defaults.profile,
            &self.wallpaper,
            env_config,
        ));
        let cli_bin = self
            .demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let raw_mp4 = self.raw_dir.join(format!("{}.mp4", demo.slug));
        let _ = fs::remove_file(&raw_mp4);
        let step_result =
            LiveDemoOutcome::try_from((self, demo, catalog, &mut env_map, env_config));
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
        Ok(EncodeJob {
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

impl
    TryFrom<(
        &RawDemoCapture,
        &DemoSpec,
        &ScenarioCatalog,
        &mut BTreeMap<String, String>,
        &DemoEnvConfig,
    )> for LiveDemoOutcome
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (cfg, demo, catalog, env_map, env_config): (
            &RawDemoCapture,
            &DemoSpec,
            &ScenarioCatalog,
            &mut BTreeMap<String, String>,
            &DemoEnvConfig,
        ),
    ) -> Result<Self> {
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-run-{}", demo.slug));
        let macos_dir = cfg.demo_app.join("Contents/MacOS");
        let cli_bin = macos_dir.join(&catalog.defaults.cli_binary);
        let app_bin = macos_dir.join(&catalog.defaults.desktop_binary);
        let docker_sock = if demo.boot_vm {
            let sock = IsolatedVmBoot::try_from((
                cli_bin.as_path(),
                data_dir.as_path(),
                cfg.root.as_path(),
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
            WorkspaceSeeder(workspace_dir.clone()).seed_git_workspace()?;
        }
        let builder = LayoutBuilder {
            repo: &cfg.root,
            workspace: workspace_dir,
            docker_sock: &docker_sock,
        };
        let app_cwd = demo.seed_git_repo.then_some(builder.workspace.as_path());
        let control = ProcessControl::new(&cfg.demo_app, &data_dir);
        let app = ProcessControl::spawn_app_in(&app_bin, env_map, app_cwd)?;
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
                        cfg.demo_app.as_path(),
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
                raw_dir: &cfg.raw_dir,
                sampler: &mut sampler,
            })
        });
        control.stop_app(app);
        thread::sleep(Duration::from_millis(200));
        let leaked_pids = MatchingPids::from((cfg.demo_app.as_path(), data_dir.as_path())).0;
        Ok(Self(outcome?, samples, leaked_pids))
    }
}
