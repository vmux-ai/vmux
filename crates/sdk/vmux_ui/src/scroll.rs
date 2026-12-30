use std::collections::VecDeque;
use std::future::ready;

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

impl SectionNavigation {
    pub fn use_state() -> Self {
        Self::from(use_signal(String::new))
    }

    pub fn select(mut self, target: String, fragment: String) {
        self.active.set(target.clone());
        {
            let mut reveal = self.reveal.write();
            reveal.target = target;
            reveal.revision = reveal.revision.wrapping_add(1).max(1);
            reveal.behavior = ScrollBehavior::Smooth;
        }
        if let Ok(PublishedLocation(request)) =
            PublishedLocation::try_from((&mut *self.cursor.write(), fragment))
        {
            let _ = crate::hooks::send(&request);
        }
    }

    pub fn follow(mut self, target: String, fragment: String) {
        if *self.active.peek() != target {
            self.active.set(target);
        }
        if let Ok(PublishedLocation(request)) =
            PublishedLocation::try_from((&mut *self.cursor.write(), fragment))
        {
            let _ = crate::hooks::send(&request);
        }
    }

    pub fn receive(mut self, fragment: &str, target: String) -> bool {
        if !ReceivedLocation::from((&mut *self.cursor.write(), fragment)).0 {
            return false;
        }
        self.active.set(target.clone());
        {
            let mut reveal = self.reveal.write();
            reveal.target = target;
            reveal.revision = reveal.revision.wrapping_add(1).max(1);
            reveal.behavior = ScrollBehavior::Instant;
        }
        true
    }

    pub fn reset(mut self) {
        self.active.set(String::new());
        self.reveal.set(Target::default());
        self.cursor.set(LocationCursor::default());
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

    pub fn reached_start(self, event: &ScrollData) -> bool {
        let distance = event
            .client_height()
            .saturating_mul(self.viewports)
            .max(self.minimum);
        event.scroll_top() <= f64::from(distance)
    }
}

pub struct ScrollIntoView<'a>(&'a str);

impl<'a> ScrollIntoView<'a> {
    pub async fn section_at_top(container: &'a str) -> Option<u32> {
        let target = Self(container);
        let answer = HostBinding::current()
            .and_then(|binding| {
                binding.0.measure.as_ref().map(|handler| {
                    handler(HostMeasurement::SectionAtTop {
                        container: target.0.to_string(),
                    })
                })
            })
            .unwrap_or_else(|| Box::pin(ready(None)));
        answer.await
    }

    pub fn section(container: &'a str, element: &str, behavior: ScrollBehavior) {
        let target = Self(container);
        let _ = bool::from(HostEffect::ScrollSection {
            container: target.0.to_string(),
            element: element.to_string(),
            behavior,
        });
    }

    pub fn nearest(element_id: &'a str) -> bool {
        let target = Self(element_id);
        let _ = bool::from(HostEffect::ScrollIntoView {
            element: target.0.to_string(),
        });
        true
    }

    pub fn element_to(element_id: &'a str, top: f64) {
        let target = Self(element_id);
        let _ = bool::from(HostEffect::ScrollTo {
            element: target.0.to_string(),
            top: top.max(0.0),
        });
    }

    pub fn element_to_smooth(element_id: &'a str, top: f64) {
        let target = Self(element_id);
        let _ = bool::from(HostEffect::ScrollToSmooth {
            element: target.0.to_string(),
            top: top.max(0.0),
        });
    }

    pub fn first_rendered(element_ids: &[&str]) {
        let _ = bool::from(HostEffect::RevealFirstRendered {
            elements: element_ids.iter().map(|id| (*id).to_string()).collect(),
            centered: false,
        });
    }

    pub fn first_rendered_centered(element_ids: &[&str]) {
        let _ = bool::from(HostEffect::RevealFirstRendered {
            elements: element_ids.iter().map(|id| (*id).to_string()).collect(),
            centered: true,
        });
    }
}

pub struct ScrollRetention(HostBinding);

impl ScrollRetention {
    pub fn preserve_next_render() {
        if let Some(host) = HostBinding::current() {
            let retention = Self(host);
            if let Some(handler) = &retention.0.0.effect {
                handler(HostEffect::PreserveScroll);
            }
        }
    }
}

pub struct StickySections(&'static str);

impl Default for StickySections {
    fn default() -> Self {
        Self(include_str!("sticky_sections.js"))
    }
}

impl StickySections {
    pub fn install() {
        let _ = bool::from(HostEffect::RunScript {
            script: Self::default().0.to_string(),
        });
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
