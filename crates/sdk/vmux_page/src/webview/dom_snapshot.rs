use std::ops::AddAssign;

use serde::{Deserialize, Serialize};

pub use Digest as PageDigest;
pub use Heading as PageHeading;
pub use Reference as PageReference;

pub const NATIVE_DOM_SNAPSHOT_JS: &str = include_str!("native_dom_snapshot.js");

const CONTENT_TAGS: &[&str] = &[
    "p",
    "li",
    "blockquote",
    "pre",
    "code",
    "article",
    "main",
    "section",
    "td",
    "th",
    "dt",
    "dd",
    "figcaption",
];

const INTERACTIVE_TAGS: &[&str] = &[
    "a", "button", "input", "select", "textarea", "option", "summary", "label",
];

const LANDMARK_TAGS: &[&str] = &[
    "nav", "main", "header", "footer", "aside", "h1", "h2", "h3", "h4", "h5", "h6",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawDomNode {
    pub tag: String,
    pub text: String,
    pub value: String,
    pub attrs: Vec<(String, String)>,
    pub bounds: [i32; 4],
}

impl RawDomNode {
    pub const NAME_CAP: usize = 200;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawViewport {
    #[serde(rename = "scrollX")]
    pub scroll_x: i32,
    #[serde(rename = "scrollY")]
    pub scroll_y: i32,
    pub width: i32,
    pub height: i32,
    #[serde(rename = "pageWidth")]
    pub page_width: i32,
    #[serde(rename = "pageHeight")]
    pub page_height: i32,
}

pub struct ViewportHit<'a>(pub &'a RawViewport, pub [i32; 4]);

impl From<ViewportHit<'_>> for bool {
    fn from(ViewportHit(viewport, bbox): ViewportHit<'_>) -> Self {
        let (x, y, width, height) = (bbox[0], bbox[1], bbox[2], bbox[3]);
        x < viewport.width
            && x.saturating_add(width) > 0
            && y < viewport.height
            && y.saturating_add(height) > 0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawSnapshot {
    pub url: String,
    pub title: String,
    pub nodes: Vec<RawDomNode>,
    #[serde(default)]
    pub viewport: Option<RawViewport>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Viewport {
    #[serde(rename = "scrollX")]
    pub scroll_x: i32,
    #[serde(rename = "scrollY")]
    pub scroll_y: i32,
    pub width: i32,
    pub height: i32,
    #[serde(rename = "pageWidth")]
    pub page_width: i32,
    #[serde(rename = "pageHeight")]
    pub page_height: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SnapNode {
    #[serde(rename = "ref")]
    pub reference: u32,
    pub role: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub bbox: [i32; 4],
    #[serde(rename = "inViewport", skip_serializing_if = "std::ops::Not::not")]
    pub in_viewport: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub state: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewport: Option<Viewport>,
    pub nodes: Vec<SnapNode>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

impl Snapshot {
    pub const NODE_CAP: usize = 600;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Heading {
    pub level: u8,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reference {
    #[serde(rename = "ref")]
    pub reference: u32,
    pub label: String,
    pub href: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Digest {
    pub url: String,
    pub title: String,
    pub steps_captured: u8,
    pub coverage_pct: u8,
    pub headings: Vec<Heading>,
    pub sections: Vec<String>,
    pub references: Vec<Reference>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

impl Digest {
    pub const SECTION_CAP: usize = 200;
    pub const REFERENCE_CAP: usize = 120;
}

struct NodeAttr<'a>(&'a RawDomNode, &'a str);

impl<'a> From<NodeAttr<'a>> for Option<&'a str> {
    fn from(NodeAttr(node, key): NodeAttr<'a>) -> Self {
        node.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

struct NodeName<'a>(&'a RawDomNode);

impl From<NodeName<'_>> for String {
    fn from(NodeName(node): NodeName<'_>) -> Self {
        let candidate = ["aria-label", "alt", "title", "placeholder"]
            .into_iter()
            .find_map(|key| {
                Option::<&str>::from(NodeAttr(node, key)).filter(|value| !value.trim().is_empty())
            })
            .unwrap_or_else(|| node.text.trim());
        let name = candidate.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.chars().count() > RawDomNode::NAME_CAP {
            name.chars().take(RawDomNode::NAME_CAP).collect()
        } else {
            name
        }
    }
}

struct NodeRole<'a>(&'a RawDomNode);

impl From<NodeRole<'_>> for String {
    fn from(NodeRole(node): NodeRole<'_>) -> Self {
        if let Some(role) =
            Option::<&str>::from(NodeAttr(node, "role")).filter(|role| !role.is_empty())
        {
            return role.to_string();
        }
        let mapped = match node.tag.as_str() {
            "a" => "link",
            "button" | "summary" => "button",
            "select" => "combobox",
            "textarea" => "textbox",
            "option" => "option",
            "label" => "label",
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
            "nav" => "navigation",
            "main" => "main",
            "header" => "banner",
            "footer" => "contentinfo",
            "aside" => "complementary",
            "input" => match Option::<&str>::from(NodeAttr(node, "type"))
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("checkbox") => "checkbox",
                Some("radio") => "radio",
                Some("submit" | "button" | "reset") => "button",
                Some("range") => "slider",
                _ => "textbox",
            },
            other => other,
        };
        mapped.to_string()
    }
}

struct NodeValue<'a>(&'a RawDomNode);

impl From<NodeValue<'_>> for Option<String> {
    fn from(NodeValue(node): NodeValue<'_>) -> Self {
        let is_password = Option::<&str>::from(NodeAttr(node, "type"))
            .is_some_and(|kind| kind.eq_ignore_ascii_case("password"));
        match node.tag.as_str() {
            "input" if is_password => None,
            "input" | "textarea" | "select" => Some(node.value.clone()),
            _ => None,
        }
    }
}

struct NodeState<'a>(&'a RawDomNode);

impl From<NodeState<'_>> for Vec<String> {
    fn from(NodeState(node): NodeState<'_>) -> Self {
        let mut state = Vec::new();
        for flag in ["disabled", "required", "checked"] {
            if node.attrs.iter().any(|(k, _)| k == flag) {
                state.push(flag.to_string());
            }
        }
        if Option::<&str>::from(NodeAttr(node, "aria-expanded")) == Some("true") {
            state.push("expanded".to_string());
        }
        if Option::<&str>::from(NodeAttr(node, "aria-selected")) == Some("true") {
            state.push("selected".to_string());
        }
        state
    }
}

struct NodeInteresting<'a>(&'a RawDomNode);

impl From<NodeInteresting<'_>> for bool {
    fn from(NodeInteresting(node): NodeInteresting<'_>) -> Self {
        if node.bounds[2] <= 0 || node.bounds[3] <= 0 {
            return false;
        }
        let tag = node.tag.as_str();
        INTERACTIVE_TAGS.contains(&tag)
            || node
                .attrs
                .iter()
                .any(|(k, _)| matches!(k.as_str(), "role" | "tabindex" | "aria-label"))
            || (LANDMARK_TAGS.contains(&tag) && !node.text.trim().is_empty())
    }
}

impl AddAssign<&RawSnapshot> for Digest {
    fn add_assign(&mut self, raw: &RawSnapshot) {
        if !raw.url.trim().is_empty() {
            self.url = raw.url.clone();
        }
        if !raw.title.trim().is_empty() {
            self.title = raw.title.clone();
        }
        self.steps_captured = self.steps_captured.saturating_add(1);
        self.coverage_pct = match &raw.viewport {
            Some(viewport) => {
                let reached = viewport.scroll_y.saturating_add(viewport.height).max(0);
                let total = viewport.page_height.max(1);
                let pct = ((i64::from(reached) * 100) / i64::from(total)).clamp(0, 100) as u8;
                self.coverage_pct.max(pct)
            }
            None => 100,
        };
        for node in &raw.nodes {
            if node.bounds[2] <= 0 || node.bounds[3] <= 0 {
                continue;
            }
            let text = node.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let heading_level = match node.tag.as_str() {
                "h1" => Some(1),
                "h2" => Some(2),
                "h3" => Some(3),
                "h4" => Some(4),
                "h5" => Some(5),
                "h6" => Some(6),
                _ => None,
            };
            if let Some(level) = heading_level {
                if !text.is_empty() && !self.headings.iter().any(|item| item.text == text) {
                    self.headings.push(Heading { level, text });
                }
                continue;
            }
            if node.tag == "a"
                && let Some(href) = Option::<&str>::from(NodeAttr(node, "href"))
                    .map(str::trim)
                    .filter(|value| {
                        !value.is_empty()
                            && !value.chars().any(char::is_control)
                            && !["javascript:", "vbscript:", "data:"].iter().any(|scheme| {
                                value
                                    .get(..scheme.len())
                                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
                            })
                    })
            {
                let label = if text.is_empty() {
                    String::from(NodeName(node))
                } else {
                    text
                };
                if !label.is_empty()
                    && !self
                        .references
                        .iter()
                        .any(|item| item.href == href && item.label == label)
                {
                    if self.references.len() < Self::REFERENCE_CAP {
                        let reference = self.references.len() as u32 + 1;
                        self.references.push(Reference {
                            reference,
                            label,
                            href: href.to_owned(),
                        });
                    } else {
                        self.truncated = true;
                    }
                }
                continue;
            }
            if CONTENT_TAGS.contains(&node.tag.as_str())
                && text.len() >= 12
                && !self.sections.iter().any(|existing| existing == &text)
            {
                if self.sections.len() < Self::SECTION_CAP {
                    self.sections.push(text);
                } else {
                    self.truncated = true;
                }
            }
        }
    }
}

impl From<RawSnapshot> for Snapshot {
    fn from(raw: RawSnapshot) -> Self {
        let mut nodes = Vec::new();
        let mut truncated = raw.truncated;
        for raw_node in &raw.nodes {
            if !bool::from(NodeInteresting(raw_node)) {
                continue;
            }
            if nodes.len() >= Self::NODE_CAP {
                truncated = true;
                break;
            }
            let reference = nodes.len() as u32;
            nodes.push(SnapNode {
                reference,
                role: String::from(NodeRole(raw_node)),
                name: String::from(NodeName(raw_node)),
                value: Option::<String>::from(NodeValue(raw_node)),
                bbox: raw_node.bounds,
                in_viewport: raw
                    .viewport
                    .as_ref()
                    .is_some_and(|viewport| bool::from(ViewportHit(viewport, raw_node.bounds))),
                state: Vec::<String>::from(NodeState(raw_node)),
            });
        }
        Self {
            url: raw.url,
            title: raw.title,
            viewport: raw.viewport.map(|viewport| Viewport {
                scroll_x: viewport.scroll_x,
                scroll_y: viewport.scroll_y,
                width: viewport.width,
                height: viewport.height,
                page_width: viewport.page_width,
                page_height: viewport.page_height,
            }),
            nodes,
            truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(tag: &str, text: &str, attrs: &[(&str, &str)], bounds: [i32; 4]) -> RawDomNode {
        RawDomNode {
            tag: tag.to_string(),
            text: text.to_string(),
            value: String::new(),
            attrs: attrs
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            bounds,
        }
    }

    fn raw_vp(nodes: Vec<RawDomNode>, viewport: Option<RawViewport>) -> RawSnapshot {
        RawSnapshot {
            url: "https://example.com".to_string(),
            title: "Example".to_string(),
            nodes,
            viewport,
            truncated: false,
        }
    }

    fn raw(nodes: Vec<RawDomNode>) -> RawSnapshot {
        raw_vp(nodes, None)
    }

    #[test]
    fn viewport_passes_through_and_marks_in_viewport_by_bbox() {
        let vp = RawViewport {
            scroll_x: 0,
            scroll_y: 0,
            width: 800,
            height: 600,
            page_width: 800,
            page_height: 4000,
        };
        let on = node("button", "On", &[], [0, 10, 100, 30]);
        let off = node("button", "Off", &[], [0, 2000, 100, 30]);
        let snap = Snapshot::from(raw_vp(vec![on, off], Some(vp)));
        let on_n = snap.nodes.iter().find(|n| n.name == "On").unwrap();
        let off_n = snap.nodes.iter().find(|n| n.name == "Off").unwrap();
        assert!(on_n.in_viewport);
        assert!(!off_n.in_viewport);
        let v = snap.viewport.unwrap();
        assert_eq!(v.height, 600);
        assert_eq!(v.page_height, 4000);
    }

    #[test]
    fn no_viewport_means_nodes_default_in_viewport_false_and_field_absent() {
        let snap = Snapshot::from(raw_vp(vec![node("button", "X", &[], [0, 0, 10, 10])], None));
        assert!(snap.viewport.is_none());
        assert!(!snap.nodes[0].in_viewport);
    }

    #[test]
    fn skips_plain_container_without_role_or_text() {
        let snap = Snapshot::from(raw(vec![node("div", "", &[], [0, 0, 100, 40])]));
        assert!(snap.nodes.is_empty());
    }

    #[test]
    fn keeps_button_with_role_and_name_from_text() {
        let snap = Snapshot::from(raw(vec![node("button", "Sign in", &[], [1, 2, 80, 30])]));
        assert_eq!(snap.nodes.len(), 1);
        let n = &snap.nodes[0];
        assert_eq!(n.reference, 0);
        assert_eq!(n.role, "button");
        assert_eq!(n.name, "Sign in");
        assert_eq!(n.bbox, [1, 2, 80, 30]);
    }

    #[test]
    fn input_email_maps_to_textbox_with_placeholder_name() {
        let mut email = node(
            "input",
            "",
            &[("type", "email"), ("placeholder", "Email")],
            [0, 0, 200, 30],
        );
        email.value = "a@b.com".to_string();
        let snap = Snapshot::from(raw(vec![email]));
        let n = &snap.nodes[0];
        assert_eq!(n.role, "textbox");
        assert_eq!(n.name, "Email");
        assert_eq!(n.value.as_deref(), Some("a@b.com"));
    }

    #[test]
    fn password_input_value_is_redacted() {
        let mut pw = node("input", "", &[("type", "password")], [0, 0, 200, 30]);
        pw.value = "hunter2".to_string();
        let snap = Snapshot::from(raw(vec![pw]));
        assert_eq!(snap.nodes[0].role, "textbox");
        assert_eq!(snap.nodes[0].value, None);
    }

    #[test]
    fn aria_label_beats_inner_text() {
        let snap = Snapshot::from(raw(vec![node(
            "a",
            "click here",
            &[("aria-label", "Home")],
            [0, 0, 50, 20],
        )]));
        assert_eq!(snap.nodes[0].role, "link");
        assert_eq!(snap.nodes[0].name, "Home");
    }

    #[test]
    fn disabled_and_required_become_state_flags() {
        let snap = Snapshot::from(raw(vec![node(
            "button",
            "Go",
            &[("disabled", ""), ("required", "")],
            [0, 0, 40, 20],
        )]));
        assert!(snap.nodes[0].state.contains(&"disabled".to_string()));
        assert!(snap.nodes[0].state.contains(&"required".to_string()));
    }

    #[test]
    fn zero_area_node_is_hidden_and_skipped() {
        let snap = Snapshot::from(raw(vec![node("button", "Hidden", &[], [0, 0, 0, 0])]));
        assert!(snap.nodes.is_empty());
    }

    #[test]
    fn large_bounds_do_not_overflow_and_negative_dims_are_skipped() {
        let snap = Snapshot::from(raw(vec![
            node("main", "Tall container", &[], [0, 0, 1920, 1_500_000]),
            node("button", "Negative", &[], [0, 0, -10, -20]),
        ]));
        assert_eq!(snap.nodes.len(), 1);
        assert_eq!(snap.nodes[0].name, "Tall container");
    }

    #[test]
    fn refs_are_sequential_and_truncation_sets_flag() {
        let mut nodes = Vec::new();
        for i in 0..(Snapshot::NODE_CAP + 5) {
            nodes.push(node("button", &format!("b{i}"), &[], [0, 0, 10, 10]));
        }
        let snap = Snapshot::from(raw(nodes));
        assert_eq!(snap.nodes.len(), Snapshot::NODE_CAP);
        assert!(snap.truncated);
        assert_eq!(snap.nodes[0].reference, 0);
        assert_eq!(snap.nodes[1].reference, 1);
    }

    #[test]
    fn role_attribute_overrides_tag() {
        let snap = Snapshot::from(raw(vec![node(
            "div",
            "Menu",
            &[("role", "button")],
            [0, 0, 30, 30],
        )]));
        assert_eq!(snap.nodes[0].role, "button");
    }

    #[test]
    fn raw_snapshot_round_trips_through_json() {
        let original = raw(vec![node(
            "button",
            "Go",
            &[("role", "button")],
            [1, 2, 3, 4],
        )]);
        let json = serde_json::to_string(&original).unwrap();
        let parsed: RawSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, original);
    }

    #[test]
    fn page_digest_handles_large_bounds_and_skips_negative_dimensions() {
        let mut digest = Digest::default();
        digest += &raw(vec![
            node("h1", "Large heading", &[], [0, 0, 50_000, 50_000]),
            node("h2", "Negative heading", &[], [0, 0, -10, -10]),
            node("p", "Zero height paragraph content", &[], [0, 0, 100, 0]),
        ]);
        assert_eq!(
            digest.headings,
            vec![Heading {
                level: 1,
                text: "Large heading".to_string(),
            }]
        );
        assert!(digest.sections.is_empty());
    }

    #[test]
    fn raw_viewport_contains_handles_extreme_i32_bounds_without_overflow() {
        let viewport = RawViewport {
            scroll_x: 0,
            scroll_y: 0,
            width: 1280,
            height: 720,
            page_width: 1280,
            page_height: 720,
        };
        assert!(bool::from(ViewportHit(
            &viewport,
            [100, 100, i32::MAX, i32::MAX]
        )));
        assert!(!bool::from(ViewportHit(
            &viewport,
            [i32::MIN, i32::MIN, -10, -10]
        )));
    }
}
