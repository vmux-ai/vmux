use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use self::mcp::DemoMcp;
use self::media::{EncodeJob, MediaDriver};
use self::process::ProcessDriver;
use crate::Result;
use crate::demo::DemoOptions;
use crate::demo::spec::{DemoSpec, ManifestSummary, ScenarioCatalog, ScreenshotSpec};
use crate::demo::stage::{DemoPaths, LayoutBuilder};
use crate::demo::sync::RecordedDemo;
use crate::repository::Checkout;

mod mcp;
mod media;
mod process;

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

        let demo_app = PathBuf::from("/tmp/Vmux (demo-rec).app");
        Self::stage_app_bundle(
            root,
            options.app_bundle.as_deref(),
            options.web_dist.as_deref(),
            &demo_app,
        )?;

        let selected: BTreeSet<&str> = options.only.iter().map(String::as_str).collect();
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
            Self::record_demos(
                &demos,
                &catalog,
                &demo_app,
                root,
                &wallpaper,
                &out_dir,
                options.jobs.max(1),
            )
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
        fs::write(cfg_dir.join("settings.ron"), catalog.settings_ron())?;
        if let Some(note) = demo.and_then(|item| item.seed_note.as_ref()) {
            let kdir = cfg_dir.join("knowledge/projects");
            fs::create_dir_all(&kdir)?;
            fs::write(kdir.join(&note.filename), &note.content)?;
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
            let mut mcp = DemoMcp::connect(&cli_bin, &catalog.defaults.profile, &env_map)?;
            if mcp.wait_settled(24.0).is_none() {
                return Err("desktop never settled for screenshots".into());
            }
            for shot in shots {
                println!("=== Capturing screenshot {} ({}) ===", shot.slug, shot.url);
                if shot.url.starts_with(&catalog.defaults.internal_scheme) {
                    mcp.open_internal_url(&shot.url, &shot.kind)?;
                } else {
                    let _ = mcp.call("browser_navigate", json!({ "url": shot.url }))?;
                }
                let _ = mcp.wait_settled(14.0);
                let wait_sec = if shot.wait_sec > 0.0 {
                    shot.wait_sec
                } else {
                    2.5
                };
                thread::sleep(Duration::from_secs_f64(wait_sec));
                let bytes = mcp.screenshot_bytes()?;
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
        jobs: usize,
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

        let (vm_demos, parallel_demos): (Vec<DemoSpec>, Vec<DemoSpec>) = demos
            .iter()
            .map(|demo| (*demo).clone())
            .partition(|demo| demo.boot_vm);

        let mut encode_handles = Vec::new();
        for demo in &vm_demos {
            println!(
                "=== Recording {} (agent={}) ===",
                demo.slug,
                demo.agent.as_deref().unwrap_or("none")
            );
            let job = Self::capture_raw_demo(demo, catalog, base_app, root, wallpaper, &raw_dir)?;
            let out_clone = out_dir.to_path_buf();
            encode_handles.push(thread::spawn(move || {
                MediaDriver::encode_and_audit(&job, &out_clone)
            }));
        }

        if !parallel_demos.is_empty() {
            for job in Self::run_parallel_workers(
                parallel_demos,
                catalog,
                base_app,
                root,
                wallpaper,
                &raw_dir,
                jobs.max(1),
            )? {
                let out_clone = out_dir.to_path_buf();
                encode_handles.push(thread::spawn(move || {
                    MediaDriver::encode_and_audit(&job, &out_clone)
                }));
            }
        }

        for handle in encode_handles {
            let meta = handle
                .join()
                .map_err(|_| "background ffmpeg encode thread panicked")??;
            println!(
                "  -> {} ({:.1}s, audit={})",
                meta.r2_key, meta.duration_sec, meta.audit_path
            );
            existing.insert(meta.slug.clone(), meta);
        }
        let list: Vec<&RecordedDemo> = existing.values().collect();
        fs::write(&manifest_path, serde_json::to_string_pretty(&list)?)?;
        println!(
            "Done. Inspect every audit_*.png contact sheet before publishing! Manifest: {}",
            manifest_path.display()
        );
        Ok(())
    }

    fn run_parallel_workers(
        parallel_demos: Vec<DemoSpec>,
        catalog: &ScenarioCatalog,
        base_app: &Path,
        root: &Path,
        wallpaper: &Path,
        raw_dir: &Path,
        workers: usize,
    ) -> Result<Vec<EncodeJob>> {
        let queue = Arc::new(Mutex::new(parallel_demos.into_iter()));
        let results = Arc::new(Mutex::new(Vec::<Result<EncodeJob>>::new()));
        thread::scope(|scope| {
            for worker_id in 0..workers {
                let queue = Arc::clone(&queue);
                let results = Arc::clone(&results);
                scope.spawn(move || {
                    let worker_app =
                        PathBuf::from(format!("/tmp/Vmux (demo-rec-w{worker_id}).app"));
                    let _ = fs::remove_dir_all(&worker_app);
                    let copied = Command::new("cp")
                        .args(["-c", "-R"])
                        .arg(base_app)
                        .arg(&worker_app)
                        .status()
                        .is_ok_and(|s| s.success());
                    let app_path = if copied { &worker_app } else { base_app };
                    while let Some(demo) = queue.lock().ok().and_then(|mut q| q.next()) {
                        println!(
                            "=== Recording {} (worker={}, agent={}) ===",
                            demo.slug,
                            worker_id,
                            demo.agent.as_deref().unwrap_or("none")
                        );
                        let res = Self::capture_raw_demo(
                            &demo, catalog, app_path, root, wallpaper, raw_dir,
                        );
                        if let Ok(mut guard) = results.lock() {
                            guard.push(res);
                        }
                    }
                    if copied {
                        let _ = fs::remove_dir_all(&worker_app);
                    }
                });
            }
        });
        let captured = results
            .lock()
            .map_err(|_| "worker results lock poisoned")?
            .drain(..)
            .collect::<Vec<_>>();
        captured.into_iter().collect()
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
        let env_map = DemoPaths(&data_dir).build_env(&catalog.defaults.profile, wallpaper);
        let cli_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.cli_binary);
        let app_bin = demo_app
            .join("Contents/MacOS")
            .join(&catalog.defaults.desktop_binary);

        let docker_sock = if demo.boot_vm {
            ProcessDriver::boot_isolated_vm(&cli_bin, &data_dir, root, &env_map)?
                .display()
                .to_string()
        } else {
            String::new()
        };

        let app = ProcessDriver::spawn_app(&app_bin, &env_map)?;
        thread::sleep(Duration::from_secs(5));
        let raw_mp4 = raw_dir.join(format!("{}.mp4", demo.slug));
        let _ = fs::remove_file(&raw_mp4);

        let builder = LayoutBuilder {
            repo: root,
            docker_sock: &docker_sock,
        };
        let step_result = (|| -> Result<Vec<f64>> {
            let mut mcp = DemoMcp::connect(&cli_bin, &catalog.defaults.profile, &env_map)?;
            if mcp.wait_settled(24.0).is_none() {
                return Err(format!("[{}] desktop never became ready", demo.slug).into());
            }
            let _ = mcp.call(
                "bookmark_add",
                json!({ "url": "https://github.com/vmux-ai/vmux", "title": "vmux-ai/vmux" }),
            );
            let _ = mcp.call(
                "bookmark_add",
                json!({ "url": "https://www.apple.com/macbook-pro/", "title": "MacBook Pro" }),
            );
            let _ = mcp.call(
                "bookmark_pin",
                json!({ "url": "https://github.com/vmux-ai/vmux", "title": "GitHub" }),
            );
            thread::sleep(Duration::from_secs(1));
            let (rerr, rtxt) = mcp.call("record_start", json!({ "max_secs": 120 }))?;
            if rerr {
                return Err(format!("[{}] record_start failed: {rtxt}", demo.slug).into());
            }
            let t0 = Instant::now();
            let mut marks = vec![0.0];
            thread::sleep(Duration::from_secs(1));

            for step in &demo.steps {
                if step.mark {
                    marks.push(t0.elapsed().as_secs_f64().max(0.1));
                }
                mcp.execute_step(demo, step, &builder, &catalog.defaults.internal_scheme)?;
            }

            thread::sleep(Duration::from_millis(1500));
            let (serr, stxt) = mcp.call(
                "record_stop",
                json!({ "dir": raw_dir.display().to_string(), "name": demo.slug }),
            )?;
            if serr {
                return Err(format!("[{}] record_stop failed: {stxt}", demo.slug).into());
            }
            thread::sleep(Duration::from_millis(500));
            Ok(marks)
        })();

        ProcessDriver::stop_app(app, demo_app, &data_dir);
        if demo.boot_vm {
            let _ = Command::new(&cli_bin)
                .args(["container", "stop"])
                .envs(&env_map)
                .status();
        }
        let _ = fs::remove_dir_all(&data_dir);

        let marks = step_result?;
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
            target_duration_sec: catalog.defaults.target_duration_sec,
            max_width: catalog.defaults.max_width,
            agent_id: demo.agent.clone(),
            agent_label,
        })
    }
}
