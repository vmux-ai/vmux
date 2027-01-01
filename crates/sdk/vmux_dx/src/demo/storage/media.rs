use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

use crate::Result;
use crate::demo::run::quality::{
    BLANK_DOMINANCE_THRESHOLD, BlankRatio, ChapterMarkScaler, PacingPlan, PngSurface, RawSegment,
};
use crate::demo::run::stage::WallpaperSpec;
use crate::demo::run::sync::{ManifestRewrite, RecordedDemo};
use crate::demo::run::telemetry::DemoTelemetry;
use crate::platform::demo::OsWallpaperPath;

pub(crate) struct EncodeJob {
    pub slug: String,
    pub raw_mp4: PathBuf,
    pub marks: Vec<f64>,
    pub segments: Vec<RawSegment>,
    pub target_duration_sec: f64,
    pub max_width: u32,
    pub agent_id: Option<String>,
    pub agent_label: Option<String>,
    pub telemetry: Option<DemoTelemetry>,
}

impl TryFrom<(&EncodeJob, &Path)> for RecordedDemo {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((job, out_dir): (&EncodeJob, &Path)) -> Result<Self> {
        let slug = &job.slug;
        let raw_dur = f64::try_from(MediaTool("ffprobe", &[], Some(&job.raw_mp4)))?;
        let plan = PacingPlan::from((job.segments.as_slice(), raw_dur, job.target_duration_sec));
        let out_mp4 = out_dir.join(format!("{slug}.mp4"));
        let out_poster = out_dir.join(format!("{slug}.jpg"));
        let out_audit = out_dir.join(format!("audit_{slug}.png"));
        let filter = format!("{plan:width$}", width = job.max_width as usize);

        <()>::try_from(MediaTool(
            "ffmpeg",
            &[
                "-y",
                "-i",
                job.raw_mp4.to_str().unwrap_or_default(),
                "-filter_complex",
                &filter,
                "-map",
                "[vout]",
                "-r",
                "30",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-crf",
                "23",
                "-preset",
                "fast",
                "-g",
                "15",
                "-keyint_min",
                "15",
                "-sc_threshold",
                "0",
                "-movflags",
                "+faststart",
                "-an",
                out_mp4.to_str().unwrap_or_default(),
            ],
            None,
        ))?;

        let final_dur =
            (f64::try_from(MediaTool("ffprobe", &[], Some(&out_mp4)))? * 10.0).round() / 10.0;
        let scaled_marks = Vec::from(ChapterMarkScaler(&plan, &job.marks, final_dur));

        let last_mark = scaled_marks.last().copied().unwrap_or(0.0);
        let poster_ss = (last_mark + ((final_dur - last_mark) * 0.72).max(1.5))
            .min(final_dur - 0.8)
            .max(1.0);
        let poster_ss_arg = format!("{poster_ss:.2}");
        <()>::try_from(MediaTool(
            "ffmpeg",
            &[
                "-y",
                "-ss",
                &poster_ss_arg,
                "-i",
                out_mp4.to_str().unwrap_or_default(),
                "-frames:v",
                "1",
                "-q:v",
                "3",
                out_poster.to_str().unwrap_or_default(),
            ],
            None,
        ))?;

        <()>::try_from(ContactSheet {
            slug: slug.to_owned(),
            out_dir: out_dir.to_path_buf(),
            out_audit: out_audit.clone(),
            mp4: &out_mp4,
            marks: &scaled_marks,
            final_dur,
        })?;

        let mp4_sha = String::try_from(MediaTool("sha256", &[], Some(&out_mp4)))?;
        let poster_sha = String::try_from(MediaTool("sha256", &[], Some(&out_poster)))?;
        Ok(Self {
            slug: slug.to_owned(),
            raw_duration_sec: (raw_dur * 10.0).round() / 10.0,
            duration_sec: final_dur,
            chapters_start_sec: scaled_marks,
            mp4_path: out_mp4.display().to_string(),
            mp4_bytes: fs::metadata(&out_mp4)?.len(),
            r2_key: format!("demos/{slug}-{}.mp4", mp4_sha.get(..8).unwrap_or(&mp4_sha)),
            mp4_sha256: mp4_sha,
            poster_path: out_poster.display().to_string(),
            poster_bytes: fs::metadata(&out_poster)?.len(),
            poster_r2_key: format!(
                "demos/{slug}-{}.jpg",
                poster_sha.get(..8).unwrap_or(&poster_sha)
            ),
            audit_path: out_audit.display().to_string(),
            agent_id: job.agent_id.clone(),
            agent_label: job.agent_label.clone(),
            ui_fingerprint: None,
            telemetry: job.telemetry.clone(),
        })
    }
}

pub(crate) struct DemoWallpaperLookup<'a> {
    pub store_dir: &'a Path,
    pub explicit: Option<&'a Path>,
    pub default_wallpaper: Option<&'a Path>,
}

impl TryFrom<DemoWallpaperLookup<'_>> for PathBuf {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(lookup: DemoWallpaperLookup<'_>) -> Result<Self> {
        let DemoWallpaperLookup {
            store_dir,
            explicit,
            default_wallpaper,
        } = lookup;
        let ensure_image = |source: &Path| -> Result<Self> {
            let is_video = source
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("mov") || ext.eq_ignore_ascii_case("mp4")
                });
            if !is_video {
                return Ok(source.to_path_buf());
            }
            fs::create_dir_all(store_dir)?;
            let out_path = store_dir.join("os_wallpaper.png");
            let src = source.to_string_lossy();
            let dst = out_path.to_string_lossy();
            <()>::try_from(MediaTool(
                "ffmpeg",
                &["-y", "-i", src.as_ref(), "-frames:v", "1", dst.as_ref()],
                None,
            ))?;
            Ok(out_path)
        };
        let write_frosted = |fallback: &Path| -> Result<()> {
            if let Some(parent) = fallback.parent() {
                fs::create_dir_all(parent)?;
            }
            let png = Vec::<u8>::try_from(WallpaperSpec {
                width: 1600,
                height: 1000,
                dark: false,
            })?;
            vmux_path::AtomicPublication::from((fallback.as_ref(), png.as_ref(), 0o644)).result?;
            Ok(())
        };
        if let Some(path) = explicit {
            if path == Path::new("os") {
                if let Some(wallpaper) = OsWallpaperPath::from(()).0 {
                    return ensure_image(&wallpaper);
                }
                let fallback = store_dir.join("frosted_wallpaper_light.png");
                write_frosted(&fallback)?;
                return Ok(fallback);
            }
            if !fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
                return Err(format!("wallpaper file not found: {}", path.display()).into());
            }
            return ensure_image(path);
        }
        if let Some(default_path) = default_wallpaper
            && fs::metadata(default_path).is_ok_and(|meta| meta.is_file())
        {
            return ensure_image(default_path);
        }
        let fallback = store_dir.join("frosted_wallpaper_light.png");
        write_frosted(&fallback)?;
        Ok(fallback)
    }
}

pub(crate) struct DarkWallpaperFile<'a>(pub &'a Path);

impl TryFrom<DarkWallpaperFile<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(DarkWallpaperFile(path): DarkWallpaperFile<'_>) -> Result<Self> {
        if fs::metadata(path).is_ok_and(|meta| meta.len() > 10_000) {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let png = Vec::<u8>::try_from(WallpaperSpec {
            width: 1600,
            height: 1000,
            dark: true,
        })?;
        vmux_path::AtomicPublication::from((path.as_ref(), png.as_ref(), 0o644)).result?;
        Ok(())
    }
}

pub(crate) struct DemosRonSync<'a> {
    pub path: &'a Path,
    pub manifest: &'a [RecordedDemo],
}

impl TryFrom<DemosRonSync<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(DemosRonSync { path, manifest }: DemosRonSync<'_>) -> Result<Self> {
        let source = String::try_from(vmux_path::BoundedRegular(path.as_ref(), 4 * 1024 * 1024))?;
        let updated = String::from(ManifestRewrite {
            source: source.as_str(),
            manifest,
        });
        vmux_path::AtomicPublication::from((path.as_ref(), updated.as_bytes(), 0o644)).result?;
        Ok(())
    }
}

struct ContactSheet<'a> {
    slug: String,
    out_dir: PathBuf,
    out_audit: PathBuf,
    mp4: &'a Path,
    marks: &'a [f64],
    final_dur: f64,
}

impl TryFrom<ContactSheet<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(sheet: ContactSheet<'_>) -> Result<Self> {
        let (mp4, marks, final_dur) = (sheet.mp4, sheet.marks, sheet.final_dur);
        let mut times = Vec::new();
        for (idx, &start) in marks.iter().enumerate() {
            let end = marks.get(idx + 1).copied().unwrap_or(final_dur);
            let mid = (start + ((end - start) * 0.65).max(0.8)).min(final_dur - 0.4);
            times.push(mid.max(0.2));
        }
        let target_count = if times.len() <= 4 {
            4
        } else {
            times.len().next_multiple_of(2)
        };
        while times.len() < target_count {
            times.push((final_dur - 0.5).max(0.5));
        }
        let mut frames = Vec::with_capacity(times.len());
        for (idx, ts) in times.iter().enumerate() {
            let fp = sheet
                .out_dir
                .join(format!("_frame_{}_{idx}.png", sheet.slug));
            let ts_arg = format!("{ts:.2}");
            <()>::try_from(MediaTool(
                "ffmpeg",
                &[
                    "-y",
                    "-ss",
                    &ts_arg,
                    "-i",
                    mp4.to_str().unwrap_or_default(),
                    "-frames:v",
                    "1",
                    "-vf",
                    "scale=720:-1",
                    fp.to_str().unwrap_or_default(),
                ],
                None,
            ))?;
            frames.push(fp);
        }
        let mut blank_chapters = Vec::new();
        for (idx, fp) in frames.iter().take(marks.len().max(1)).enumerate() {
            if let Ok(bytes) =
                Vec::<u8>::try_from(vmux_path::BoundedRegular(fp.as_ref(), 32 * 1024 * 1024))
                && let Ok(surface) = PngSurface::try_from(bytes.as_slice())
            {
                <()>::try_from(&surface).map_err(|e| format!("[{}] {e}", sheet.slug))?;
                let ratio = BlankRatio::from((&surface, (0.48, 0.14, 0.98, 0.88))).0;
                if ratio >= BLANK_DOMINANCE_THRESHOLD {
                    blank_chapters.push(format!(
                        "chapter {} ({:.0}% uniform)",
                        idx + 1,
                        ratio * 100.0
                    ));
                }
            }
        }
        let rows = frames.len() / 2;
        let mut filter_parts = Vec::new();
        for r in 0..rows {
            filter_parts.push(format!(
                "[{}:v][{}:v]hstack=inputs=2[r{r}]",
                r * 2,
                r * 2 + 1
            ));
        }
        let row_labels: String = (0..rows).map(|r| format!("[r{r}]")).collect();
        filter_parts.push(format!("{row_labels}vstack=inputs={rows}"));
        let filter_complex = filter_parts.join(";");
        let mut args: Vec<String> = vec!["-y".to_string()];
        for fp in &frames {
            args.push("-i".to_string());
            args.push(fp.to_string_lossy().into_owned());
        }
        args.push("-filter_complex".to_string());
        args.push(filter_complex);
        args.push(sheet.out_audit.to_string_lossy().into_owned());
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let result = <()>::try_from(MediaTool("ffmpeg", arg_refs.as_slice(), None));
        for fp in frames {
            let _ = fs::remove_file(fp);
        }
        result?;
        if !blank_chapters.is_empty() {
            return Err(format!(
                "[{}] Gate 2 visual audit rejected blank pane in {} (see {})",
                sheet.slug,
                blank_chapters.join(", "),
                sheet.out_audit.display()
            )
            .into());
        }
        Ok(())
    }
}

struct MediaTool<'a>(&'static str, &'a [&'a str], Option<&'a Path>);

impl TryFrom<MediaTool<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(MediaTool(bin, args, _): MediaTool<'_>) -> Result<Self> {
        let status = Command::new(bin)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(format!("{bin} failed with status {status}").into());
        }
        Ok(())
    }
}

impl TryFrom<MediaTool<'_>> for f64 {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(MediaTool(bin, _, path): MediaTool<'_>) -> Result<Self> {
        let path = path.ok_or("ffprobe requires path")?;
        let output = Command::new(bin)
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "default=noprint_wrappers=1:nokey=1",
            ])
            .arg(path)
            .output()?;
        if !output.status.success() {
            return Err(format!("{bin} failed on {}", path.display()).into());
        }
        let text = String::from_utf8_lossy(&output.stdout);
        text.trim()
            .parse::<f64>()
            .map_err(|error| format!("invalid ffprobe duration '{text}': {error}").into())
    }
}

impl TryFrom<MediaTool<'_>> for String {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(MediaTool(_, _, path): MediaTool<'_>) -> Result<Self> {
        let path = path.ok_or("sha256 requires path")?;
        let bytes =
            Vec::<u8>::try_from(vmux_path::BoundedRegular(path.as_ref(), 256 * 1024 * 1024))?;
        let digest = Sha256::digest(bytes);
        let mut hex = String::with_capacity(64);
        for byte in digest {
            hex.push_str(&format!("{byte:02x}"));
        }
        Ok(hex)
    }
}
