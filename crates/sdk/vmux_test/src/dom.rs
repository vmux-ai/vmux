use std::error::Error;
use std::fmt;

use bevy_app::{App, Plugin, PostUpdate, PreUpdate};
use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::{Changed, Component, Entity, IntoScheduleConfigs, Query, Resource};
use rkyv::{Archive, Deserialize, Serialize};

pub use selector::{DomAttr, DomCount, DomSelection, DomText};
pub use steps::{
    DomAttrAssertion, DomClick, DomExistsAssertion, DomMissingAssertion, DomPressKey,
    DomTextAssertion, DomTypeText, DomWait,
};

mod html;
mod selector;
mod steps;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TestDomDriverPlugin;

#[derive(Resource)]
struct DomDriverRegistered;

impl Plugin for TestDomDriverPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<DomDriverRegistered>() {
            return;
        }
        app.insert_resource(DomDriverRegistered)
            .add_message::<DomClickRequest>()
            .add_message::<DomTypeTextRequest>()
            .add_message::<DomPressKeyRequest>()
            .add_systems(PreUpdate, sync_snapshots)
            .add_systems(
                PostUpdate,
                (
                    record_clicks,
                    record_type_text,
                    record_press_key,
                    sync_snapshots,
                )
                    .chain(),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
#[require(DomInteractionLog)]
pub struct DomSnapshot {
    pub html: String,
    pub nodes: Vec<DomNode>,
    pub parsed_html: String,
}

#[derive(Archive, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DomNode {
    pub tag: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attributes: Vec<(String, String)>,
    pub text: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct DomInteractionLog {
    pub clicks: Vec<String>,
    pub typed: Vec<(String, String)>,
    pub keys: Vec<String>,
    pub focused_selector: Option<String>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DomClickRequest {
    pub page: Entity,
    pub selector: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DomTypeTextRequest {
    pub page: Entity,
    pub selector: String,
    pub text: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DomPressKeyRequest {
    pub page: Entity,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomError {
    MissingSnapshot {
        page: Entity,
    },
    InvalidSelector {
        selector: String,
        reason: String,
    },
    ElementNotFound {
        selector: String,
    },
    UnexpectedElementFound {
        selector: String,
        count: usize,
    },
    TextMismatch {
        selector: String,
        expected: String,
        actual: String,
    },
    AttrMissing {
        selector: String,
        attr: String,
    },
    AttrMismatch {
        selector: String,
        attr: String,
        expected: String,
        actual: String,
    },
    WaitTimedOut {
        page: Entity,
        max_ticks: usize,
    },
}

impl fmt::Display for DomError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSnapshot { page } => {
                write!(formatter, "page {page:?} does not have a DomSnapshot")
            }
            Self::InvalidSelector { selector, reason } => {
                write!(formatter, "invalid DOM selector `{selector}`: {reason}")
            }
            Self::ElementNotFound { selector } => {
                write!(formatter, "no DOM element matched selector `{selector}`")
            }
            Self::UnexpectedElementFound { selector, count } => write!(
                formatter,
                "expected no DOM element for `{selector}`, found {count}"
            ),
            Self::TextMismatch {
                selector,
                expected,
                actual,
            } => write!(
                formatter,
                "DOM text mismatch for `{selector}`: expected {expected:?}, got {actual:?}"
            ),
            Self::AttrMissing { selector, attr } => {
                write!(
                    formatter,
                    "DOM element `{selector}` is missing attribute `{attr}`"
                )
            }
            Self::AttrMismatch {
                selector,
                attr,
                expected,
                actual,
            } => write!(
                formatter,
                "DOM attribute `{attr}` mismatch for `{selector}`: expected {expected:?}, got {actual:?}"
            ),
            Self::WaitTimedOut { page, max_ticks } => write!(
                formatter,
                "DOM condition on page {page:?} not satisfied within {max_ticks} ticks"
            ),
        }
    }
}

impl Error for DomError {}

fn sync_snapshots(mut snapshots: Query<&mut DomSnapshot, Changed<DomSnapshot>>) {
    for mut snapshot in &mut snapshots {
        if snapshot.html != snapshot.parsed_html {
            let parsed = DomSnapshot::from(snapshot.html.as_str());
            snapshot.nodes = parsed.nodes;
            snapshot.parsed_html = parsed.parsed_html;
        }
    }
}

fn record_clicks(
    mut reader: MessageReader<DomClickRequest>,
    mut logs: Query<&mut DomInteractionLog>,
) {
    for request in reader.read() {
        if let Ok(mut log) = logs.get_mut(request.page) {
            log.clicks.push(request.selector.clone());
            log.focused_selector = Some(request.selector.clone());
        }
    }
}

fn record_type_text(
    mut reader: MessageReader<DomTypeTextRequest>,
    mut logs: Query<&mut DomInteractionLog>,
) {
    for request in reader.read() {
        if let Ok(mut log) = logs.get_mut(request.page) {
            log.typed
                .push((request.selector.clone(), request.text.clone()));
            log.focused_selector = Some(request.selector.clone());
        }
    }
}

fn record_press_key(
    mut reader: MessageReader<DomPressKeyRequest>,
    mut logs: Query<&mut DomInteractionLog>,
) {
    for request in reader.read() {
        if let Ok(mut log) = logs.get_mut(request.page) {
            log.keys.push(request.key.clone());
        }
    }
}
