use std::fmt;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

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

impl std::error::Error for StudioError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrimRange {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl TrimRange {
    pub fn new(start_ms: u64, end_ms: u64) -> Result<Self, StudioError> {
        if end_ms <= start_ms {
            return Err(StudioError::InvalidTrimRange { start_ms, end_ms });
        }
        Ok(Self { start_ms, end_ms })
    }

    pub fn duration_ms(self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    pub fn effective_duration_ms(self, rate: f32) -> u64 {
        let clamped = rate.clamp(0.25, 4.0) as f64;
        ((self.duration_ms() as f64) / clamped).round().max(1.0) as u64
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

impl StudioExportPlan {
    pub fn r2_object_key(slug: &str, sha256_hex: &str, ext: &str) -> String {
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
        format!("demos/{safe_slug}-{short_hash}.{clean_ext}")
    }

    pub fn r2_upload_args(
        bucket: &str,
        key: &str,
        local_path: &std::path::Path,
        content_type: &str,
    ) -> Vec<String> {
        vec![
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
        ]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StudioTimeline {
    pub title: String,
    pub clips: Vec<StudioClip>,
    pub chapters: Vec<StudioChapter>,
}

impl StudioTimeline {
    pub fn total_duration_ms(&self) -> u64 {
        self.clips
            .iter()
            .map(|clip| clip.trim.effective_duration_ms(clip.rate))
            .sum()
    }

    pub fn trim_clip(&mut self, clip_id: &str, trim: TrimRange) -> Result<(), StudioError> {
        let clip = self
            .clips
            .iter_mut()
            .find(|clip| clip.id == clip_id)
            .ok_or_else(|| StudioError::UnknownClip(clip_id.to_string()))?;
        clip.trim = trim;
        Ok(())
    }

    pub fn set_speed(&mut self, clip_id: &str, rate: f32) -> Result<(), StudioError> {
        if !rate.is_finite() || !(0.25..=4.0).contains(&rate) {
            return Err(StudioError::InvalidPlaybackRate(rate));
        }
        let clip = self
            .clips
            .iter_mut()
            .find(|clip| clip.id == clip_id)
            .ok_or_else(|| StudioError::UnknownClip(clip_id.to_string()))?;
        clip.rate = rate;
        Ok(())
    }

    pub fn add_chapter(
        &mut self,
        title: impl Into<String>,
        start_ms: u64,
    ) -> Result<(), StudioError> {
        let title = title.into();
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Err(StudioError::EmptyChapterTitle);
        }
        self.chapters.push(StudioChapter {
            title: trimmed.to_string(),
            start_ms,
            end_ms: None,
        });
        self.chapters.sort_by_key(|chapter| chapter.start_ms);
        let total = self.total_duration_ms();
        for idx in 0..self.chapters.len() {
            let next_start = self
                .chapters
                .get(idx + 1)
                .map(|next| next.start_ms)
                .or_else(|| (total > self.chapters[idx].start_ms).then_some(total));
            self.chapters[idx].end_ms = next_start;
        }
        Ok(())
    }

    pub fn chapters_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.chapters)
    }

    pub fn ffmpeg_export_args(&self, plan: &StudioExportPlan) -> Result<Vec<String>, StudioError> {
        let primary = self.clips.first().ok_or(StudioError::EmptyTimeline)?;
        Ok(primary.build_ffmpeg_args(plan))
    }
}

impl StudioClip {
    fn build_ffmpeg_args(&self, plan: &StudioExportPlan) -> Vec<String> {
        let start_sec = format!("{:.3}", self.trim.start_ms as f64 / 1000.0);
        let duration_sec = format!("{:.3}", self.trim.duration_ms() as f64 / 1000.0);
        let rate = self.rate.clamp(0.25, 4.0);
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
            self.source_path.to_string_lossy().into_owned(),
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
        args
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
            .add_systems(Update, (apply_trims, apply_speeds, apply_chapters).chain());
    }
}

fn apply_trims(
    mut requests: MessageReader<StudioTrimRequest>,
    mut projects: Query<&mut StudioProject>,
) {
    for request in requests.read() {
        if let Ok(mut project) = projects.get_mut(request.project)
            && let Err(error) = project.0.trim_clip(&request.clip_id, request.trim)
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
            && let Err(error) = project.0.set_speed(&request.clip_id, request.rate)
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
            && let Err(error) = project
                .0
                .add_chapter(request.title.clone(), request.start_ms)
        {
            tracing::warn!("ignoring invalid studio chapter: {error}");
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
                trim: TrimRange::new(1_000, 21_000).unwrap(),
                rate: 1.0,
                label: "Main capture".to_string(),
            }],
            chapters: Vec::new(),
        };
        assert_eq!(timeline.total_duration_ms(), 20_000);
        timeline.set_speed("main", 2.0).unwrap();
        assert_eq!(timeline.total_duration_ms(), 10_000);

        timeline.add_chapter("Verify diff", 5_000).unwrap();
        timeline.add_chapter("Start prompt", 0).unwrap();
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
        let args = timeline.ffmpeg_export_args(&plan).unwrap();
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
        let webp_args = timeline.ffmpeg_export_args(&webp_plan).unwrap();
        assert!(webp_args.windows(2).any(|pair| pair == ["-c:v", "libwebp"]));

        let key = StudioExportPlan::r2_object_key("make-a-pr", "A1B2C3D4E5F60000", "mp4");
        assert_eq!(key, "demos/make-a-pr-a1b2c3d4.mp4");
        let r2_args = StudioExportPlan::r2_upload_args(
            "vmux-media",
            &key,
            std::path::Path::new("/tmp/out.mp4"),
            "video/mp4",
        );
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
                    trim: TrimRange::new(0, 12_000).unwrap(),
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
                trim: TrimRange::new(2_000, 10_000).unwrap(),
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
        assert_eq!(project.0.total_duration_ms(), 5_000);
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
