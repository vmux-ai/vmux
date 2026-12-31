use std::error::Error;
use std::fmt;
use std::num::ParseIntError;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeKind {
    Tab,
    Pane,
    Split,
    Stack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub NodeKind, pub u64);

impl fmt::Display for NodeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = match self.0 {
            NodeKind::Tab => "tab",
            NodeKind::Pane => "pane",
            NodeKind::Split => "split",
            NodeKind::Stack => "stack",
        };
        write!(formatter, "{prefix}:{}", self.1)
    }
}

impl From<NodeId> for String {
    fn from(id: NodeId) -> Self {
        id.to_string()
    }
}

impl FromStr for NodeId {
    type Err = LayoutIdParseError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::try_from(input)
    }
}

impl TryFrom<&str> for NodeId {
    type Error = LayoutIdParseError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let (prefix, rest) =
            input
                .split_once(':')
                .ok_or_else(|| LayoutIdParseError::MissingSeparator {
                    input: input.to_string(),
                })?;
        let kind = match prefix {
            "tab" => NodeKind::Tab,
            "pane" => NodeKind::Pane,
            "split" => NodeKind::Split,
            "stack" => NodeKind::Stack,
            _ => {
                return Err(LayoutIdParseError::UnknownPrefix {
                    input: input.to_string(),
                    prefix: prefix.to_string(),
                });
            }
        };
        let value = rest
            .parse()
            .map_err(|source| LayoutIdParseError::InvalidValue {
                input: input.to_string(),
                source,
            })?;
        Ok(Self(kind, value))
    }
}

#[derive(Debug)]
pub enum LayoutIdParseError {
    MissingSeparator {
        input: String,
    },
    UnknownPrefix {
        input: String,
        prefix: String,
    },
    InvalidValue {
        input: String,
        source: ParseIntError,
    },
}

impl fmt::Display for LayoutIdParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSeparator { input } => {
                write!(formatter, "id missing ':' separator: {input:?}")
            }
            Self::UnknownPrefix { input, prefix } => {
                write!(formatter, "unknown id prefix {prefix:?} in {input:?}")
            }
            Self::InvalidValue { input, source } => {
                write!(formatter, "id value not u64 in {input:?}: {source}")
            }
        }
    }
}

impl Error for LayoutIdParseError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidValue { source, .. } => Some(source),
            Self::MissingSeparator { .. } | Self::UnknownPrefix { .. } => None,
        }
    }
}

#[vmux_api::contract(Copy, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SplitDirection {
    Row,
    Column,
}

#[vmux_api::contract(Default, Eq)]
pub struct Focus {
    #[serde(default)]
    pub tab: Option<String>,
    #[serde(default)]
    pub pane: Option<String>,
    #[serde(default)]
    pub stack: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct Stack {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub is_loading: bool,
    #[serde(default)]
    pub icon: crate::PageIcon,
    #[serde(default)]
    pub is_self: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process_id: Option<String>,
}

#[vmux_api::contract(recursive)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LayoutNode {
    Split {
        #[serde(default)]
        id: Option<String>,
        direction: SplitDirection,
        #[serde(default)]
        flex_weights: Vec<f32>,
        children: Vec<LayoutNode>,
    },
    Pane {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        is_zoomed: bool,
        #[serde(default)]
        stacks: Vec<Stack>,
    },
}

#[vmux_api::contract]
pub struct Tab {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub is_active: bool,
    pub root: LayoutNode,
}

#[vmux_api::contract]
pub struct LayoutSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
    pub tabs: Vec<Tab>,
    pub focused: Focus,
}

#[vmux_api::contract(Default)]
pub struct OverlaySurfaceState {
    pub id: String,
    pub open: bool,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub layer: u32,
    pub blocking: bool,
    pub dismiss_on_outside: bool,
}

#[vmux_api::ui_state(Default)]
pub struct OverlaysUiState {
    pub overlays: Vec<OverlaySurfaceState>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct OverlayDismissRequest {
    pub id: String,
}

#[vmux_api::contract(Copy, Default, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SidePanelEdgeContract {
    #[default]
    Left,
    Right,
    Bottom,
}

#[vmux_api::contract(Copy, Default, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SidePanelModeContract {
    #[default]
    Docked,
    Overlay,
}

#[vmux_api::ui_state(Default)]
pub struct SidePanelUiState {
    pub open: bool,
    pub size: f32,
    pub min: f32,
    pub max: f32,
    pub edge: SidePanelEdgeContract,
    pub mode: SidePanelModeContract,
}

#[vmux_api::ui_event]
pub struct SidePanelToggleRequest;

#[vmux_api::ui_event(Default)]
pub struct SidePanelResizeRequest {
    pub size: f32,
}

#[vmux_api::contract(Default)]
pub struct TabBoundary {
    pub effective_dir: String,
    pub project_dir: String,
    pub source: String,
    pub repository: String,
    pub is_git_repo: bool,
    pub is_worktree: bool,
    pub branch: String,
    pub base_ref: String,
    pub uncommitted: u32,
    pub ahead: u32,
    pub changed_files: u32,
    pub insertions: u32,
    pub deletions: u32,
    pub pane_count: u32,
}

#[vmux_api::contract(Default)]
pub struct TabBoundaryState {
    pub boundary: Option<TabBoundary>,
    pub projects: Vec<crate::ProjectRow>,
    #[serde(default)]
    pub branches: Vec<WorkspaceBranch>,
}

#[vmux_api::contract(Default, Eq)]
pub struct WorkspaceBranch {
    pub branch: String,
    pub checkout: String,
    pub label: String,
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    #[test]
    fn parse_id_round_trips_each_kind() {
        for (kind, value) in [
            (NodeKind::Tab, 1_u64),
            (NodeKind::Pane, 42),
            (NodeKind::Split, 17),
            (NodeKind::Stack, 9999),
        ] {
            let formatted = String::from(NodeId(kind, value));
            let NodeId(parsed_kind, parsed_value) = NodeId::try_from(formatted.as_str()).unwrap();
            assert_eq!(parsed_kind, kind);
            assert_eq!(parsed_value, value);
        }
    }

    #[test]
    fn parse_id_rejects_missing_separator() {
        assert!(matches!(
            NodeId::try_from("pane42"),
            Err(LayoutIdParseError::MissingSeparator { .. })
        ));
    }

    #[test]
    fn parse_id_rejects_unknown_prefix() {
        assert!(matches!(
            NodeId::try_from("window:1"),
            Err(LayoutIdParseError::UnknownPrefix { .. })
        ));
    }

    #[test]
    fn parse_id_rejects_non_numeric_value() {
        assert!(matches!(
            NodeId::try_from("pane:abc"),
            Err(LayoutIdParseError::InvalidValue { .. })
        ));
    }

    #[test]
    fn layout_snapshot_json_round_trip_minimal() {
        let snapshot = LayoutSnapshot {
            space_id: Some("work".into()),
            tabs: vec![Tab {
                id: Some("tab:1".into()),
                name: "Work".into(),
                is_active: true,
                root: LayoutNode::Pane {
                    id: Some("pane:2".into()),
                    is_zoomed: false,
                    stacks: vec![],
                },
            }],
            focused: Focus {
                tab: Some("tab:1".into()),
                pane: Some("pane:2".into()),
                stack: None,
            },
        };
        let json = serde_json::to_string(&snapshot).unwrap();
        let parsed: LayoutSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, snapshot);
    }

    #[test]
    fn layout_node_json_discriminator_uses_kind_field() {
        let pane = LayoutNode::Pane {
            id: Some("pane:7".into()),
            is_zoomed: true,
            stacks: vec![],
        };
        let json = serde_json::to_value(&pane).unwrap();
        assert_eq!(json["kind"], "pane");
        assert_eq!(json["id"], "pane:7");
        assert_eq!(json["is_zoomed"], true);
    }

    #[test]
    fn split_serializes_with_snake_case_direction() {
        let split = LayoutNode::Split {
            id: None,
            direction: SplitDirection::Column,
            flex_weights: vec![1.0, 2.0],
            children: vec![],
        };
        let json = serde_json::to_value(&split).unwrap();
        assert_eq!(json["kind"], "split");
        assert_eq!(json["direction"], "column");
    }

    #[test]
    fn rkyv_round_trip_preserves_tree() {
        let snapshot = LayoutSnapshot {
            space_id: None,
            tabs: vec![Tab {
                id: Some("tab:1".into()),
                name: "S".into(),
                is_active: true,
                root: LayoutNode::Split {
                    id: Some("split:5".into()),
                    direction: SplitDirection::Row,
                    flex_weights: vec![1.0, 1.0],
                    children: vec![
                        LayoutNode::Pane {
                            id: Some("pane:10".into()),
                            is_zoomed: false,
                            stacks: vec![Stack {
                                id: Some("stack:12".into()),
                                title: "T".into(),
                                url: "https://x".into(),
                                kind: "browser".into(),
                                is_loading: false,
                                icon: crate::PageIcon::None,
                                is_self: false,
                                process_id: None,
                            }],
                        },
                        LayoutNode::Pane {
                            id: Some("pane:11".into()),
                            is_zoomed: false,
                            stacks: vec![],
                        },
                    ],
                },
            }],
            focused: Focus::default(),
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&snapshot).unwrap();
        let recovered: LayoutSnapshot =
            rkyv::from_bytes::<LayoutSnapshot, rancor::Error>(&bytes).unwrap();
        assert_eq!(recovered, snapshot);
    }

    #[test]
    fn overlay_and_side_panel_contracts_round_trip() {
        let overlays = OverlaysUiState {
            overlays: vec![OverlaySurfaceState {
                id: "palette".into(),
                open: true,
                x: 120.0,
                y: 48.0,
                width: 480.0,
                height: 260.0,
                layer: 3,
                blocking: true,
                dismiss_on_outside: true,
            }],
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&overlays).unwrap();
        let decoded = rkyv::from_bytes::<OverlaysUiState, rancor::Error>(&bytes).unwrap();
        assert_eq!(decoded, overlays);

        let panel = SidePanelUiState {
            open: true,
            size: 320.0,
            min: 180.0,
            max: 520.0,
            edge: SidePanelEdgeContract::Right,
            mode: SidePanelModeContract::Overlay,
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&panel).unwrap();
        let decoded = rkyv::from_bytes::<SidePanelUiState, rancor::Error>(&bytes).unwrap();
        assert_eq!(decoded, panel);
    }
}
