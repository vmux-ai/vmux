use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use super::media::{EncodeJob, MediaStore};
use super::process::{IsolatedVmBoot, ProcessControl};
use super::publish::{DemoEnvConfig, PublishStore, R2EnvDefaults};
use super::seed::{AgentHomeSeeder, WorkspaceSeeder};
use crate::Result;
use crate::demo::run::DemoOptions;
use crate::demo::run::batch::DemoSessionConnector;
use crate::demo::run::quality::RawSegment;
use crate::demo::run::spec::{DemoSpec, ManifestSummary, ScenarioCatalog};
use crate::demo::run::stage::{DemoPaths, LayoutBuilder};
use crate::demo::run::stale::{StaleAuditor, WatchedFilesHasher};
use crate::demo::run::steps::DemoRecorder;
use crate::demo::run::sync::RecordedDemo;
use crate::demo::run::telemetry::{ProcessSample, ResourceBudget, StepLatency};

pub(crate) struct DemoRunner(pub(crate) PathBuf);

impl DemoRunner {
    pub(crate) fn execute_utility(
        &self,
        options: &DemoOptions,
        env_config: &DemoEnvConfig,
    ) -> Result<()> {
        let paths = DemoPaths(&self.0);
        let spec_path = paths.resolve(&options.spec);
        let demos_ron_path = paths.resolve(&options.demos_ron);
        let catalog = Self::load_and_validate(&spec_path, &demos_ron_path)?;
        println!(
            "Validated {} demos & {} screenshots from {}.",
            catalog.demos.len(),
            catalog.screenshots.len(),
            spec_path.display()
        );
        let hasher = WatchHasher(self.0.clone());
        if options.check_stale {
            return hasher.run_stale_check(
                &catalog,
                &demos_ron_path,
                options.warn_only,
                env_config,
            );
        }
        if let Some(manifest_path) = options.publish_manifest.as_deref() {
            let resolved = paths.resolve(manifest_path);
            let creds = R2EnvDefaults {
                bucket: &catalog.defaults.r2_bucket,
                media_base_url: &catalog.defaults.media_base_url,
            }
            .load_credentials(env_config)?;
            let groups = Self::watch_groups(&catalog);
            let mut hashes = hasher.hash_watch_groups(&groups)?;
            let ui_hash = hashes.remove("").unwrap_or_default();
            let fps = StaleAuditor(&catalog).fingerprints(&ui_hash, &hashes);
            return PublishStore::new(&demos_ron_path).publish_manifest(&resolved, &creds, &fps);
        }
        if options.verify_cdn {
            return PublishStore::new(&demos_ron_path).verify_cdn();
        }
        if let Some(manifest_path) = options.sync_manifest.as_deref() {
            let resolved = paths.resolve(manifest_path);
            let mut entries: Vec<RecordedDemo> =
                vmux_path::BoundedFile::read_decoded_str(&resolved, 4 * 1024 * 1024, |raw| {
                    serde_json::from_str(raw)
                })?;
            let groups = Self::watch_groups(&catalog);
            let mut hashes = hasher.hash_watch_groups(&groups)?;
            let ui_hash = hashes.remove("").unwrap_or_default();
            let fps = StaleAuditor(&catalog).fingerprints(&ui_hash, &hashes);
            for entry in &mut entries {
                if entry.ui_fingerprint.is_none() {
                    entry.ui_fingerprint = fps.get(&entry.slug).cloned();
                }
            }
            MediaStore::new(&demos_ron_path).sync_demos_ron(&entries)?;
            println!(
                "Synced {} entries into {}",
                entries.len(),
                demos_ron_path.display()
            );
        }
        Ok(())
    }

    pub(super) fn load_and_validate(spec: &Path, demos_ron: &Path) -> Result<ScenarioCatalog> {
        let raw = vmux_path::BoundedFile::read_regular_to_string(spec, 4 * 1024 * 1024)
            .map_err(|error| format!("Failed to read {}: {error}", spec.display()))?;
        let catalog: ScenarioCatalog = raw
            .parse()
            .map_err(|error| format!("Failed to parse {}: {error}", spec.display()))?;
        let manifest = if demos_ron.is_file() {
            let text = vmux_path::BoundedFile::read_regular_to_string(demos_ron, 4 * 1024 * 1024)?;
            ManifestSummary::parse_ron(&text)
        } else {
            ManifestSummary::default()
        };
        catalog.validate(&manifest)?;
        Ok(catalog)
    }

    fn watch_groups(catalog: &ScenarioCatalog) -> Vec<(&str, &[String])> {
        let mut groups: Vec<(&str, &[String])> =
            vec![("", catalog.defaults.watch_paths.as_slice())];
        for demo in &catalog.demos {
            if !demo.watch_paths.is_empty() {
                groups.push((demo.slug.as_str(), demo.watch_paths.as_slice()));
            }
        }
        groups
    }
}

pub(super) struct WatchHasher(pub(super) PathBuf);

impl WatchHasher {
    fn run_stale_check(
        &self,
        catalog: &ScenarioCatalog,
        demos_ron_path: &Path,
        warn_only: bool,
        env_config: &DemoEnvConfig,
    ) -> Result<()> {
        let manifest = if demos_ron_path.is_file() {
            ManifestSummary::parse_ron(&vmux_path::BoundedFile::read_regular_to_string(
                demos_ron_path,
                4 * 1024 * 1024,
            )?)
        } else {
            ManifestSummary::default()
        };
        let groups = DemoRunner::watch_groups(catalog);
        let mut hashes = self.hash_watch_groups(&groups)?;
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
        if !report.stale.is_empty() && !warn_only {
            return Err(format!(
                "{} demo(s) are stale after UI/scenario changes: {}. Run `vmux dx demo --only-stale` on macOS.",
                report.stale.len(),
                report.stale_slugs().join(", ")
            )
            .into());
        }
        Ok(())
    }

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
                if !file_cache.contains_key(&path) {
                    let rel = path
                        .strip_prefix(&self.0)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    let bytes = vmux_path::BoundedFile::read_regular(&path, 8 * 1024 * 1024)?;
                    file_cache.insert(path.clone(), (rel, bytes));
                }
                if let Some(entry) = file_cache.get(&path) {
                    entries.push(entry.clone());
                }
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
        let paths = DemoPaths(&self.0);
        let src_app = app_bundle
            .map(|path| paths.resolve(path))
            .unwrap_or_else(|| self.0.join("target/debug/Vmux Dev.app"));
        let dist_dir = web_dist
            .map(|path| paths.resolve(path))
            .unwrap_or_else(|| self.0.join("crates/sdk/vmux_ui/dist"));
        let index_css = dist_dir.join("assets/index.css");
        let css_text = vmux_path::BoundedFile::read_regular_to_string(&index_css, 8 * 1024 * 1024)
            .map_err(|error| {
                format!(
                    "missing compiled web bundle {}: {error}",
                    index_css.display()
                )
            })?;
        if css_text.len() <= 100_000 || !css_text.contains("vmux-side-sheet-left") {
            return Err("index.css failed bundle integrity assertion".into());
        }
        let _ = fs::remove_dir_all(demo_app);
        let copy_app = Command::new("cp")
            .args(["-c", "-R"])
            .arg(&src_app)
            .arg(demo_app)
            .status()?;
        if !copy_app.success() {
            return Err(format!("failed to clone {}", src_app.display()).into());
        }
        let shared = demo_app.join("Contents/Resources/webview-apps/_shared");
        fs::create_dir_all(&shared)?;
        let copy_web = Command::new("cp")
            .arg("-R")
            .arg(format!("{}/.", dist_dir.display()))
            .arg(&shared)
            .status()?;
        if !copy_web.success() {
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
        fs::create_dir_all(&cfg_dir)?;
        let engine = demo.and_then(|item| item.search_engine.as_deref());
        vmux_path::AtomicFile::write_with_mode(
            cfg_dir.join("settings.ron"),
            catalog.settings_ron(engine).as_bytes(),
            0o644,
        )?;
        let nu_dir = self
            .0
            .join("test/profiles")
            .join(&catalog.defaults.profile)
            .join("home/Library/Application Support/nushell");
        fs::create_dir_all(&nu_dir)?;
        vmux_path::AtomicFile::write_with_mode(
            nu_dir.join("config.nu"),
            b"$env.config.show_banner = false\n",
            0o644,
        )?;
        vmux_path::AtomicFile::write_with_mode(
            nu_dir.join("env.nu"),
            b"$env.PROMPT_COMMAND = {|| \"$ \" }\n$env.PROMPT_COMMAND_RIGHT = {|| \"\" }\n",
            0o644,
        )?;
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
        let knowledge_dir = cfg_dir.join("knowledge");
        fs::create_dir_all(&knowledge_dir)?;
        vmux_path::AtomicFile::write_with_mode(
            knowledge_dir.join("AGENTS.md"),
            b"Respond concisely in clear English.\n",
            0o644,
        )?;
        if let Some(note) = demo.and_then(|item| item.seed_note.as_ref()) {
            let kdir = knowledge_dir.join("projects");
            fs::create_dir_all(&kdir)?;
            vmux_path::AtomicFile::write_with_mode(
                kdir.join(&note.filename),
                note.content.as_bytes(),
                0o644,
            )?;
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
        let mut env_map =
            DemoPaths(&data_dir).build_env(&catalog.defaults.profile, &self.wallpaper, env_config);
        let macos_dir = self.demo_app.join("Contents/MacOS");
        let (cli_bin, app_bin) = (
            macos_dir.join(&catalog.defaults.cli_binary),
            macos_dir.join(&catalog.defaults.desktop_binary),
        );

        let raw_mp4 = self.raw_dir.join(format!("{}.mp4", demo.slug));
        let step_result = (|| -> Result<_> {
            let docker_sock = if demo.boot_vm {
                let sock = IsolatedVmBoot {
                    cli_bin: cli_bin.clone(),
                    data_dir: data_dir.clone(),
                    repo_root: self.root.clone(),
                }
                .boot(&env_map, env_config.home_dir.as_deref())?
                .display()
                .to_string();
                env_map.insert("DOCKER_HOST".into(), format!("unix://{sock}"));
                sock
            } else {
                String::new()
            };
            let project_name = if matches!(demo.slug.as_str(), "framework" | "extend-vmux") {
                "counter-app"
            } else {
                "pulse-api"
            };
            let workspace_dir = data_dir.join("projects").join(project_name);
            fs::create_dir_all(&workspace_dir)?;
            if demo.seed_git_repo {
                WorkspaceSeeder(workspace_dir.clone()).seed_git_workspace()?;
            }
            let builder = LayoutBuilder {
                repo: &self.root,
                workspace: workspace_dir,
                docker_sock: &docker_sock,
            };
            let app_cwd = demo.seed_git_repo.then_some(builder.workspace.as_path());
            LiveDemoApp {
                demo_app: self.demo_app.clone(),
                data_dir: data_dir.clone(),
                cli_bin: cli_bin.clone(),
                app_bin,
                raw_mp4: raw_mp4.clone(),
                raw_dir: self.raw_dir.clone(),
            }
            .run(demo, catalog, &env_map, app_cwd, &builder)
        })();
        if demo.boot_vm {
            let _ = Command::new(&cli_bin)
                .args(["container", "stop"])
                .envs(&env_map)
                .status();
        }
        let _ = fs::remove_dir_all(&data_dir);

        let (marks, segments, latencies, samples, leaked_pids) = step_result?;
        let telemetry = ResourceBudget::finalize_demo(
            &samples,
            latencies,
            leaked_pids,
            catalog.defaults.resource_budget.as_ref(),
            demo.resource_budget.as_ref(),
            &demo.slug,
        )?;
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

struct LiveDemoApp {
    demo_app: PathBuf,
    data_dir: PathBuf,
    cli_bin: PathBuf,
    app_bin: PathBuf,
    raw_mp4: PathBuf,
    raw_dir: PathBuf,
}

impl LiveDemoApp {
    fn run(
        &self,
        demo: &DemoSpec,
        catalog: &ScenarioCatalog,
        env_map: &BTreeMap<String, String>,
        app_cwd: Option<&Path>,
        builder: &LayoutBuilder<'_>,
    ) -> Result<(
        Vec<f64>,
        Vec<RawSegment>,
        Vec<StepLatency>,
        Vec<ProcessSample>,
        Vec<u32>,
    )> {
        let control = ProcessControl::new(&self.demo_app, &self.data_dir);
        let app = ProcessControl::spawn_app_in(&self.app_bin, env_map, app_cwd)?;
        let app_pid = app.id();
        let _ = fs::remove_file(&self.raw_mp4);
        let mut samples: Vec<ProcessSample> = Vec::new();
        let outcome = DemoSessionConnector {
            catalog,
            cli_bin: &self.cli_bin,
            env_map,
        }
        .connect_until_ready(96)
        .and_then(|mut session| {
            let mut sampler = |phase| {
                if let Some(sample) =
                    control.sample_processes(app_pid, &catalog.defaults.desktop_binary, phase)
                {
                    samples.push(sample);
                }
            };
            DemoRecorder {
                session: &mut session,
                builder,
                internal_scheme: &catalog.defaults.internal_scheme,
            }
            .record(demo, &self.raw_dir, &mut sampler)
        });
        control.stop_app(app);
        thread::sleep(Duration::from_millis(200));
        let leaked_pids = control.matching_pids();
        outcome
            .map(|(marks, segments, latencies)| (marks, segments, latencies, samples, leaked_pids))
    }
}
