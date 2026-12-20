use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

use crate::Result;
use crate::demo::quality::{ChapterMarkScaler, PacingPlan, PngSurface, RawSegment};
use crate::demo::stage::WallpaperSpec;
use crate::demo::sync::RecordedDemo;
use crate::demo::telemetry::DemoTelemetry;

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

pub(crate) struct MediaStore;

impl MediaStore {
    pub(crate) fn resolve_demo_wallpaper(
        explicit: Option<&Path>,
        default_wallpaper: Option<&Path>,
        out_dir: &Path,
    ) -> Result<PathBuf> {
        if let Some(path) = explicit {
            if path == Path::new("os") {
                return Self::resolve_os_wallpaper(out_dir);
            }
            if !fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
                return Err(format!("wallpaper file not found: {}", path.display()).into());
            }
            return Self::ensure_image_wallpaper(path, out_dir);
        }
        if let Some(default_path) = default_wallpaper
            && fs::metadata(default_path).is_ok_and(|meta| meta.is_file())
        {
            return Self::ensure_image_wallpaper(default_path, out_dir);
        }
        let fallback = out_dir.join("frosted_wallpaper_light.png");
        Self::ensure_frosted_wallpaper(&fallback)?;
        Ok(fallback)
    }

    fn ensure_image_wallpaper(source: &Path, out_dir: &Path) -> Result<PathBuf> {
        let is_video = source
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mov") || ext.eq_ignore_ascii_case("mp4"));
        if !is_video {
            return Ok(source.to_path_buf());
        }
        fs::create_dir_all(out_dir)?;
        let out_path = out_dir.join("os_wallpaper.png");
        let src = source.to_string_lossy();
        let dst = out_path.to_string_lossy();
        Self::run_ffmpeg(&["-y", "-i", src.as_ref(), "-frames:v", "1", dst.as_ref()])?;
        Ok(out_path)
    }

    fn resolve_os_wallpaper(out_dir: &Path) -> Result<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            if let Some(aerial) = Self::resolve_macos_aerial_video() {
                return Self::ensure_image_wallpaper(&aerial, out_dir);
            }
            if let Ok(output) = Command::new("swift")
                .args([
                    "-e",
                    "import AppKit; if let s = NSScreen.main, let u = NSWorkspace.shared.desktopImageURL(for: s) { print(u.path) }",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output()
                && output.status.success()
            {
                let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !raw.is_empty() {
                    let candidate = PathBuf::from(raw);
                    if fs::metadata(&candidate).is_ok_and(|meta| meta.is_file()) {
                        return Ok(candidate);
                    }
                }
            }
            for fallback in [
                "/System/Library/CoreServices/DefaultDesktop.heic",
                "/System/Library/Desktop Pictures/Sonoma.heic",
                "/System/Library/Desktop Pictures/Mac Blue.heic",
                "/System/Library/Desktop Pictures/Radial Sky Blue.heic",
            ] {
                let candidate = PathBuf::from(fallback);
                if fs::metadata(&candidate).is_ok_and(|meta| meta.is_file()) {
                    return Ok(candidate);
                }
            }
        }
        let fallback = out_dir.join("frosted_wallpaper_light.png");
        Self::ensure_frosted_wallpaper(&fallback)?;
        Ok(fallback)
    }

    #[cfg(target_os = "macos")]
    fn resolve_macos_aerial_video() -> Option<PathBuf> {
        let script = concat!(
            "import plistlib, os\n",
            "p = os.path.expanduser('~/Library/Application Support/com.apple.wallpaper/Store/Index.plist')\n",
            "d = plistlib.load(open(p, 'rb'))\n",
            "ch = d['AllSpacesAndDisplays']['Linked']['Content']['Choices'][0]\n",
            "if ch.get('Provider') == 'com.apple.wallpaper.choice.aerials':\n",
            "    aid = plistlib.loads(ch['Configuration'])['assetID']\n",
            "    print(os.path.expanduser(f'~/Library/Application Support/com.apple.wallpaper/aerials/videos/{aid}.mov'))\n",
        );
        let output = Command::new("python3")
            .args(["-c", script])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return None;
        }
        let candidate = PathBuf::from(raw);
        fs::metadata(&candidate)
            .is_ok_and(|meta| meta.is_file())
            .then_some(candidate)
    }

    pub(crate) fn ensure_frosted_wallpaper(path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let spec = WallpaperSpec {
            width: 1600,
            height: 1000,
        };
        vmux_path::AtomicFile::write_with_mode(path, &spec.render_png()?, 0o644)?;
        Ok(())
    }

    pub(crate) fn ensure_dark_wallpaper(path: &Path) -> Result<()> {
        if fs::metadata(path).is_ok_and(|meta| meta.len() > 10_000) {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let spec = WallpaperSpec {
            width: 1600,
            height: 1000,
        };
        vmux_path::AtomicFile::write_with_mode(path, &spec.render_dark_png()?, 0o644)?;
        Ok(())
    }

    pub(crate) fn encode_and_audit(job: &EncodeJob, out_dir: &Path) -> Result<RecordedDemo> {
        let slug = &job.slug;
        let raw_dur = Self::probe_duration(&job.raw_mp4)?;
        let plan = PacingPlan::build(&job.segments, raw_dur, job.target_duration_sec);
        let out_mp4 = out_dir.join(format!("{slug}.mp4"));
        let out_poster = out_dir.join(format!("{slug}.jpg"));
        let out_audit = out_dir.join(format!("audit_{slug}.png"));
        let filter = plan.ffmpeg_filter_complex(job.max_width);

        Self::run_ffmpeg(&[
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
        ])?;

        let final_dur = (Self::probe_duration(&out_mp4)? * 10.0).round() / 10.0;
        let scaled_marks = ChapterMarkScaler(&plan).scale(&job.marks, final_dur);

        let last_mark = scaled_marks.last().copied().unwrap_or(0.0);
        let poster_ss = (last_mark + ((final_dur - last_mark) * 0.72).max(1.5))
            .min(final_dur - 0.8)
            .max(1.0);
        let poster_ss_arg = format!("{poster_ss:.2}");
        Self::run_ffmpeg(&[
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
        ])?;

        Self::build_contact_sheet(
            slug,
            &out_mp4,
            &scaled_marks,
            final_dur,
            out_dir,
            &out_audit,
        )?;

        let mp4_sha = Self::sha256_hex(&out_mp4)?;
        let poster_sha = Self::sha256_hex(&out_poster)?;
        Ok(RecordedDemo {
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

    pub(crate) fn sync_demos_ron(demos_ron_path: &Path, manifest: &[RecordedDemo]) -> Result<()> {
        let source =
            vmux_path::BoundedFile::read_regular_to_string(demos_ron_path, 4 * 1024 * 1024)?;
        let updated = RecordedDemo::sync_demos_ron_text(&source, manifest);
        vmux_path::AtomicFile::write_with_mode(demos_ron_path, updated.as_bytes(), 0o644)?;
        Ok(())
    }

    fn build_contact_sheet(
        slug: &str,
        mp4: &Path,
        marks: &[f64],
        final_dur: f64,
        out_dir: &Path,
        out_audit: &Path,
    ) -> Result<()> {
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
            let fp = out_dir.join(format!("_frame_{slug}_{idx}.png"));
            let ts_arg = format!("{ts:.2}");
            Self::run_ffmpeg(&[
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
            ])?;
            frames.push(fp);
        }
        let mut blank_chapters = Vec::new();
        for (idx, fp) in frames.iter().take(marks.len().max(1)).enumerate() {
            if let Ok(bytes) = vmux_path::BoundedFile::read_regular(fp, 32 * 1024 * 1024)
                && let Ok(surface) = PngSurface::try_from(bytes.as_slice())
            {
                surface.verify_aspect_ratio(slug)?;
                if surface.is_blank_pane((0.48, 0.14, 0.98, 0.88)) {
                    blank_chapters.push(format!(
                        "chapter {} ({:.0}% uniform)",
                        idx + 1,
                        surface.blank_ratio((0.48, 0.14, 0.98, 0.88)) * 100.0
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
        args.push(out_audit.to_string_lossy().into_owned());
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let result = Self::run_ffmpeg(&arg_refs);
        for fp in frames {
            let _ = fs::remove_file(fp);
        }
        result?;
        if !blank_chapters.is_empty() {
            return Err(format!(
                "[{slug}] Gate 2 visual audit rejected blank pane in {} (see {})",
                blank_chapters.join(", "),
                out_audit.display()
            )
            .into());
        }
        Ok(())
    }

    fn probe_duration(path: &Path) -> Result<f64> {
        let output = Command::new("ffprobe")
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
            return Err(format!("ffprobe failed on {}", path.display()).into());
        }
        let text = String::from_utf8_lossy(&output.stdout);
        text.trim()
            .parse::<f64>()
            .map_err(|error| format!("invalid ffprobe duration '{text}': {error}").into())
    }

    fn run_ffmpeg(args: &[&str]) -> Result<()> {
        let status = Command::new("ffmpeg")
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(format!("ffmpeg failed with status {status}").into());
        }
        Ok(())
    }

    fn sha256_hex(path: &Path) -> Result<String> {
        let bytes = vmux_path::BoundedFile::read_regular(path, 256 * 1024 * 1024)?;
        let digest = Sha256::digest(bytes);
        let mut hex = String::with_capacity(64);
        for byte in digest {
            hex.push_str(&format!("{byte:02x}"));
        }
        Ok(hex)
    }
}
