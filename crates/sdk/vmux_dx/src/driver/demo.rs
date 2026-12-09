use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use self::mcp::DemoMcp;
use self::media::{EncodeJob, MediaDriver};
use self::process::ProcessDriver;
use self::publish::PublishDriver;
use crate::Result;
use crate::demo::DemoOptions;
use crate::demo::session::{DemoPageActions, DemoSession, SinglePaneNav, SpaceRenamer};
use crate::demo::spec::{DemoSpec, ManifestSummary, ScenarioCatalog, ScreenshotSpec};
use crate::demo::stage::{DemoAgentConfig, DemoPaths, LayoutBuilder};
use crate::demo::steps::{DemoRecorder, ParallelBatch};
use crate::demo::sync::RecordedDemo;
use crate::repository::Checkout;

pub(crate) mod mcp;
mod media;
pub(crate) mod process;
mod publish;

pub(crate) struct DemoDriver;

impl DemoDriver {
    pub(crate) fn execute(checkout: &Checkout, options: &DemoOptions) -> Result<()> {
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

        if let Some(manifest_path) = options.publish_manifest.as_deref() {
            let resolved = paths.resolve(manifest_path);
            let creds = PublishDriver::credentials_from_env(
                &catalog.defaults.r2_bucket,
                &catalog.defaults.media_base_url,
            )?;
            return PublishDriver::publish_manifest(&resolved, &demos_ron_path, &creds);
        }
        if options.verify_cdn {
            return PublishDriver::verify_cdn(&demos_ron_path);
        }
        if let Some(manifest_path) = options.sync_manifest.as_deref() {
            let resolved = paths.resolve(manifest_path);
            let raw = fs::read_to_string(&resolved)?;
            let entries: Vec<RecordedDemo> = serde_json::from_str(&raw)?;
            MediaDriver::sync_demos_ron(&demos_ron_path, &entries)?;
            println!(
                "Synced {} entries into {}",
                entries.len(),
                demos_ron_path.display()
            );
            return Ok(());
        }
        if options.validate_only {
            return Ok(());
        }

        let out_dir = paths.resolve(&options.out_dir);
        fs::create_dir_all(&out_dir)?;
        let wallpaper = options
            .wallpaper
            .as_deref()
            .map(|path| paths.resolve(path))
            .unwrap_or_else(|| out_dir.join("frosted_wallpaper_light.png"));
        MediaDriver::ensure_frosted_wallpaper(&wallpaper)?;

        let selected: BTreeSet<&str> = options.only.iter().map(String::as_str).collect();
        if !options.screenshots && options.jobs > 1 {
            let slugs: Vec<String> = catalog
                .demos
                .iter()
                .filter(|d| {
                    !d.boot_vm && (selected.is_empty() || selected.contains(d.slug.as_str()))
                })
                .map(|d| d.slug.clone())
                .collect();
            let vm_slugs: Vec<String> = catalog
                .demos
                .iter()
                .filter(|d| {
                    d.boot_vm && (selected.is_empty() || selected.contains(d.slug.as_str()))
                })
                .map(|d| d.slug.clone())
                .collect();
            if slugs.len() > 1 {
                return ParallelBatch {
                    root,
                    options,
                    wallpaper: &wallpaper,
                    out_dir: &out_dir,
                }
                .run(&vm_slugs, &slugs);
            }
        }

        let demo_app = PathBuf::from(format!("/tmp/Vmux (demo-rec-{}).app", std::process::id()));
        Self::stage_app_bundle(
            root,
            options.app_bundle.as_deref(),
            options.web_dist.as_deref(),
            &demo_app,
        )?;
        let result = if options.screenshots {
            let shots: Vec<&ScreenshotSpec> = catalog
                .screenshots
                .iter()
                .filter(|shot| selected.is_empty() || selected.contains(shot.slug.as_str()))
                .collect();
            Self::capture_screenshots(&shots, &catalog, &demo_app, root, &wallpaper)
        } else {
            let demos: Vec<&DemoSpec> = catalog
                .demos
                .iter()
                .filter(|demo| selected.is_empty() || selected.contains(demo.slug.as_str()))
                .collect();
            Self::record_demos(&demos, &catalog, &demo_app, root, &wallpaper, &out_dir)
        };
        let _ = fs::remove_dir_all(&demo_app);
        result
    }

    fn load_and_validate(spec_path: &Path, demos_ron_path: &Path) -> Result<ScenarioCatalog> {
        let raw = fs::read_to_string(spec_path)
            .map_err(|error| format!("Failed to read {}: {error}", spec_path.display()))?;
        let catalog: ScenarioCatalog = ron::from_str(&raw)
            .map_err(|error| format!("Failed to parse {}: {error}", spec_path.display()))?;
        let manifest = if demos_ron_path.is_file() {
            ManifestSummary::parse_ron(&fs::read_to_string(demos_ron_path)?)
        } else {
            ManifestSummary::default()
        };
        catalog.validate(&manifest)?;
        Ok(catalog)
    }

    fn stage_app_bundle(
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

    fn seed_config(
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

    fn capture_screenshots(
        shots: &[&ScreenshotSpec],
        catalog: &ScenarioCatalog,
        demo_app: &Path,
        root: &Path,
        wallpaper: &Path,
    ) -> Result<()> {
        let data_dir = PathBuf::from("/tmp/vmux-demo-screenshots");
        let _ = fs::remove_dir_all(&data_dir);
        fs::create_dir_all(&data_dir)?;
        Self::seed_config(&data_dir, catalog, None)?;
        let env_map = DemoPaths(&data_dir).build_env(&catalog.defaults.profile, wallpaper);
        let cli_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let app_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.desktop_binary);
        let app = ProcessDriver::spawn_app(&app_bin, &env_map)?;
        thread::sleep(Duration::from_secs(5));
        let paths = DemoPaths(root);
        let outcome = (|| -> Result<()> {
            let mut session = DemoSession::new(DemoMcp::connect(
                &cli_bin,
                &catalog.defaults.profile,
                &env_map,
            )?);
            if session.wait_settled(24.0).is_none() {
                return Err("desktop never settled for screenshots".into());
            }
            for shot in shots {
                SpaceRenamer(&mut session).rename_active(shot.space_name.as_deref());
                let url = shot.url.replace("{repo}", &root.display().to_string());
                println!("=== Capturing screenshot {} ({}) ===", shot.slug, url);
                SinglePaneNav(&mut session).open_only(&url)?;
                let _ = session.wait_settled(14.0);
                let wait_sec = if shot.wait_sec > 0.0 {
                    shot.wait_sec
                } else {
                    2.5
                };
                thread::sleep(Duration::from_secs_f64(wait_sec));
                DemoPageActions {
                    session: &mut session,
                }
                .wait_pane_painted((0.22, 0.14, 0.98, 0.94), 10.0)?;
                let bytes = DemoPageActions {
                    session: &mut session,
                }
                .screenshot_bytes()?;
                let out_path = paths.resolve(Path::new(&shot.output));
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&out_path, &bytes)?;
                println!("  -> {} ({} KB)", out_path.display(), bytes.len() / 1024);
            }
            Ok(())
        })();
        ProcessDriver::stop_app(app, demo_app, &data_dir);
        let _ = fs::remove_dir_all(&data_dir);
        outcome
    }

    fn record_demos(
        demos: &[&DemoSpec],
        catalog: &ScenarioCatalog,
        base_app: &Path,
        root: &Path,
        wallpaper: &Path,
        out_dir: &Path,
    ) -> Result<()> {
        let raw_dir = out_dir.join("raw");
        fs::create_dir_all(&raw_dir)?;
        let manifest_path = out_dir.join("manifest.json");
        let mut existing: BTreeMap<String, RecordedDemo> = BTreeMap::new();
        if manifest_path.is_file()
            && let Ok(text) = fs::read_to_string(&manifest_path)
            && let Ok(items) = serde_json::from_str::<Vec<RecordedDemo>>(&text)
        {
            for item in items {
                existing.insert(item.slug.clone(), item);
            }
        }
        for demo in demos {
            println!(
                "=== Recording {} (agent={}) ===",
                demo.slug,
                demo.agent.as_deref().unwrap_or("none")
            );
            let job = Self::capture_raw_demo(demo, catalog, base_app, root, wallpaper, &raw_dir)?;
            let meta = MediaDriver::encode_and_audit(&job, out_dir)?;
            println!(
                "  -> {} ({:.1}s, audit={})",
                meta.r2_key, meta.duration_sec, meta.audit_path
            );
            existing.insert(meta.slug.clone(), meta);
            let list: Vec<&RecordedDemo> = existing.values().collect();
            fs::write(&manifest_path, serde_json::to_string_pretty(&list)?)?;
        }
        println!(
            "Done. Inspect every audit_*.png contact sheet before publishing! Manifest: {}",
            manifest_path.display()
        );
        Ok(())
    }

    fn capture_raw_demo(
        demo: &DemoSpec,
        catalog: &ScenarioCatalog,
        demo_app: &Path,
        root: &Path,
        wallpaper: &Path,
        raw_dir: &Path,
    ) -> Result<EncodeJob> {
        let data_dir = PathBuf::from(format!("/tmp/vmux-demo-run-{}", demo.slug));
        let _ = fs::remove_dir_all(&data_dir);
        fs::create_dir_all(&data_dir)?;
        Self::seed_config(&data_dir, catalog, Some(demo))?;
        let mut env_map = DemoPaths(&data_dir).build_env(&catalog.defaults.profile, wallpaper);
        let cli_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let app_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.desktop_binary);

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
            let app = ProcessDriver::spawn_app(&app_bin, &env_map)?;
            thread::sleep(Duration::from_secs(5));
            let _ = fs::remove_file(&raw_mp4);

            let workspace_dir = data_dir.join("workspace");
            fs::create_dir_all(&workspace_dir)?;
            let builder = LayoutBuilder {
                repo: root,
                workspace: workspace_dir,
                docker_sock: &docker_sock,
            };
            let outcome =
                DemoMcp::connect(&cli_bin, &catalog.defaults.profile, &env_map).and_then(|wire| {
                    let mut session = DemoSession::new(wire);
                    DemoRecorder {
                        session: &mut session,
                        builder: &builder,
                        internal_scheme: &catalog.defaults.internal_scheme,
                    }
                    .record(demo, raw_dir)
                });
            ProcessDriver::stop_app(app, demo_app, &data_dir);
            outcome
        })();
        if demo.boot_vm {
            let _ = Command::new(&cli_bin)
                .args(["container", "stop"])
                .envs(&env_map)
                .status();
        }
        let _ = fs::remove_dir_all(&data_dir);

        let (marks, segments) = step_result?;
        let agent_label = demo.agent.as_deref().and_then(|id| {
            catalog
                .agents
                .iter()
                .find(|agent| agent.id == id)
                .map(|agent| agent.label.clone())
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
        })
    }
}
