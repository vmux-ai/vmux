use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_path::{AtomicFile, BoundedFile};

use super::spec::ScenarioCatalog;
use super::sync::RecordedDemo;

pub const REVIEW_PACK_FILE_NAME: &str = "review-pack.json";

const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

const CRITIC_RUBRIC: &[&str] = &[
    "1. Authentic User Flow (real step order and realistic Space/Tab/Stack granularity)",
    "2. Literal Feature Proof (muted first-time visitor test; zero idle panes)",
    "3. Framing & Hygiene (1568:964 +/-2%, unclipped chrome, zero /tmp or personal leaks)",
    "4. Cross-Client 1:1 Parity (Desktop <-> TUI/CLI shared Space & workflow where applicable)",
    "5. Product UX Friction (surface real Vmux rough edges to file as VMX-* issues)",
];

pub struct DemoReviewPlugin;

impl Plugin for DemoReviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<DemoReviewCompleted>()
            .add_systems(Update, execute);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DemoReviewError {
    Io(PathBuf, String),
    ParseManifest(PathBuf, String),
    UnknownSlug(String),
    MissingMedia {
        slug: String,
        kind: &'static str,
        expected: PathBuf,
    },
    FfmpegFailed(String, usize, String),
}

impl fmt::Display for DemoReviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(p, d) => write!(f, "I/O error on {}: {d}", p.display()),
            Self::ParseManifest(p, d) => write!(f, "Failed to parse {}: {d}", p.display()),
            Self::UnknownSlug(s) => write!(f, "Unknown demo or screenshot slug `{s}`"),
            Self::MissingMedia {
                slug,
                kind,
                expected,
            } => write!(
                f,
                "Missing required {kind} for `{slug}` (expected at {})",
                expected.display()
            ),
            Self::FfmpegFailed(slug, ch, detail) => write!(
                f,
                "ffmpeg keyframe extraction failed for `{slug}` chapter {ch}: {detail}"
            ),
        }
    }
}

impl std::error::Error for DemoReviewError {}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoReviewRequest {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub media_dir: PathBuf,
    pub out_dir: PathBuf,
    pub slugs: Vec<String>,
    pub ffmpeg_bin: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChapterKeyframe {
    pub index: usize,
    pub start_sec: f64,
    pub title: String,
    pub detail: String,
    pub frame_path: Option<String>,
    pub extracted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub axis: String,
    pub criterion: String,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DemoReviewEntry {
    pub slug: String,
    pub title: String,
    pub lead: String,
    pub prompt: String,
    pub duration_sec: f64,
    pub video_path: Option<String>,
    pub poster_path: Option<String>,
    pub audit_sheet_path: Option<String>,
    pub keyframes: Vec<ChapterKeyframe>,
    pub user_impact_checklist: Vec<ChecklistItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenshotReviewEntry {
    pub slug: String,
    pub url: String,
    pub output_path: String,
    pub exists: bool,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DemoReviewPack {
    pub pack_path: String,
    pub out_dir: String,
    pub ffmpeg_available: bool,
    pub demos: Vec<DemoReviewEntry>,
    pub screenshots: Vec<ScreenshotReviewEntry>,
    pub critic_rubric: Vec<String>,
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct DemoReviewResult(pub std::result::Result<DemoReviewPack, DemoReviewError>);

#[derive(Message, Clone, Debug, PartialEq)]
pub struct DemoReviewCompleted {
    pub entity: Entity,
    pub result: std::result::Result<DemoReviewPack, DemoReviewError>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ReviewCatalogFile {
    hero: Option<ReviewDemoMeta>,
    use_cases: Vec<ReviewDemoMeta>,
    features: Vec<ReviewDemoMeta>,
    feature_demos: Vec<ReviewDemoMeta>,
    demos: Vec<ReviewDemoMeta>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct ReviewDemoMeta {
    slug: String,
    title: String,
    lead: String,
    prompt: String,
    video: String,
    poster: String,
    duration_sec: f64,
    chapters: Vec<ReviewChapterMeta>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct ReviewChapterMeta {
    start_sec: f64,
    title: String,
    detail: String,
}

struct ReviewCtx<'a> {
    req: &'a DemoReviewRequest,
    media: &'a Path,
    out: &'a Path,
}

struct LoadedInputs(
    Vec<ReviewDemoMeta>,
    Option<ScenarioCatalog>,
    BTreeMap<String, RecordedDemo>,
);

impl TryFrom<(&Path, &Path, &ReviewCtx<'_>)> for LoadedInputs {
    type Error = DemoReviewError;

    fn try_from(
        (demos_ron, spec, ctx): (&Path, &Path, &ReviewCtx<'_>),
    ) -> std::result::Result<Self, Self::Error> {
        let raw = BoundedFile::read_following_symlinks_to_string(demos_ron, MAX_MANIFEST_BYTES)
            .map_err(|e| DemoReviewError::Io(demos_ron.to_path_buf(), e.to_string()))?;
        let parsed: ReviewCatalogFile = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(&raw)
            .map_err(|e| DemoReviewError::ParseManifest(demos_ron.to_path_buf(), e.to_string()))?;
        let demos = parsed
            .hero
            .into_iter()
            .chain(parsed.use_cases)
            .chain(parsed.features)
            .chain(parsed.feature_demos)
            .chain(parsed.demos)
            .filter(|d| !d.slug.trim().is_empty())
            .collect();
        let catalog = if spec.is_file() {
            let src = BoundedFile::read_following_symlinks_to_string(spec, MAX_MANIFEST_BYTES)
                .map_err(|e| DemoReviewError::Io(spec.to_path_buf(), e.to_string()))?;
            Some(src.parse().map_err(|e: ron::error::SpannedError| {
                DemoReviewError::ParseManifest(spec.to_path_buf(), e.to_string())
            })?)
        } else {
            None
        };
        let mut recorded = BTreeMap::new();
        for dir in [ctx.media, ctx.out] {
            let p = dir.join("manifest.json");
            if p.is_file()
                && let Ok(items) = BoundedFile::read_decoded_str(&p, MAX_MANIFEST_BYTES, |s| {
                    serde_json::from_str::<Vec<RecordedDemo>>(s)
                })
            {
                items.into_iter().for_each(|i| {
                    recorded.entry(i.slug.clone()).or_insert(i);
                });
            }
        }
        Ok(Self(demos, catalog, recorded))
    }
}

struct ResolvedMedia(Option<PathBuf>, PathBuf);

impl From<(&ReviewCtx<'_>, Option<&str>, &str)> for ResolvedMedia {
    fn from((ctx, rec, rel): (&ReviewCtx<'_>, Option<&str>, &str)) -> Self {
        let mut candidates = Vec::new();
        if let Some(r) = rec.filter(|s| !s.trim().is_empty()) {
            let p = PathBuf::from(r);
            candidates.push(if p.is_absolute() {
                p
            } else {
                ctx.media.join(p)
            });
        }
        let clean = rel.trim().trim_start_matches('/');
        if !clean.is_empty() {
            let p = Path::new(clean);
            candidates.push(ctx.media.join(p));
            if let Some(n) = p.file_name() {
                candidates.extend([ctx.media.join(n), ctx.out.join(n)]);
            }
            candidates.extend([
                ctx.out.join(p),
                ctx.req.root.join("website/public").join(p),
                ctx.req.root.join(p),
            ]);
        }
        let expected = candidates
            .first()
            .cloned()
            .unwrap_or_else(|| ctx.media.join(clean));
        Self(candidates.into_iter().find(|p| p.is_file()), expected)
    }
}

struct ExtractedKeyframes(bool, Vec<ChapterKeyframe>);

impl
    TryFrom<(
        &ReviewDemoMeta,
        Option<&Path>,
        Option<&Path>,
        &ReviewCtx<'_>,
    )> for ExtractedKeyframes
{
    type Error = DemoReviewError;

    fn try_from(
        (demo, video, poster, ctx): (
            &ReviewDemoMeta,
            Option<&Path>,
            Option<&Path>,
            &ReviewCtx<'_>,
        ),
    ) -> std::result::Result<Self, Self::Error> {
        let poster_str = poster.map(|p| p.display().to_string());
        let dir = ctx.out.join("keyframes").join(&demo.slug);
        if video.is_some() {
            fs::create_dir_all(&dir)
                .map_err(|e| DemoReviewError::Io(dir.clone(), e.to_string()))?;
        }
        let bin = ctx
            .req
            .ffmpeg_bin
            .as_deref()
            .unwrap_or_else(|| Path::new("ffmpeg"));
        let (mut available, mut frames) = (true, Vec::with_capacity(demo.chapters.len()));
        for (idx, ch) in demo.chapters.iter().enumerate() {
            let chapter_index = idx + 1;
            let (frame_path, extracted) = match video {
                None => (poster_str.clone(), false),
                Some(vp) => {
                    let dst = dir.join(format!("chapter-{chapter_index:02}.jpg"));
                    let ss = format!("{:.3}", ch.start_sec.max(0.0));
                    let out = Command::new(bin)
                        .args(["-y", "-loglevel", "error", "-ss", &ss, "-i"])
                        .arg(vp)
                        .args(["-frames:v", "1", "-q:v", "2"])
                        .arg(&dst)
                        .output();
                    match out {
                        Ok(o) if o.status.success() && dst.is_file() => {
                            (Some(dst.display().to_string()), true)
                        }
                        Ok(o) => {
                            let s = String::from_utf8_lossy(&o.stderr).trim().to_owned();
                            let d = if s.is_empty() {
                                format!("exit {}", o.status.code().unwrap_or(1))
                            } else {
                                s
                            };
                            return Err(DemoReviewError::FfmpegFailed(
                                demo.slug.clone(),
                                chapter_index,
                                d,
                            ));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            available = false;
                            (poster_str.clone(), false)
                        }
                        Err(e) => {
                            return Err(DemoReviewError::FfmpegFailed(
                                demo.slug.clone(),
                                chapter_index,
                                e.to_string(),
                            ));
                        }
                    }
                }
            };
            frames.push(ChapterKeyframe {
                index: chapter_index,
                start_sec: ch.start_sec,
                title: ch.title.clone(),
                detail: ch.detail.clone(),
                frame_path,
                extracted,
            });
        }
        Ok(Self(available, frames))
    }
}

struct SingleDemoOutcome(bool, DemoReviewEntry);

impl TryFrom<(&ReviewDemoMeta, Option<&RecordedDemo>, &ReviewCtx<'_>)> for SingleDemoOutcome {
    type Error = DemoReviewError;

    fn try_from(
        (demo, rec, ctx): (&ReviewDemoMeta, Option<&RecordedDemo>, &ReviewCtx<'_>),
    ) -> std::result::Result<Self, Self::Error> {
        let ResolvedMedia(video, v_exp) =
            ResolvedMedia::from((ctx, rec.map(|r| r.mp4_path.as_str()), demo.video.as_str()));
        if !demo.video.trim().is_empty() && video.is_none() {
            return Err(DemoReviewError::MissingMedia {
                slug: demo.slug.clone(),
                kind: "video",
                expected: v_exp,
            });
        }
        let ResolvedMedia(poster, p_exp) = ResolvedMedia::from((
            ctx,
            rec.map(|r| r.poster_path.as_str()),
            demo.poster.as_str(),
        ));
        if !demo.poster.trim().is_empty() && poster.is_none() {
            return Err(DemoReviewError::MissingMedia {
                slug: demo.slug.clone(),
                kind: "poster",
                expected: p_exp,
            });
        }
        let audit = rec
            .map(|r| PathBuf::from(&r.audit_path))
            .filter(|p| p.is_file())
            .or_else(|| {
                Some(ctx.media.join(format!("audit_{}.png", demo.slug))).filter(|p| p.is_file())
            });
        let ExtractedKeyframes(available, keyframes) =
            ExtractedKeyframes::try_from((demo, video.as_deref(), poster.as_deref(), ctx))?;
        let to_s = |p: PathBuf| p.display().to_string();
        let user_impact_checklist = CRITIC_RUBRIC
            .iter()
            .map(|&a| ChecklistItem {
                axis: a.to_owned(),
                criterion: format!("Verify `{}` ({}) against {a}", demo.slug, demo.title),
                status: "pending_critic".into(),
            })
            .chain(
                demo.chapters
                    .iter()
                    .enumerate()
                    .map(|(i, c)| ChecklistItem {
                        axis: format!("Chapter {} ({:.1}s)", i + 1, c.start_sec),
                        criterion: format!("{}: {}", c.title, c.detail),
                        status: "pending_critic".into(),
                    }),
            )
            .collect();
        Ok(Self(
            available,
            DemoReviewEntry {
                slug: demo.slug.clone(),
                title: demo.title.clone(),
                lead: demo.lead.clone(),
                prompt: demo.prompt.clone(),
                duration_sec: demo.duration_sec,
                video_path: video.map(to_s),
                poster_path: poster.map(to_s),
                audit_sheet_path: audit.map(to_s),
                keyframes,
                user_impact_checklist,
            },
        ))
    }
}

impl TryFrom<&DemoReviewRequest> for DemoReviewPack {
    type Error = DemoReviewError;

    fn try_from(req: &DemoReviewRequest) -> std::result::Result<Self, Self::Error> {
        let res = |p: &Path| {
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                req.root.join(p)
            }
        };
        let (demos_ron, spec, media, out) = (
            res(&req.demos_ron),
            res(&req.spec),
            res(&req.media_dir),
            res(&req.out_dir),
        );
        let ctx = ReviewCtx {
            req,
            media: media.as_path(),
            out: out.as_path(),
        };
        let LoadedInputs(all_demos, catalog, recorded) =
            LoadedInputs::try_from((demos_ron.as_path(), spec.as_path(), &ctx))?;
        let selected: BTreeSet<&str> = req.slugs.iter().map(String::as_str).collect();
        for &slug in &selected {
            if !all_demos.iter().any(|d| d.slug == slug)
                && !catalog
                    .iter()
                    .any(|c| c.screenshots.iter().any(|s| s.slug == slug))
            {
                return Err(DemoReviewError::UnknownSlug(slug.to_owned()));
            }
        }
        fs::create_dir_all(&out).map_err(|e| DemoReviewError::Io(out.clone(), e.to_string()))?;
        let (mut ffmpeg_available, mut demos, mut screenshots) = (true, Vec::new(), Vec::new());
        for d in all_demos
            .iter()
            .filter(|d| selected.is_empty() || selected.contains(d.slug.as_str()))
        {
            let SingleDemoOutcome(ok, entry) =
                SingleDemoOutcome::try_from((d, recorded.get(&d.slug), &ctx))?;
            ffmpeg_available &= ok;
            demos.push(entry);
        }
        for s in catalog
            .iter()
            .flat_map(|c| c.screenshots.iter())
            .filter(|s| selected.is_empty() || selected.contains(s.slug.as_str()))
        {
            let path = res(Path::new(&s.output));
            let meta = fs::metadata(&path).ok();
            let exists = meta.as_ref().is_some_and(|m| m.is_file());
            if !exists && selected.contains(s.slug.as_str()) {
                return Err(DemoReviewError::MissingMedia {
                    slug: s.slug.clone(),
                    kind: "screenshot",
                    expected: path,
                });
            }
            screenshots.push(ScreenshotReviewEntry {
                slug: s.slug.clone(),
                url: s.url.clone(),
                output_path: path.display().to_string(),
                exists,
                bytes: meta.map_or(0, |m| m.len()),
            });
        }
        let pack_path = out.join(REVIEW_PACK_FILE_NAME);
        let pack = Self {
            pack_path: pack_path.display().to_string(),
            out_dir: out.display().to_string(),
            ffmpeg_available,
            demos,
            screenshots,
            critic_rubric: CRITIC_RUBRIC.iter().map(|s| (*s).to_owned()).collect(),
        };
        AtomicFile::write_encoded_with_mode(&pack_path, &pack, 0o644, serde_json::to_vec_pretty)
            .map_err(|e| DemoReviewError::Io(pack_path, e.to_string()))?;
        Ok(pack)
    }
}

fn execute(
    requests: Query<(Entity, &DemoReviewRequest), Without<DemoReviewResult>>,
    mut completed: MessageWriter<DemoReviewCompleted>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let result = DemoReviewPack::try_from(request);
        commands
            .entity(entity)
            .insert(DemoReviewResult(result.clone()));
        completed.write(DemoReviewCompleted { entity, result });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn demo_review_extracts_keyframes_and_checklist() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::create_dir_all(root.join("website/public/demos")).expect("public demos dir");
        fs::create_dir_all(root.join("website/public/screenshots")).expect("shots dir");

        let video_path = root.join("website/public/demos/hero-abc123.mp4");
        let poster_path = root.join("website/public/demos/hero-abc123.jpg");
        let shot_path = root.join("website/public/screenshots/feature-git.png");
        fs::write(&video_path, b"synthetic-mp4-bytes").expect("write video");
        fs::write(&poster_path, b"synthetic-jpg-bytes").expect("write poster");
        fs::write(&shot_path, b"synthetic-png-bytes").expect("write shot");

        fs::write(
            root.join("website/demos.ron"),
            r#"(
                media_base_url: "https://cdn.example.com",
                hero: (
                    slug: "hero",
                    title: "Start a Session",
                    lead: "Open a session and review code side by side.",
                    prompt: "Review src/router.rs",
                    video: "/demos/hero-abc123.mp4",
                    poster: "/demos/hero-abc123.jpg",
                    duration_sec: 14.0,
                    chapters: [
                        (start_sec: 0.0, title: "Start Session", detail: "Launch from Start page."),
                        (start_sec: 6.5, title: "Review Diff", detail: "Inspect inline hunks."),
                    ],
                ),
            )"#,
        )
        .expect("write demos.ron");
        fs::write(
            root.join("website/demo-scenarios.ron"),
            r#"(
                defaults: (
                    target_duration_sec: 14.0,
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
                    slug: "hero",
                    space_name: "Pulse API",
                    steps: [(action: "open_page", url: "vmux://start/", hold_sec: 2.0)],
                )],
                screenshots: [(
                    slug: "feature-git",
                    url: "vmux://git/",
                    kind: "page",
                    output: "website/public/screenshots/feature-git.png",
                )],
            )"#,
        )
        .expect("write demo-scenarios.ron");

        let ffmpeg_log = root.join("ffmpeg-invocations.log");
        let fake_ffmpeg = root.join("fake-ffmpeg.sh");
        fs::write(
            &fake_ffmpeg,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\nout=\"\"\nfor arg in \"$@\"; do out=\"$arg\"; done\nprintf 'JPEG-FRAME' > \"$out\"\n",
                ffmpeg_log.display()
            ),
        )
        .expect("write fake ffmpeg");
        fs::set_permissions(&fake_ffmpeg, fs::Permissions::from_mode(0o755))
            .expect("chmod fake ffmpeg");

        let out_dir = root.join("review-out");
        let mut app = App::new();
        app.add_plugins(DemoReviewPlugin);
        let entity = app
            .world_mut()
            .spawn(DemoReviewRequest {
                root: root.to_path_buf(),
                spec: PathBuf::from("website/demo-scenarios.ron"),
                demos_ron: PathBuf::from("website/demos.ron"),
                media_dir: root.join("website/public"),
                out_dir: out_dir.clone(),
                slugs: Vec::new(),
                ffmpeg_bin: Some(fake_ffmpeg.clone()),
            })
            .id();
        app.update();

        let result = app
            .world()
            .get::<DemoReviewResult>(entity)
            .expect("review result");
        let pack = result.0.as_ref().expect("review pack succeeded");
        assert!(pack.ffmpeg_available);
        assert_eq!(pack.demos.len(), 1);
        assert_eq!(pack.screenshots.len(), 1);
        assert!(pack.screenshots[0].exists);
        assert_eq!(pack.critic_rubric.len(), 5);

        let hero = &pack.demos[0];
        assert_eq!(hero.slug, "hero");
        assert_eq!(hero.keyframes.len(), 2);
        assert!(hero.keyframes.iter().all(|kf| kf.extracted));
        assert!(out_dir.join("keyframes/hero/chapter-01.jpg").is_file());
        assert!(out_dir.join("keyframes/hero/chapter-02.jpg").is_file());
        assert_eq!(hero.user_impact_checklist.len(), 7);
        assert!(out_dir.join(REVIEW_PACK_FILE_NAME).is_file());

        let saved: DemoReviewPack = serde_json::from_str(
            &fs::read_to_string(out_dir.join(REVIEW_PACK_FILE_NAME)).expect("read pack"),
        )
        .expect("valid pack json");
        assert_eq!(saved, *pack);

        let log_text = fs::read_to_string(&ffmpeg_log).expect("read ffmpeg log");
        assert!(log_text.contains("-ss 0.000"));
        assert!(log_text.contains("-ss 6.500"));

        fs::remove_file(&video_path).expect("remove video");
        let missing_entity = app
            .world_mut()
            .spawn(DemoReviewRequest {
                root: root.to_path_buf(),
                spec: PathBuf::from("website/demo-scenarios.ron"),
                demos_ron: PathBuf::from("website/demos.ron"),
                media_dir: root.join("website/public"),
                out_dir: root.join("review-out-missing"),
                slugs: vec!["hero".into()],
                ffmpeg_bin: Some(fake_ffmpeg),
            })
            .id();
        app.update();

        let missing_err = app
            .world()
            .get::<DemoReviewResult>(missing_entity)
            .expect("missing result")
            .0
            .as_ref()
            .expect_err("expected missing media error");
        assert!(matches!(
            missing_err,
            DemoReviewError::MissingMedia {
                slug,
                kind: "video",
                ..
            } if slug == "hero"
        ));
    }
}
