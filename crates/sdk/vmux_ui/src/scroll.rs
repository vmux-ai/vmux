use std::collections::VecDeque;
use std::future::{Future, IntoFuture, ready};
use std::pin::Pin;

use crate::transport::{HostBinding, HostEffect, HostMeasurement};
use dioxus::html::ScrollBehavior;
use dioxus::prelude::{ReadableExt, ScrollData, Signal, WritableExt, use_signal};
use vmux_api::page_location::PageLocationRequest;

#[derive(Clone, PartialEq)]
pub struct Target {
    pub target: String,
    pub revision: u64,
    pub behavior: ScrollBehavior,
}

impl Default for Target {
    fn default() -> Self {
        Self {
            target: String::new(),
            revision: 0,
            behavior: ScrollBehavior::Instant,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct SectionNavigation {
    pub active: Signal<String>,
    pub reveal: Signal<Target>,
    cursor: Signal<LocationCursor>,
}

impl From<Signal<String>> for SectionNavigation {
    fn from(active: Signal<String>) -> Self {
        Self {
            active,
            reveal: use_signal(Target::default),
            cursor: use_signal(LocationCursor::default),
        }
    }
}

pub fn use_section_navigation() -> SectionNavigation {
    SectionNavigation::from(use_signal(String::new))
}

pub struct SectionNavigated;

impl From<(SectionNavigation, String, String, bool)> for SectionNavigated {
    fn from(
        (mut navigation, target, fragment, reveal): (SectionNavigation, String, String, bool),
    ) -> Self {
        if reveal {
            navigation.active.set(target.clone());
            let mut slot = navigation.reveal.write();
            slot.target = target;
            slot.revision = slot.revision.wrapping_add(1).max(1);
            slot.behavior = ScrollBehavior::Smooth;
        } else if *navigation.active.peek() != target {
            navigation.active.set(target);
        }
        if let Ok(PublishedLocation(request)) =
            PublishedLocation::try_from((&mut *navigation.cursor.write(), fragment))
        {
            let _ = crate::hooks::send(&request);
        }
        Self
    }
}

pub struct SectionSynced(pub bool);

impl From<(SectionNavigation, &str, String)> for SectionSynced {
    fn from((mut navigation, fragment, target): (SectionNavigation, &str, String)) -> Self {
        if !ReceivedLocation::from((&mut *navigation.cursor.write(), fragment)).0 {
            return Self(false);
        }
        navigation.active.set(target.clone());
        {
            let mut reveal = navigation.reveal.write();
            reveal.target = target;
            reveal.revision = reveal.revision.wrapping_add(1).max(1);
            reveal.behavior = ScrollBehavior::Instant;
        }
        Self(true)
    }
}

impl From<SectionNavigation> for () {
    fn from(mut navigation: SectionNavigation) -> Self {
        navigation.active.set(String::new());
        navigation.reveal.set(Target::default());
        navigation.cursor.set(LocationCursor::default());
    }
}

#[derive(Clone, Default, PartialEq)]
struct LocationCursor {
    current: String,
    received: Option<String>,
    pending: VecDeque<String>,
}

struct PublishedLocation(PageLocationRequest);

impl TryFrom<(&mut LocationCursor, String)> for PublishedLocation {
    type Error = ();

    fn try_from((cursor, fragment): (&mut LocationCursor, String)) -> Result<Self, Self::Error> {
        if cursor.current == fragment {
            return Err(());
        }
        cursor.current = fragment.clone();
        cursor.pending.push_back(fragment.clone());
        while cursor.pending.len() > 64 {
            cursor.pending.pop_front();
        }
        Ok(Self(PageLocationRequest { fragment }))
    }
}

struct ReceivedLocation(bool);

impl From<(&mut LocationCursor, &str)> for ReceivedLocation {
    fn from((cursor, fragment): (&mut LocationCursor, &str)) -> Self {
        if cursor.received.as_deref() == Some(fragment) {
            return Self(false);
        }
        cursor.received = Some(fragment.to_string());
        if let Some(index) = cursor
            .pending
            .iter()
            .position(|pending| pending == fragment)
        {
            cursor.pending.drain(..=index);
            return Self(false);
        }
        if cursor.current == fragment {
            return Self(false);
        }
        cursor.pending.clear();
        cursor.current = fragment.to_string();
        Self(true)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollPreload {
    pub viewports: i32,
    pub minimum: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreloadThreshold(pub f64);

impl From<(ScrollPreload, f64)> for PreloadThreshold {
    fn from((preload, viewport_size): (ScrollPreload, f64)) -> Self {
        let viewport = if viewport_size.is_finite() && viewport_size > 0.0 {
            viewport_size
        } else {
            0.0
        };
        Self(
            (viewport * f64::from(preload.viewports.max(0))).max(f64::from(preload.minimum.max(0))),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreloadDecision(pub bool);

impl From<(ScrollPreload, f64, f64, f64, bool, bool)> for PreloadDecision {
    fn from(
        (preload, scroll_offset, viewport_size, total_size, has_more, is_loading): (
            ScrollPreload,
            f64,
            f64,
            f64,
            bool,
            bool,
        ),
    ) -> Self {
        if !has_more || is_loading || !total_size.is_finite() || total_size <= 0.0 {
            return Self(false);
        }
        let offset = if scroll_offset.is_finite() && scroll_offset > 0.0 {
            scroll_offset
        } else {
            0.0
        };
        let viewport = if viewport_size.is_finite() && viewport_size > 0.0 {
            viewport_size
        } else {
            0.0
        };
        let remaining = (total_size - offset - viewport).max(0.0);
        Self(remaining <= PreloadThreshold::from((preload, viewport)).0)
    }
}

impl From<(ScrollPreload, f64, f64, bool, bool)> for PreloadDecision {
    fn from(
        (preload, scroll_offset, viewport_size, has_more, is_loading): (
            ScrollPreload,
            f64,
            f64,
            bool,
            bool,
        ),
    ) -> Self {
        if !has_more || is_loading {
            return Self(false);
        }
        let offset = if scroll_offset.is_finite() && scroll_offset > 0.0 {
            scroll_offset
        } else {
            0.0
        };
        Self(offset <= PreloadThreshold::from((preload, viewport_size)).0)
    }
}

impl From<(ScrollPreload, &ScrollData)> for PreloadDecision {
    fn from((preload, event): (ScrollPreload, &ScrollData)) -> Self {
        let remaining = event
            .scroll_height()
            .saturating_sub(event.scroll_top() as i32)
            .saturating_sub(event.client_height());
        let distance = event
            .client_height()
            .saturating_mul(preload.viewports)
            .max(preload.minimum);
        Self(remaining <= distance)
    }
}

impl ScrollPreload {
    pub const LIST: Self = Self {
        viewports: 4,
        minimum: 960,
    };
    pub const DOCUMENT: Self = Self {
        viewports: 16,
        minimum: 4800,
    };
    pub const HISTORY: Self = Self {
        viewports: 3,
        minimum: 1200,
    };
}

pub struct ScrollIntoView<'a>(pub &'a str);

impl IntoFuture for ScrollIntoView<'_> {
    type Output = Option<u32>;
    type IntoFuture = Pin<Box<dyn Future<Output = Option<u32>>>>;

    fn into_future(self) -> Self::IntoFuture {
        HostBinding::try_from(())
            .ok()
            .and_then(|binding| {
                binding.0.measure.as_ref().map(|handler| {
                    handler(HostMeasurement::SectionAtTop {
                        container: self.0.to_string(),
                    })
                })
            })
            .unwrap_or_else(|| Box::pin(ready(None)))
    }
}

pub struct ScrolledIntoView;

impl From<(ScrollIntoView<'_>, f64)> for ScrolledIntoView {
    fn from((target, top): (ScrollIntoView<'_>, f64)) -> Self {
        let _ = bool::from(HostEffect::ScrollToSmooth {
            element: target.0.to_string(),
            top: top.max(0.0),
        });
        Self
    }
}

pub struct StickySections(&'static str);

impl Default for StickySections {
    fn default() -> Self {
        Self(include_str!("sticky_sections.js"))
    }
}

impl From<StickySections> for HostEffect {
    fn from(sections: StickySections) -> Self {
        Self::RunScript {
            script: sections.0.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    struct StickyProbe;

    impl StickyProbe {
        fn run() {
            let mut child = Command::new("node")
                .args(["-e", include_str!("sticky_sections_test.js")])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("Node is required for sticky header behavior tests");
            child
                .stdin
                .take()
                .unwrap()
                .write_all(StickySections::default().0.as_bytes())
                .unwrap();
            let result = child.wait_with_output().unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }

    #[test]
    fn sticky_headers_follow_section_boundaries_and_release_detached_observers() {
        StickyProbe::run();
    }

    #[test]
    fn local_scroll_updates_do_not_replay_as_navigation_when_the_host_echoes_them() {
        let mut cursor = LocationCursor::default();
        assert!(!ReceivedLocation::from((&mut cursor, "")).0);
        assert!(PublishedLocation::try_from((&mut cursor, "L10".to_string())).is_ok());
        assert!(PublishedLocation::try_from((&mut cursor, "L20".to_string())).is_ok());
        assert!(!ReceivedLocation::from((&mut cursor, "L10")).0);
        assert!(!ReceivedLocation::from((&mut cursor, "L20")).0);
        assert!(ReceivedLocation::from((&mut cursor, "L10")).0);
        assert!(!ReceivedLocation::from((&mut cursor, "L10")).0);
    }

    #[test]
    fn coalesced_location_updates_acknowledge_the_earlier_scroll_sections() {
        let mut cursor = LocationCursor::default();
        assert!(PublishedLocation::try_from((&mut cursor, "L10".to_string())).is_ok());
        assert!(PublishedLocation::try_from((&mut cursor, "L20".to_string())).is_ok());
        assert!(!ReceivedLocation::from((&mut cursor, "L20")).0);
        assert!(ReceivedLocation::from((&mut cursor, "L10")).0);
        assert!(PublishedLocation::try_from((&mut cursor, "L10".to_string())).is_err());
    }
}
