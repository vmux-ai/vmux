use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

pub(crate) use self::jobs::{
    DemoCaptureShotJob, DemoFinalizeManifestJob, DemoLoadJob, DemoRecordVideoJob,
};
use self::media::{EncodeJob, MediaDriver};
use self::process::ProcessDriver;
use self::publish::PublishDriver;
use self::seed::SeedDriver;
use crate::Result;
use crate::demo::DemoOptions;
use crate::demo::batch::DemoSessionConnector;
use crate::demo::quality::RawSegment;
use crate::demo::spec::{DemoSpec, ManifestSummary, ScenarioCatalog};
use crate::demo::stage::{DemoAgentConfig, DemoPaths, LayoutBuilder};
use crate::demo::stale::{StaleAuditor, WatchedFilesHasher};
use crate::demo::steps::DemoRecorder;
use crate::demo::sync::RecordedDemo;
use crate::demo::telemetry::{ProcessSample, ResourceBudget, StepLatency};
use crate::repository::Checkout;

mod jobs;
pub(crate) mod mcp;
mod media;
pub(crate) mod process;
mod publish;
mod screenshots;
mod seed;

pub(crate) struct DemoDriver;

impl DemoDriver {
    pub(crate) fn execute_utility(checkout: &Checkout, options: &DemoOptions) -> Result<()> {
        let root = &checkout.root;
        let paths = DemoPaths(root);
        let spec_path = paths.resolve(&options.spec);
        let demos_ron_path = paths.resolve(&options.demos_ron);
        let catalog = Self::load_and_validate(&spec_path, &demos_ron_path)?;
        println!(
            "Validated {} demos & {} screenshots from {}.",
            catalog.demos.len(),
            catalog.screenshots.len(),
            spec_path.display()
        );
        if options.check_stale {
            return Self::run_stale_check(root, &catalog, &demos_ron_path, options.warn_only);
        }
        if let Some(manifest_path) = options.publish_manifest.as_deref() {
            let resolved = paths.resolve(manifest_path);
            let creds = PublishDriver::credentials_from_env(
                &catalog.defaults.r2_bucket,
                &catalog.defaults.media_base_url,
            )?;
            let mut groups: Vec<(&str, &[String])> =
                vec![("", catalog.defaults.watch_paths.as_slice())];
            for demo in &catalog.demos {
                if !demo.watch_paths.is_empty() {
                    groups.push((demo.slug.as_str(), demo.watch_paths.as_slice()));
                }
            }
            let mut hashes = Self::hash_watch_groups(root, &groups)?;
            let ui_hash = hashes.remove("").unwrap_or_default();
            let fps = StaleAuditor(&catalog).fingerprints(&ui_hash, &hashes);
            return PublishDriver::publish_manifest(&resolved, &demos_ron_path, &creds, &fps);
        }
        if options.verify_cdn {
            return PublishDriver::verify_cdn(&demos_ron_path);
        }
        if let Some(manifest_path) = options.sync_manifest.as_deref() {
            let resolved = paths.resolve(manifest_path);
            let raw = fs::read_to_string(&resolved)?;
            let mut entries: Vec<RecordedDemo> = serde_json::from_str(&raw)?;
            let mut groups: Vec<(&str, &[String])> =
                vec![("", catalog.defaults.watch_paths.as_slice())];
            for demo in &catalog.demos {
                if !demo.watch_paths.is_empty() {
                    groups.push((demo.slug.as_str(), demo.watch_paths.as_slice()));
                }
            }
            let mut hashes = Self::hash_watch_groups(root, &groups)?;
            let ui_hash = hashes.remove("").unwrap_or_default();
            let fps = StaleAuditor(&catalog).fingerprints(&ui_hash, &hashes);
            for entry in &mut entries {
                if entry.ui_fingerprint.is_none() {
                    entry.ui_fingerprint = fps.get(&entry.slug).cloned();
                }
            }
            MediaDriver::sync_demos_ron(&demos_ron_path, &entries)?;
            println!(
                "Synced {} entries into {}",
                entries.len(),
                demos_ron_path.display()
            );
        }
        Ok(())
    }

    fn run_stale_check(
        root: &Path,
        catalog: &ScenarioCatalog,
        demos_ron_path: &Path,
        warn_only: bool,
    ) -> Result<()> {
        let manifest = if demos_ron_path.is_file() {
            ManifestSummary::parse_ron(&vmux_path::BoundedFile::read_regular_to_string(
                demos_ron_path,
                4 * 1024 * 1024,
            )?)
        } else {
            ManifestSummary::default()
        };
        let mut groups: Vec<(&str, &[String])> =
            vec![("", catalog.defaults.watch_paths.as_slice())];
        for demo in &catalog.demos {
            if !demo.watch_paths.is_empty() {
                groups.push((demo.slug.as_str(), demo.watch_paths.as_slice()));
            }
        }
        let mut hashes = Self::hash_watch_groups(root, &groups)?;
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
        if let Ok(summary_path) = std::env::var("GITHUB_STEP_SUMMARY")
            && !summary_path.trim().is_empty()
            && let Ok(mut f) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&summary_path)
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
        root: &Path,
        groups: &[(&str, &[String])],
    ) -> Result<BTreeMap<String, String>> {
        let mut file_cache = BTreeMap::<PathBuf, (String, Vec<u8>)>::new();
        let mut out = BTreeMap::new();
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
                if !file_cache.contains_key(&path) {
                    let rel = path
                        .strip_prefix(root)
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

    pub(super) fn load_and_validate(
        spec_path: &Path,
        demos_ron_path: &Path,
    ) -> Result<ScenarioCatalog> {
        let raw = fs::read_to_string(spec_path)
            .map_err(|error| format!("Failed to read {}: {error}", spec_path.display()))?;
        let catalog: ScenarioCatalog = ron::from_str(&raw)
            .map_err(|error| format!("Failed to parse {}: {error}", spec_path.display()))?;
        let manifest = if demos_ron_path.is_file() {
            ManifestSummary::parse_ron(&vmux_path::BoundedFile::read_regular_to_string(
                demos_ron_path,
                4 * 1024 * 1024,
            )?)
        } else {
            ManifestSummary::default()
        };
        catalog.validate(&manifest)?;
        Ok(catalog)
    }

    pub(super) fn stage_app_bundle(
        root: &Path,
        app_bundle: Option<&Path>,
        web_dist: Option<&Path>,
        demo_app: &Path,
    ) -> Result<()> {
        let paths = DemoPaths(root);
        let src_app = app_bundle
            .map(|path| paths.resolve(path))
            .unwrap_or_else(|| root.join("target/debug/Vmux Dev.app"));
        let dist_dir = web_dist
            .map(|path| paths.resolve(path))
            .unwrap_or_else(|| root.join("crates/sdk/vmux_ui/dist"));
        let index_css = dist_dir.join("assets/index.css");
        let css_text = fs::read_to_string(&index_css).map_err(|error| {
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

    pub(super) fn seed_config(
        data_dir: &Path,
        catalog: &ScenarioCatalog,
        demo: Option<&DemoSpec>,
    ) -> Result<()> {
        let cfg_dir = data_dir.join("test/config");
        fs::create_dir_all(&cfg_dir)?;
        let engine = demo.and_then(|item| item.search_engine.as_deref());
        fs::write(cfg_dir.join("settings.ron"), catalog.settings_ron(engine))?;
        let nu_dir = data_dir
            .join("test/profiles")
            .join(&catalog.defaults.profile)
            .join("home/Library/Application Support/nushell");
        fs::create_dir_all(&nu_dir)?;
        fs::write(
            nu_dir.join("config.nu"),
            "$env.config.show_banner = false\n",
        )?;
        fs::write(
            nu_dir.join("env.nu"),
            "$env.PROMPT_COMMAND = {|| \"$ \" }\n$env.PROMPT_COMMAND_RIGHT = {|| \"\" }\n",
        )?;
        if let Some(home) = std::env::var_os("HOME") {
            let home_dir = PathBuf::from(home);
            let src_agents = home_dir.join("Library/Application Support/Vmux/agents");
            let dst_agents = data_dir.join("test/agents");
            if src_agents.is_dir() && !dst_agents.exists() {
                let _ = Command::new("cp")
                    .args(["-c", "-R"])
                    .arg(&src_agents)
                    .arg(&dst_agents)
                    .status();
            }
            Self::seed_demo_agent_home(&home_dir, &data_dir.join("demo-agent-home"))?;
        }
        let knowledge_dir = cfg_dir.join("knowledge");
        fs::create_dir_all(&knowledge_dir)?;
        fs::write(
            knowledge_dir.join("AGENTS.md"),
            "Respond concisely in clear English.\n",
        )?;
        if let Some(note) = demo.and_then(|item| item.seed_note.as_ref()) {
            let kdir = knowledge_dir.join("projects");
            fs::create_dir_all(&kdir)?;
            fs::write(kdir.join(&note.filename), &note.content)?;
        }
        Ok(())
    }

    fn seed_demo_agent_home(home_dir: &Path, agent_home: &Path) -> Result<()> {
        let claude_dst = agent_home.join(".claude");
        let codex_dst = agent_home.join(".codex");
        let vibe_dst = agent_home.join(".vibe");
        fs::create_dir_all(&claude_dst)?;
        fs::create_dir_all(&codex_dst)?;
        fs::create_dir_all(&vibe_dst)?;
        let english_rules = "Respond concisely in clear English.\n";
        let _ = fs::write(claude_dst.join("CLAUDE.md"), english_rules);
        let _ = fs::write(codex_dst.join("AGENTS.md"), english_rules);
        let _ = fs::write(vibe_dst.join("AGENTS.md"), english_rules);
        let claude_creds = home_dir.join(".claude/.credentials.json");
        if claude_creds.is_file() {
            let _ = fs::copy(&claude_creds, claude_dst.join(".credentials.json"));
        }
        let claude_settings = home_dir.join(".claude/settings.json");
        if let Ok(raw) = fs::read_to_string(&claude_settings)
            && let Some(cleaned) = DemoAgentConfig(&raw).clean_claude_settings()
        {
            let _ = fs::write(claude_dst.join("settings.json"), cleaned);
        }
        let codex_auth = home_dir.join(".codex/auth.json");
        if codex_auth.is_file() {
            let _ = fs::copy(&codex_auth, codex_dst.join("auth.json"));
        }
        let codex_cfg = home_dir.join(".codex/config.toml");
        if let Ok(raw) = fs::read_to_string(&codex_cfg) {
            let _ = fs::write(
                codex_dst.join("config.toml"),
                DemoAgentConfig(&raw).prepare_codex_config(),
            );
        }
        let vibe_env = home_dir.join(".vibe/.env");
        if vibe_env.is_file() {
            let _ = fs::copy(&vibe_env, vibe_dst.join(".env"));
        }
        let vibe_cfg = home_dir.join(".vibe/config.toml");
        if let Ok(raw) = fs::read_to_string(&vibe_cfg) {
            fs::write(
                vibe_dst.join("config.toml"),
                DemoAgentConfig(&raw).prepare_vibe_config(),
            )?;
        }
        Ok(())
    }

    pub(super) fn capture_raw_demo(
        demo: &DemoSpec,
        catalog: &ScenarioCatalog,
        demo_app: &Path,
        root: &Path,
        wallpaper: &Path,
        raw_dir: &Path,
    ) -> Result<EncodeJob> {
        ProcessDriver::ensure_display_unlocked()?;
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-run-{}", demo.slug));
        let _ = fs::remove_dir_all(&data_dir);
        fs::create_dir_all(&data_dir)?;
        Self::seed_config(&data_dir, catalog, Some(demo))?;
        let mut env_map = DemoPaths(&data_dir).build_env(&catalog.defaults.profile, wallpaper);
        let macos_dir = demo_app.join("Contents/MacOS");
        let (cli_bin, app_bin) = (
            macos_dir.join(&catalog.defaults.cli_binary),
            macos_dir.join(&catalog.defaults.desktop_binary),
        );

        let raw_mp4 = raw_dir.join(format!("{}.mp4", demo.slug));
        let step_result = (|| -> Result<_> {
            let docker_sock = if demo.boot_vm {
                let sock = ProcessDriver::boot_isolated_vm(&cli_bin, &data_dir, root, &env_map)?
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
                SeedDriver::seed_git_workspace(&workspace_dir)?;
            }
            let builder = LayoutBuilder {
                repo: root,
                workspace: workspace_dir,
                docker_sock: &docker_sock,
            };
            let app_cwd = demo.seed_git_repo.then_some(builder.workspace.as_path());
            Self::run_live_app(
                demo, catalog, demo_app, &data_dir, &cli_bin, &app_bin, &env_map, app_cwd,
                &raw_mp4, raw_dir, &builder,
            )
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

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn run_live_app(
        demo: &DemoSpec,
        catalog: &ScenarioCatalog,
        demo_app: &Path,
        data_dir: &Path,
        cli_bin: &Path,
        app_bin: &Path,
        env_map: &BTreeMap<String, String>,
        app_cwd: Option<&Path>,
        raw_mp4: &Path,
        raw_dir: &Path,
        builder: &LayoutBuilder<'_>,
    ) -> Result<(
        Vec<f64>,
        Vec<RawSegment>,
        Vec<StepLatency>,
        Vec<ProcessSample>,
        Vec<u32>,
    )> {
        let app = ProcessDriver::spawn_app_in(app_bin, env_map, app_cwd)?;
        let app_pid = app.id();
        let _ = fs::remove_file(raw_mp4);
        let mut samples: Vec<ProcessSample> = Vec::new();
        let outcome = DemoSessionConnector(catalog)
            .connect_until_ready(cli_bin, env_map, 96)
            .and_then(|mut session| {
                let mut sampler = |phase| {
                    if let Some(sample) = ProcessDriver::sample_processes(
                        app_pid,
                        demo_app,
                        data_dir,
                        &catalog.defaults.desktop_binary,
                        phase,
                    ) {
                        samples.push(sample);
                    }
                };
                DemoRecorder {
                    session: &mut session,
                    builder,
                    internal_scheme: &catalog.defaults.internal_scheme,
                }
                .record(demo, raw_dir, &mut sampler)
            });
        ProcessDriver::stop_app(app, demo_app, data_dir);
        thread::sleep(Duration::from_millis(200));
        let leaked_pids = ProcessDriver::matching_pids(demo_app, data_dir);
        outcome
            .map(|(marks, segments, latencies)| (marks, segments, latencies, samples, leaked_pids))
    }
}
