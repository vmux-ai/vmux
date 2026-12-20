use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use vmux_job::Job;
use vmux_job::blocking::Lane;

use crate::demo::DemoOptions;
use crate::demo::spec::{DemoSpec, ScenarioCatalog, ScreenshotSpec};
use crate::demo::stage::DemoPaths;
use crate::demo::stale::{DemoScenarioHash, StaleAuditor};
use crate::demo::sync::{ManifestSummary, RecordedDemo};

use super::media::MediaStore;
use super::runner::DemoRunner;
use super::screenshots::ScreenshotRunner;

#[derive(Clone, Debug)]
pub(crate) struct DemoUtilityJob {
    pub root: PathBuf,
    pub options: DemoOptions,
}

impl Job for DemoUtilityJob {
    type Output = std::result::Result<(), String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        DemoRunner::execute_utility(&self.root, &self.options).map_err(|e| e.to_string())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DemoLoadedCatalog {
    pub catalog: ScenarioCatalog,
    pub out_dir: PathBuf,
    pub wallpaper: PathBuf,
    pub stale_slugs: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct DemoLoadJob {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub out_dir: PathBuf,
    pub wallpaper: Option<PathBuf>,
}

impl Job for DemoLoadJob {
    type Output = std::result::Result<DemoLoadedCatalog, String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let paths = DemoPaths(&self.root);
        let spec_path = paths.resolve(&self.spec);
        let demos_ron_path = paths.resolve(&self.demos_ron);
        let catalog = DemoRunner::load_and_validate(&spec_path, &demos_ron_path)
            .map_err(|e| e.to_string())?;
        println!(
            "Validated {} demos & {} screenshots from {}.",
            catalog.demos.len(),
            catalog.screenshots.len(),
            spec_path.display()
        );
        let out_dir = paths.resolve(&self.out_dir);
        fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
        let explicit_wallpaper = self.wallpaper.as_deref().map(|path| {
            if path == std::path::Path::new("os") {
                path.to_path_buf()
            } else {
                paths.resolve(path)
            }
        });
        let default_wallpaper = catalog
            .defaults
            .wallpaper
            .as_deref()
            .map(|path| paths.resolve(std::path::Path::new(path)));
        let wallpaper = MediaStore::resolve_demo_wallpaper(
            explicit_wallpaper.as_deref(),
            default_wallpaper.as_deref(),
            &out_dir,
        )
        .map_err(|e| e.to_string())?;
        let manifest = if demos_ron_path.is_file() {
            ManifestSummary::parse_ron(
                &vmux_path::BoundedFile::read_regular_to_string(&demos_ron_path, 4 * 1024 * 1024)
                    .map_err(|e| e.to_string())?,
            )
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
        let mut hashes =
            DemoRunner::hash_watch_groups(&self.root, &groups).map_err(|e| e.to_string())?;
        let ui_hash = hashes.remove("").unwrap_or_default();
        let stale_slugs = StaleAuditor(&catalog)
            .audit(&ui_hash, &hashes, &manifest)
            .stale_slugs();
        Ok(DemoLoadedCatalog {
            catalog,
            out_dir,
            wallpaper,
            stale_slugs,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DemoCaptureShotJob {
    pub batch_id: String,
    pub shots: Vec<ScreenshotSpec>,
    pub catalog: ScenarioCatalog,
    pub root: PathBuf,
    pub wallpaper: PathBuf,
    pub app_bundle: Option<PathBuf>,
    pub web_dist: Option<PathBuf>,
}

impl Job for DemoCaptureShotJob {
    type Output = std::result::Result<String, String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let demo_app = PathBuf::from(format!(
            "/tmp/Vmux (demo-batch-{}-{}).app",
            self.batch_id,
            std::process::id()
        ));
        DemoRunner::stage_app_bundle(
            &self.root,
            self.app_bundle.as_deref(),
            self.web_dist.as_deref(),
            &demo_app,
        )
        .map_err(|e| e.to_string())?;
        let result = ScreenshotRunner::capture_batch(
            &self.batch_id,
            &self.shots,
            &self.catalog,
            &demo_app,
            &self.root,
            &self.wallpaper,
        )
        .map_err(|e| e.to_string());
        let _ = fs::remove_dir_all(&demo_app);
        result.map(|()| self.batch_id)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DemoRecordVideoJob {
    pub demo: DemoSpec,
    pub catalog: ScenarioCatalog,
    pub root: PathBuf,
    pub wallpaper: PathBuf,
    pub out_dir: PathBuf,
    pub app_bundle: Option<PathBuf>,
    pub web_dist: Option<PathBuf>,
}

impl Job for DemoRecordVideoJob {
    type Output = std::result::Result<RecordedDemo, String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let raw_dir = self.out_dir.join("raw");
        fs::create_dir_all(&raw_dir).map_err(|e| e.to_string())?;
        let demo_app = PathBuf::from(format!(
            "/tmp/Vmux (demo-vid-{}-{}).app",
            self.demo.slug,
            std::process::id()
        ));
        DemoRunner::stage_app_bundle(
            &self.root,
            self.app_bundle.as_deref(),
            self.web_dist.as_deref(),
            &demo_app,
        )
        .map_err(|e| e.to_string())?;
        let result = (|| -> crate::Result<RecordedDemo> {
            println!(
                "=== Recording {} (agent={}) ===",
                self.demo.slug,
                self.demo.agent.as_deref().unwrap_or("none")
            );
            let job = DemoRunner::capture_raw_demo(
                &self.demo,
                &self.catalog,
                &demo_app,
                &self.root,
                &self.wallpaper,
                &raw_dir,
            )?;
            let mut meta = MediaStore::encode_and_audit(&job, &self.out_dir)?;
            let mut groups: Vec<(&str, &[String])> =
                vec![("", self.catalog.defaults.watch_paths.as_slice())];
            if !self.demo.watch_paths.is_empty() {
                groups.push((self.demo.slug.as_str(), self.demo.watch_paths.as_slice()));
            }
            let hashes = DemoRunner::hash_watch_groups(&self.root, &groups)?;
            let ui_hash = hashes.get("").map(String::as_str).unwrap_or_default();
            let demo_ui_hash = hashes.get(&self.demo.slug).map(String::as_str);
            meta.ui_fingerprint = Some(DemoScenarioHash(&self.demo).compute(ui_hash, demo_ui_hash));
            println!(
                "  -> {} ({:.1}s, fp={}, audit={})",
                meta.r2_key,
                meta.duration_sec,
                meta.ui_fingerprint.as_deref().unwrap_or("-"),
                meta.audit_path
            );
            Ok(meta)
        })()
        .map_err(|e| e.to_string());
        let _ = fs::remove_dir_all(&demo_app);
        result
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DemoFinalizeManifestJob {
    pub out_dir: PathBuf,
    pub recorded: Vec<RecordedDemo>,
}

impl Job for DemoFinalizeManifestJob {
    type Output = std::result::Result<(), String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let manifest_path = self.out_dir.join("manifest.json");
        let mut merged: BTreeMap<String, RecordedDemo> = BTreeMap::new();
        if manifest_path.is_file()
            && let Ok(text) =
                vmux_path::BoundedFile::read_regular_to_string(&manifest_path, 4 * 1024 * 1024)
            && let Ok(items) = serde_json::from_str::<Vec<RecordedDemo>>(&text)
        {
            for item in items {
                merged.insert(item.slug.clone(), item);
            }
        }
        for item in self.recorded {
            merged.insert(item.slug.clone(), item);
        }
        let list: Vec<&RecordedDemo> = merged.values().collect();
        let json = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
        vmux_path::AtomicFile::write_with_mode(&manifest_path, json.as_bytes(), 0o644)
            .map_err(|e| e.to_string())?;
        for item in &list {
            if let Some(telemetry) = &item.telemetry {
                println!("{}", telemetry.summary_line(&item.slug));
            }
        }
        println!(
            "Done. Inspect every audit_*.png contact sheet before publishing! Manifest: {}",
            manifest_path.display()
        );
        Ok(())
    }
}
