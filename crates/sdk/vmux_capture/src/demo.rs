use std::error::Error;
use std::fmt;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChapterMark {
    pub index: usize,
    pub title: String,
    pub detail: String,
    pub start_sec: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_sec: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChapterTrack {
    pub title: String,
    pub chapters: Vec<ChapterMark>,
}

impl TryFrom<&str> for ChapterTrack {
    type Error = serde_json::Error;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        serde_json::from_str(raw)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChaptersJson(pub String);

impl TryFrom<&ChapterTrack> for ChaptersJson {
    type Error = serde_json::Error;

    fn try_from(track: &ChapterTrack) -> Result<Self, Self::Error> {
        serde_json::to_string_pretty(track).map(Self)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WebVtt<'a> {
    pub track: &'a ChapterTrack,
    pub total_duration_sec: Option<f64>,
}

impl fmt::Display for WebVtt<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("WEBVTT\n")?;
        for (idx, chapter) in self.track.chapters.iter().enumerate() {
            let start = chapter.start_sec.max(0.0);
            let fallback_end = self
                .track
                .chapters
                .get(idx + 1)
                .map(|next| next.start_sec)
                .or(self.total_duration_sec)
                .unwrap_or(start + 5.0);
            let end = chapter.end_sec.unwrap_or(fallback_end).max(start + 0.1);
            let start_ms = (start * 1000.0).round() as u64;
            let end_ms = (end * 1000.0).round() as u64;
            writeln!(formatter)?;
            writeln!(formatter, "{}", idx + 1)?;
            writeln!(
                formatter,
                "{:02}:{:02}:{:02}.{:03} --> {:02}:{:02}:{:02}.{:03}",
                start_ms / 3_600_000,
                (start_ms % 3_600_000) / 60_000,
                (start_ms % 60_000) / 1_000,
                start_ms % 1_000,
                end_ms / 3_600_000,
                (end_ms % 3_600_000) / 60_000,
                (end_ms % 60_000) / 1_000,
                end_ms % 1_000,
            )?;
            if chapter.detail.is_empty() {
                writeln!(formatter, "{}", chapter.title)?;
            } else {
                writeln!(formatter, "{}\n{}", chapter.title, chapter.detail)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoAssertion {
    #[serde(default)]
    pub require_tool: Option<String>,
    #[serde(default)]
    pub require_route: Option<String>,
    #[serde(default)]
    pub require_text: Option<String>,
    #[serde(default)]
    pub forbid_errors: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DemoStepOutcome {
    pub invoked_tools: Vec<String>,
    pub active_route: String,
    pub visible_text: String,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DemoAssertionError {
    UnexpectedErrors(Vec<String>),
    MissingTool(String),
    RouteMismatch { expected: String, actual: String },
    MissingVisibleText(String),
}

impl fmt::Display for DemoAssertionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedErrors(errors) => {
                write!(
                    formatter,
                    "expected zero errors, observed: {}",
                    errors.join("; ")
                )
            }
            Self::MissingTool(tool) => write!(formatter, "expected tool '{tool}' to be invoked"),
            Self::RouteMismatch { expected, actual } => {
                write!(
                    formatter,
                    "expected active route '{expected}', found '{actual}'"
                )
            }
            Self::MissingVisibleText(text) => {
                write!(formatter, "expected visible text to contain '{text}'")
            }
        }
    }
}

impl Error for DemoAssertionError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DemoAssertionPassed;

impl TryFrom<(&DemoAssertion, &DemoStepOutcome)> for DemoAssertionPassed {
    type Error = DemoAssertionError;

    fn try_from(
        (assertion, outcome): (&DemoAssertion, &DemoStepOutcome),
    ) -> Result<Self, Self::Error> {
        if assertion.forbid_errors && !outcome.errors.is_empty() {
            return Err(DemoAssertionError::UnexpectedErrors(outcome.errors.clone()));
        }
        if let Some(tool) = assertion.require_tool.as_deref()
            && !outcome.invoked_tools.iter().any(|item| item == tool)
        {
            return Err(DemoAssertionError::MissingTool(tool.to_string()));
        }
        if let Some(route) = assertion.require_route.as_deref()
            && outcome.active_route != route
        {
            return Err(DemoAssertionError::RouteMismatch {
                expected: route.to_string(),
                actual: outcome.active_route.clone(),
            });
        }
        if let Some(text) = assertion.require_text.as_deref()
            && !outcome.visible_text.contains(text)
        {
            return Err(DemoAssertionError::MissingVisibleText(text.to_string()));
        }
        Ok(Self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoStep {
    pub caption: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub assertions: Vec<DemoAssertion>,
    #[serde(default)]
    pub capture_screenshot: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoScenario {
    pub id: String,
    pub category: String,
    pub title: String,
    pub steps: Vec<DemoStep>,
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct RecordedChapters(pub Vec<ChapterMark>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveDemoStep(pub usize);

#[derive(Message, Clone, Debug, PartialEq)]
pub struct MarkDemoChapter {
    pub target: Entity,
    pub title: String,
    pub detail: String,
    pub timestamp_sec: f64,
}

pub struct DemoChapterPlugin;

impl Plugin for DemoChapterPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<MarkDemoChapter>()
            .add_systems(Update, record_chapters);
    }
}

fn record_chapters(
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
    fn chapters_json_roundtrip_and_webvtt_formatting() {
        let track = ChapterTrack {
            title: "Ship a PR".to_string(),
            chapters: vec![
                ChapterMark {
                    index: 0,
                    title: "Reproduce live".to_string(),
                    detail: "Open app in Chromium".to_string(),
                    start_sec: 0.0,
                    end_sec: Some(5.5),
                },
                ChapterMark {
                    index: 1,
                    title: "Run cargo test".to_string(),
                    detail: "Approve tool call".to_string(),
                    start_sec: 5.5,
                    end_sec: None,
                },
            ],
        };
        let json = ChaptersJson::try_from(&track)
            .expect("serialize chapters")
            .0;
        let parsed = ChapterTrack::try_from(json.as_str()).expect("deserialize chapters");
        assert_eq!(parsed, track);

        let vtt = WebVtt {
            track: &track,
            total_duration_sec: Some(12.25),
        }
        .to_string();
        assert!(vtt.starts_with("WEBVTT\n"));
        assert!(
            vtt.contains("00:00:00.000 --> 00:00:05.500\nReproduce live\nOpen app in Chromium")
        );
        assert!(vtt.contains("00:00:05.500 --> 00:00:12.250\nRun cargo test\nApprove tool call"));
    }

    #[test]
    fn assertions_verify_tools_routes_text_and_reject_errors() {
        let assertion = DemoAssertion {
            require_tool: Some("patch_knowledge".to_string()),
            require_route: Some("vmux://knowledge/".to_string()),
            require_text: Some("Shortlist".to_string()),
            forbid_errors: true,
        };
        let mut outcome = DemoStepOutcome {
            invoked_tools: vec!["browser_read_page".into(), "patch_knowledge".into()],
            active_route: "vmux://knowledge/".into(),
            visible_text: "# Laptop Shortlist".into(),
            errors: Vec::new(),
        };
        assert_eq!(
            DemoAssertionPassed::try_from((&assertion, &outcome)),
            Ok(DemoAssertionPassed)
        );

        outcome.errors.push("timeout".into());
        assert!(DemoAssertionPassed::try_from((&assertion, &outcome)).is_err());
    }

    #[test]
    fn ecs_chapter_plugin_records_marks_and_closes_previous_chapter() {
        let mut app = App::new();
        app.add_plugins(DemoChapterPlugin);
        let run = app
            .world_mut()
            .spawn((RecordedChapters::default(), ActiveDemoStep::default()))
            .id();
        app.world_mut()
            .resource_mut::<Messages<MarkDemoChapter>>()
            .write_batch([
                MarkDemoChapter {
                    target: run,
                    title: "Step 1".into(),
                    detail: "Open browser".into(),
                    timestamp_sec: 0.0,
                },
                MarkDemoChapter {
                    target: run,
                    title: "Step 2".into(),
                    detail: "Save note".into(),
                    timestamp_sec: 6.25,
                },
            ]);
        app.update();
        let chapters = app.world().get::<RecordedChapters>(run).unwrap();
        let active = app.world().get::<ActiveDemoStep>(run).unwrap();
        assert_eq!(active.0, 1);
        assert_eq!(chapters.0.len(), 2);
        assert_eq!(chapters.0[0].end_sec, Some(6.25));
        assert_eq!(chapters.0[1].start_sec, 6.25);
        assert_eq!(chapters.0[1].end_sec, None);
    }
}
