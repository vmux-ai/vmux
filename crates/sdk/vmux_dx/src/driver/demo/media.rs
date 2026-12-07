use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

use crate::Result;
use crate::demo::stage::build_frosted_wallpaper_png;
use crate::demo::sync::{RecordedDemo, sync_demos_ron_text};

pub(crate) fn ensure_frosted_wallpaper(path: &Path) -> Result<()> {
    if fs::metadata(path).is_ok_and(|meta| meta.len() > 10_000) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, build_frosted_wallpaper_png()?)?;
    Ok(())
}

pub(crate) fn encode_and_audit(
    slug: &str,
    raw_mp4: &Path,
    raw_marks: &[f64],
    out_dir: &Path,
    target_total: f64,
    max_width: u32,
    agent_id: Option<String>,
    agent_label: Option<String>,
) -> Result<RecordedDemo> {
    let raw_dur = probe_duration(raw_mp4)?;
    let speed = (raw_dur / target_total).max(1.0);
    let out_mp4 = out_dir.join(format!("{slug}.mp4"));
    let out_poster = out_dir.join(format!("{slug}.jpg"));
    let out_audit = out_dir.join(format!("audit_{slug}.png"));
    let vf = format!("setpts=PTS/{speed:.4},scale='min({max_width},iw)':-2:flags=lanczos");

    run_ffmpeg(&[
        "-y",
        "-i",
        raw_mp4.to_str().unwrap_or_default(),
        "-vf",
        &vf,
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

    let final_dur = (probe_duration(&out_mp4)? * 10.0).round() / 10.0;
    let mut scaled_marks = vec![0.0];
    for &mark in raw_marks.iter().skip(1) {
        let prev = *scaled_marks.last().unwrap_or(&0.0);
        let val = (((mark / speed).max(prev + 1.0).min(final_dur - 1.5)) * 10.0).round() / 10.0;
        scaled_marks.push(val);
    }

    let poster_ss = (scaled_marks.last().copied().unwrap_or(0.0) + 1.5)
        .min(final_dur - 0.8)
        .max(1.0);
    let poster_ss_arg = format!("{poster_ss:.2}");
    run_ffmpeg(&[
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

    build_contact_sheet(
        slug,
        &out_mp4,
        &scaled_marks,
        final_dur,
        out_dir,
        &out_audit,
    )?;

    let mp4_sha = sha256_hex(&out_mp4)?;
    let poster_sha = sha256_hex(&out_poster)?;
    Ok(RecordedDemo {
        slug: slug.to_owned(),
        raw_duration_sec: (raw_dur * 10.0).round() / 10.0,
        duration_sec: final_dur,
        chapters_start_sec: scaled_marks,
        mp4_path: out_mp4.display().to_string(),
        mp4_bytes: fs::metadata(&out_mp4)?.len(),
        r2_key: format!("demos/{slug}-{}.mp4", &mp4_sha[..8]),
        mp4_sha256: mp4_sha,
        poster_path: out_poster.display().to_string(),
        poster_bytes: fs::metadata(&out_poster)?.len(),
        poster_r2_key: format!("demos/{slug}-{}.jpg", &poster_sha[..8]),
        audit_path: out_audit.display().to_string(),
        agent_id,
        agent_label,
    })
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
    while times.len() < 4 {
        times.push((final_dur - 0.5).max(0.5));
    }
    let mut frames = Vec::with_capacity(4);
    for (idx, ts) in times.iter().take(4).enumerate() {
        let fp = out_dir.join(format!("_frame_{slug}_{idx}.png"));
        let ts_arg = format!("{ts:.2}");
        run_ffmpeg(&[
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
    let result = run_ffmpeg(&[
        "-y",
        "-i",
        frames[0].to_str().unwrap_or_default(),
        "-i",
        frames[1].to_str().unwrap_or_default(),
        "-i",
        frames[2].to_str().unwrap_or_default(),
        "-i",
        frames[3].to_str().unwrap_or_default(),
        "-filter_complex",
        "[0:v][1:v]hstack=inputs=2[top];[2:v][3:v]hstack=inputs=2[bot];[top][bot]vstack=inputs=2",
        out_audit.to_str().unwrap_or_default(),
    ]);
    for fp in frames {
        let _ = fs::remove_file(fp);
    }
    result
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
    let bytes = fs::read(path)?;
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    Ok(hex)
}

pub(crate) fn sync_demos_ron(demos_ron_path: &Path, manifest: &[RecordedDemo]) -> Result<()> {
    let source = fs::read_to_string(demos_ron_path)?;
    let updated = sync_demos_ron_text(&source, manifest);
    fs::write(demos_ron_path, updated)?;
    Ok(())
}
