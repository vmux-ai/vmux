use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::demo::{ActiveDemoStep, ChapterMark, MarkDemoChapter, RecordedChapters};

#[derive(Clone, Debug, PartialEq)]
pub enum StudioError {
    InvalidTrimRange { start_ms: u64, end_ms: u64 },
    UnknownClip(String),
    InvalidPlaybackRate(f32),
    EmptyChapterTitle,
    EmptyTimeline,
}

impl fmt::Display for StudioError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTrimRange { start_ms, end_ms } => write!(
                formatter,
                "trim end ({end_ms}ms) must be greater than start ({start_ms}ms)"
            ),
            Self::UnknownClip(clip_id) => write!(formatter, "unknown studio clip '{clip_id}'"),
            Self::InvalidPlaybackRate(rate) => {
                write!(
                    formatter,
                    "playback rate {rate} out of supported 0.25..=4.0 range"
                )
            }
            Self::EmptyChapterTitle => formatter.write_str("chapter title must not be empty"),
            Self::EmptyTimeline => {
                formatter.write_str("studio timeline contains no clips to export")
            }
        }
    }
}

impl Error for StudioError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrimRange {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl TryFrom<(u64, u64)> for TrimRange {
    type Error = StudioError;

    fn try_from((start_ms, end_ms): (u64, u64)) -> Result<Self, Self::Error> {
        if end_ms <= start_ms {
            return Err(StudioError::InvalidTrimRange { start_ms, end_ms });
        }
        Ok(Self { start_ms, end_ms })
    }
}

impl From<TrimRange> for u64 {
    fn from(range: TrimRange) -> Self {
        range.end_ms.saturating_sub(range.start_ms)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StudioDurationMs(pub u64);

impl From<(TrimRange, f32)> for StudioDurationMs {
    fn from((range, rate): (TrimRange, f32)) -> Self {
        let clamped = rate.clamp(0.25, 4.0) as f64;
        Self(((u64::from(range) as f64) / clamped).round().max(1.0) as u64)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioClip {
    pub id: String,
    pub source_path: PathBuf,
    pub trim: TrimRange,
    pub rate: f32,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioChapter {
    pub title: String,
    pub start_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StudioExportFormat {
    #[default]
    WebMp4,
    WebM,
    Gif,
    PosterJpg,
    PosterWebp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioExportPlan {
    pub format: StudioExportFormat,
    pub output_path: PathBuf,
    pub chapters_json_path: Option<PathBuf>,
    pub poster_path: Option<PathBuf>,
    pub crf: u8,
    pub max_width: u32,
    pub faststart: bool,
    #[serde(default)]
    pub keyframe_interval_frames: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioR2Key(pub String);

impl From<(&str, &str, &str)> for StudioR2Key {
    fn from((slug, sha256_hex, ext): (&str, &str, &str)) -> Self {
        let safe_slug: String = slug
            .trim()
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
            .collect();
        let short_hash: String = sha256_hex
            .trim()
            .chars()
            .filter(|ch| ch.is_ascii_hexdigit())
            .take(8)
            .collect::<String>()
            .to_ascii_lowercase();
        let clean_ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        Self(format!("demos/{safe_slug}-{short_hash}.{clean_ext}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioExportArgs(pub Vec<String>);

impl From<(&str, &str, &Path, &str)> for StudioExportArgs {
    fn from((bucket, key, local_path, content_type): (&str, &str, &Path, &str)) -> Self {
        Self(vec![
            "r2".to_string(),
            "object".to_string(),
            "put".to_string(),
            format!("{bucket}/{key}"),
            "--file".to_string(),
            local_path.to_string_lossy().into_owned(),
            "--content-type".to_string(),
            content_type.to_string(),
            "--cache-control".to_string(),
            "public, max-age=31536000, immutable".to_string(),
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StudioApplied;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StudioTimeline {
    pub title: String,
    pub clips: Vec<StudioClip>,
    pub chapters: Vec<StudioChapter>,
}

impl From<&StudioTimeline> for u64 {
    fn from(timeline: &StudioTimeline) -> Self {
        timeline
            .clips
            .iter()
            .map(|clip| StudioDurationMs::from((clip.trim, clip.rate)).0)
            .sum()
    }
}

impl TryFrom<(&mut StudioTimeline, &str, TrimRange)> for StudioApplied {
    type Error = StudioError;

    fn try_from(
        (timeline, clip_id, trim): (&mut StudioTimeline, &str, TrimRange),
    ) -> Result<Self, Self::Error> {
        let clip = timeline
            .clips
            .iter_mut()
            .find(|clip| clip.id == clip_id)
            .ok_or_else(|| StudioError::UnknownClip(clip_id.to_string()))?;
        clip.trim = trim;
        Ok(Self)
    }
}

impl TryFrom<(&mut StudioTimeline, &str, f32)> for StudioApplied {
    type Error = StudioError;

    fn try_from(
        (timeline, clip_id, rate): (&mut StudioTimeline, &str, f32),
    ) -> Result<Self, Self::Error> {
        if !rate.is_finite() || !(0.25..=4.0).contains(&rate) {
            return Err(StudioError::InvalidPlaybackRate(rate));
        }
        let clip = timeline
            .clips
            .iter_mut()
            .find(|clip| clip.id == clip_id)
            .ok_or_else(|| StudioError::UnknownClip(clip_id.to_string()))?;
        clip.rate = rate;
        Ok(Self)
    }
}

impl TryFrom<(&mut StudioTimeline, String, u64)> for StudioApplied {
    type Error = StudioError;

    fn try_from(
        (timeline, title, start_ms): (&mut StudioTimeline, String, u64),
    ) -> Result<Self, Self::Error> {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Err(StudioError::EmptyChapterTitle);
        }
        timeline.chapters.push(StudioChapter {
            title: trimmed.to_string(),
            start_ms,
            end_ms: None,
        });
        timeline.chapters.sort_by_key(|chapter| chapter.start_ms);
        let total = u64::from(&*timeline);
        for idx in 0..timeline.chapters.len() {
            let next_start = timeline
                .chapters
                .get(idx + 1)
                .map(|next| next.start_ms)
                .or_else(|| (total > timeline.chapters[idx].start_ms).then_some(total));
            timeline.chapters[idx].end_ms = next_start;
        }
        Ok(Self)
    }
}

impl TryFrom<&StudioTimeline> for String {
    type Error = serde_json::Error;

    fn try_from(timeline: &StudioTimeline) -> Result<Self, Self::Error> {
        serde_json::to_string_pretty(&timeline.chapters)
    }
}

impl TryFrom<(&StudioTimeline, &StudioExportPlan)> for StudioExportArgs {
    type Error = StudioError;

    fn try_from(
        (timeline, plan): (&StudioTimeline, &StudioExportPlan),
    ) -> Result<Self, Self::Error> {
        let primary = timeline.clips.first().ok_or(StudioError::EmptyTimeline)?;
        Ok(Self::from((primary, plan)))
    }
}

impl From<(&StudioClip, &StudioExportPlan)> for StudioExportArgs {
    fn from((clip, plan): (&StudioClip, &StudioExportPlan)) -> Self {
        let start_sec = format!("{:.3}", clip.trim.start_ms as f64 / 1000.0);
        let duration_sec = format!("{:.3}", u64::from(clip.trim) as f64 / 1000.0);
        let rate = clip.rate.clamp(0.25, 4.0);
        let scale = format!(
            "scale='min({},iw)':-2:flags=lanczos",
            plan.max_width.max(320)
        );
        let vf = if (rate - 1.0).abs() > 0.001 {
            format!("setpts=PTS/{rate:.3},{scale}")
        } else {
            scale
        };
        let mut args = vec![
            "-y".to_string(),
            "-ss".to_string(),
            start_sec,
            "-t".to_string(),
            duration_sec,
            "-i".to_string(),
            clip.source_path.to_string_lossy().into_owned(),
            "-vf".to_string(),
            vf,
        ];
        match plan.format {
            StudioExportFormat::WebMp4 => {
                args.extend([
                    "-c:v".to_string(),
                    "libx264".to_string(),
                    "-pix_fmt".to_string(),
                    "yuv420p".to_string(),
                    "-crf".to_string(),
                    plan.crf.clamp(14, 34).to_string(),
                    "-an".to_string(),
                ]);
                if let Some(gop) = plan.keyframe_interval_frames {
                    let gop = gop.clamp(1, 120).to_string();
                    args.extend([
                        "-g".to_string(),
                        gop.clone(),
                        "-keyint_min".to_string(),
                        gop,
                        "-sc_threshold".to_string(),
                        "0".to_string(),
                    ]);
                }
                if plan.faststart {
                    args.extend(["-movflags".to_string(), "+faststart".to_string()]);
                }
            }
            StudioExportFormat::WebM => {
                args.extend([
                    "-c:v".to_string(),
                    "libvpx-vp9".to_string(),
                    "-crf".to_string(),
                    plan.crf.clamp(18, 42).to_string(),
                    "-b:v".to_string(),
                    "0".to_string(),
                    "-an".to_string(),
                ]);
            }
            StudioExportFormat::Gif => {
                args.extend(["-r".to_string(), "12".to_string()]);
            }
            StudioExportFormat::PosterJpg => {
                args.extend([
                    "-vframes".to_string(),
                    "1".to_string(),
                    "-q:v".to_string(),
                    "2".to_string(),
                ]);
            }
            StudioExportFormat::PosterWebp => {
                args.extend([
                    "-vframes".to_string(),
                    "1".to_string(),
                    "-c:v".to_string(),
                    "libwebp".to_string(),
                    "-quality".to_string(),
                    "82".to_string(),
                ]);
            }
        }
        args.push(plan.output_path.to_string_lossy().into_owned());
        Self(args)
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct StudioProject(pub StudioTimeline);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct StudioTrimRequest {
    pub project: Entity,
    pub clip_id: String,
    pub trim: TrimRange,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct StudioSpeedRequest {
    pub project: Entity,
    pub clip_id: String,
    pub rate: f32,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct StudioAddChapterRequest {
    pub project: Entity,
    pub title: String,
    pub start_ms: u64,
}

pub struct StudioTimelinePlugin;

impl Plugin for StudioTimelinePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StudioTrimRequest>()
            .add_message::<StudioSpeedRequest>()
            .add_message::<StudioAddChapterRequest>()
            .add_message::<MarkDemoChapter>()
            .add_systems(
                Update,
                (
                    apply_trims,
                    apply_speeds,
                    apply_chapters,
                    record_demo_chapters,
                )
                    .chain(),
            );
    }
}

fn apply_trims(
    mut requests: MessageReader<StudioTrimRequest>,
    mut projects: Query<&mut StudioProject>,
) {
    for request in requests.read() {
        if let Ok(mut project) = projects.get_mut(request.project)
            && let Err(error) =
                StudioApplied::try_from((&mut project.0, request.clip_id.as_str(), request.trim))
        {
            tracing::warn!("ignoring invalid studio trim: {error}");
        }
    }
}

fn apply_speeds(
    mut requests: MessageReader<StudioSpeedRequest>,
    mut projects: Query<&mut StudioProject>,
) {
    for request in requests.read() {
        if let Ok(mut project) = projects.get_mut(request.project)
            && let Err(error) =
                StudioApplied::try_from((&mut project.0, request.clip_id.as_str(), request.rate))
        {
            tracing::warn!("ignoring invalid studio speed: {error}");
        }
    }
}

fn apply_chapters(
    mut requests: MessageReader<StudioAddChapterRequest>,
    mut projects: Query<&mut StudioProject>,
) {
    for request in requests.read() {
        if let Ok(mut project) = projects.get_mut(request.project)
            && let Err(error) =
                StudioApplied::try_from((&mut project.0, request.title.clone(), request.start_ms))
        {
            tracing::warn!("ignoring invalid studio chapter: {error}");
        }
    }
}

fn record_demo_chapters(
    mut events: MessageReader<MarkDemoChapter>,
    mut tracks: Query<(&mut RecordedChapters, Option<&mut ActiveDemoStep>)>,
) {
    for event in events.read() {
        let Ok((mut recorded, active)) = tracks.get_mut(event.target) else {
            continue;
        };
        let timestamp = event.timestamp_sec.max(0.0);
        if let Some(previous) = recorded.0.last_mut()
            && previous.end_sec.is_none()
        {
            previous.end_sec = Some(timestamp.max(previous.start_sec));
        }
        let index = recorded.0.len();
        recorded.0.push(ChapterMark {
            index,
            title: event.title.clone(),
            detail: event.detail.clone(),
            start_sec: timestamp,
            end_sec: None,
        });
        if let Some(mut step) = active {
            step.0 = index;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_destructive_trim_speed_and_chapters_compute_durations_and_ffmpeg_args() {
        let mut timeline = StudioTimeline {
            title: "Use-case demo".to_string(),
            clips: vec![StudioClip {
                id: "main".to_string(),
                source_path: PathBuf::from("/tmp/raw.mp4"),
                trim: TrimRange::try_from((1_000, 21_000)).unwrap(),
                rate: 1.0,
                label: "Main capture".to_string(),
            }],
            chapters: Vec::new(),
        };
        assert_eq!(u64::from(&timeline), 20_000);
        StudioApplied::try_from((&mut timeline, "main", 2.0)).unwrap();
        assert_eq!(u64::from(&timeline), 10_000);

        StudioApplied::try_from((&mut timeline, "Verify diff".to_string(), 5_000)).unwrap();
        StudioApplied::try_from((&mut timeline, "Start prompt".to_string(), 0)).unwrap();
        assert_eq!(timeline.chapters[0].title, "Start prompt");
        assert_eq!(timeline.chapters[0].end_sec_ms(), Some(5_000));
        assert_eq!(timeline.chapters[1].title, "Verify diff");
        assert_eq!(timeline.chapters[1].end_sec_ms(), Some(10_000));

        let plan = StudioExportPlan {
            format: StudioExportFormat::WebMp4,
            output_path: PathBuf::from("/tmp/out.mp4"),
            chapters_json_path: Some(PathBuf::from("/tmp/out.chapters.json")),
            poster_path: Some(PathBuf::from("/tmp/out.webp")),
            crf: 23,
            max_width: 1440,
            faststart: true,
            keyframe_interval_frames: Some(15),
        };
        let args = StudioExportArgs::try_from((&timeline, &plan)).unwrap().0;
        assert!(args.contains(&"+faststart".to_string()));
        assert!(args.windows(2).any(|pair| pair == ["-g", "15"]));
        assert!(args.windows(2).any(|pair| pair == ["-keyint_min", "15"]));
        assert!(args.windows(2).any(|pair| pair == ["-sc_threshold", "0"]));
        assert!(args.iter().any(|arg| arg.contains("setpts=PTS/2.000")));
        assert!(
            args.iter()
                .any(|arg| arg.contains("scale='min(1440,iw)':-2"))
        );

        let webp_plan = StudioExportPlan {
            format: StudioExportFormat::PosterWebp,
            output_path: PathBuf::from("/tmp/out.webp"),
            ..plan
        };
        let webp_args = StudioExportArgs::try_from((&timeline, &webp_plan))
            .unwrap()
            .0;
        assert!(webp_args.windows(2).any(|pair| pair == ["-c:v", "libwebp"]));

        let key = StudioR2Key::from(("make-a-pr", "A1B2C3D4E5F60000", "mp4")).0;
        assert_eq!(key, "demos/make-a-pr-a1b2c3d4.mp4");
        let r2_args = StudioExportArgs::from((
            "vmux-media",
            key.as_str(),
            Path::new("/tmp/out.mp4"),
            "video/mp4",
        ))
        .0;
        assert!(
            r2_args
                .windows(2)
                .any(|pair| pair == ["--cache-control", "public, max-age=31536000, immutable"])
        );
        assert!(
            r2_args
                .windows(2)
                .any(|pair| pair == ["--content-type", "video/mp4"])
        );
    }

    #[test]
    fn ecs_studio_timeline_plugin_applies_trim_speed_and_chapter_messages() {
        let mut app = App::new();
        app.add_plugins(StudioTimelinePlugin);
        let entity = app
            .world_mut()
            .spawn(StudioProject(StudioTimeline {
                title: "Creator clip".into(),
                clips: vec![StudioClip {
                    id: "c1".into(),
                    source_path: PathBuf::from("/tmp/capture.mp4"),
                    trim: TrimRange::try_from((0, 12_000)).unwrap(),
                    rate: 1.0,
                    label: "Take 1".into(),
                }],
                chapters: Vec::new(),
            }))
            .id();
        app.world_mut()
            .resource_mut::<Messages<StudioTrimRequest>>()
            .write(StudioTrimRequest {
                project: entity,
                clip_id: "c1".into(),
                trim: TrimRange::try_from((2_000, 10_000)).unwrap(),
            });
        app.world_mut()
            .resource_mut::<Messages<StudioSpeedRequest>>()
            .write(StudioSpeedRequest {
                project: entity,
                clip_id: "c1".into(),
                rate: 1.6,
            });
        app.world_mut()
            .resource_mut::<Messages<StudioAddChapterRequest>>()
            .write(StudioAddChapterRequest {
                project: entity,
                title: "Intro".into(),
                start_ms: 0,
            });
        app.update();

        let project = app.world().get::<StudioProject>(entity).unwrap();
        assert_eq!(u64::from(&project.0), 5_000);
        assert_eq!(project.0.chapters.len(), 1);
        assert_eq!(project.0.chapters[0].end_ms, Some(5_000));
    }

    trait ChapterTestExt {
        fn end_sec_ms(&self) -> Option<u64>;
    }

    impl ChapterTestExt for StudioChapter {
        fn end_sec_ms(&self) -> Option<u64> {
            self.end_ms
        }
    }
}
