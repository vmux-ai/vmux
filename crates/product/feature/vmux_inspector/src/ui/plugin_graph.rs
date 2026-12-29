use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{AdapterRole, PluginDescriptorRow};
use vmux_ui::components::badge::Badge;
use vmux_ui::hooks::send;

use crate::InspectorSelectPluginRequest;

pub(super) const NODE_W: f64 = 142.0;
pub(super) const NODE_H: f64 = 54.0;
const COL_GAP: f64 = 30.0;
const ROW_GAP: f64 = 10.0;
const CANVAS_PAD: f64 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NodeHighlight {
    Normal,
    Selected,
    Upstream,
    Downstream,
    Dimmed,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct GraphNode {
    pub(super) plugin: PluginDescriptorRow,
    pub(super) depth: usize,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) in_count: usize,
    pub(super) out_count: usize,
    pub(super) highlight: NodeHighlight,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct GraphEdge {
    pub(super) id: String,
    pub(super) path: String,
    pub(super) highlight: NodeHighlight,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PluginGraphLayout {
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) nodes: Vec<GraphNode>,
    pub(super) edges: Vec<GraphEdge>,
}

struct GraphHighlight {
    selected: Option<String>,
    upstream: HashSet<String>,
    downstream: HashSet<String>,
}

impl GraphHighlight {
    fn compute(
        selected_id: Option<&str>,
        by_id: &HashMap<&str, &PluginDescriptorRow>,
        dependents: &HashMap<&str, Vec<&str>>,
    ) -> Self {
        let Some(sel) = selected_id.filter(|id| by_id.contains_key(*id)) else {
            return Self {
                selected: None,
                upstream: HashSet::new(),
                downstream: HashSet::new(),
            };
        };
        let mut upstream = HashSet::new();
        let mut queue = VecDeque::from([sel]);
        while let Some(cur) = queue.pop_front() {
            if let Some(plugin) = by_id.get(cur) {
                for dep in &plugin.dependencies {
                    if by_id.contains_key(dep.as_str()) && upstream.insert(dep.clone()) {
                        queue.push_back(dep.as_str());
                    }
                }
            }
        }
        let mut downstream = HashSet::new();
        let mut fwd = VecDeque::from([sel]);
        while let Some(cur) = fwd.pop_front() {
            if let Some(children) = dependents.get(cur) {
                for &child in children {
                    if child != sel && downstream.insert(child.to_string()) {
                        fwd.push_back(child);
                    }
                }
            }
        }
        Self {
            selected: Some(sel.to_string()),
            upstream,
            downstream,
        }
    }

    fn node_state(&self, id: &str) -> NodeHighlight {
        let Some(sel) = self.selected.as_deref() else {
            return NodeHighlight::Normal;
        };
        if id == sel {
            NodeHighlight::Selected
        } else if self.upstream.contains(id) {
            NodeHighlight::Upstream
        } else if self.downstream.contains(id) {
            NodeHighlight::Downstream
        } else {
            NodeHighlight::Dimmed
        }
    }

    fn edge_state(&self, from: &str, to: &str) -> NodeHighlight {
        let Some(sel) = self.selected.as_deref() else {
            return NodeHighlight::Normal;
        };
        if (to == sel || self.upstream.contains(to)) && self.upstream.contains(from) {
            NodeHighlight::Upstream
        } else if (from == sel || self.downstream.contains(from)) && self.downstream.contains(to) {
            NodeHighlight::Downstream
        } else {
            NodeHighlight::Dimmed
        }
    }
}

struct GraphColumns<'a> {
    by_id: HashMap<&'a str, &'a PluginDescriptorRow>,
    dependents: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> GraphColumns<'a> {
    fn index(plugins: &'a [PluginDescriptorRow]) -> Self {
        let by_id: HashMap<&str, &PluginDescriptorRow> =
            plugins.iter().map(|p| (p.id.as_str(), p)).collect();
        let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();
        for plugin in plugins {
            for dep in &plugin.dependencies {
                if by_id.contains_key(dep.as_str()) && dep.as_str() != plugin.id.as_str() {
                    dependents
                        .entry(dep.as_str())
                        .or_default()
                        .push(plugin.id.as_str());
                }
            }
        }
        Self { by_id, dependents }
    }

    fn assign_depths(&self, plugins: &'a [PluginDescriptorRow]) -> HashMap<&'a str, usize> {
        let mut depths: HashMap<&str, usize> = plugins.iter().map(|p| (p.id.as_str(), 0)).collect();
        let limit = plugins.len().max(1);
        for _ in 0..limit {
            let mut changed = false;
            for plugin in plugins {
                let mut next = 0usize;
                for dep in &plugin.dependencies {
                    if dep.as_str() != plugin.id.as_str()
                        && self.by_id.contains_key(dep.as_str())
                        && let Some(&dep_depth) = depths.get(dep.as_str())
                    {
                        next = next.max(dep_depth + 1);
                    }
                }
                let capped = next.min(limit);
                if let Some(slot) = depths.get_mut(plugin.id.as_str())
                    && capped > *slot
                {
                    *slot = capped;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        depths
    }

    fn ordered(
        &self,
        plugins: &'a [PluginDescriptorRow],
    ) -> BTreeMap<usize, Vec<&'a PluginDescriptorRow>> {
        let depths = self.assign_depths(plugins);
        let mut columns: BTreeMap<usize, Vec<&PluginDescriptorRow>> = BTreeMap::new();
        for plugin in plugins {
            let depth = depths.get(plugin.id.as_str()).copied().unwrap_or(0);
            columns.entry(depth).or_default().push(plugin);
        }
        let mut row_pos: HashMap<&str, usize> = HashMap::new();
        for (&depth, col) in &mut columns {
            col.sort_by(|a, b| {
                if depth > 0 {
                    let ba = Self::barycenter(a, &row_pos);
                    let bb = Self::barycenter(b, &row_pos);
                    if let Some(ord) = ba.partial_cmp(&bb)
                        && ord != Ordering::Equal
                    {
                        return ord;
                    }
                }
                Self::role_rank(a.adapter_role)
                    .cmp(&Self::role_rank(b.adapter_role))
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
            for (idx, plugin) in col.iter().enumerate() {
                row_pos.insert(plugin.id.as_str(), idx);
            }
        }
        columns
    }

    fn barycenter(plugin: &PluginDescriptorRow, row_pos: &HashMap<&str, usize>) -> f64 {
        let mut sum = 0.0;
        let mut count = 0usize;
        for dep in &plugin.dependencies {
            if let Some(&row) = row_pos.get(dep.as_str()) {
                sum += row as f64;
                count += 1;
            }
        }
        if count == 0 {
            f64::INFINITY
        } else {
            sum / (count as f64)
        }
    }

    fn role_rank(role: AdapterRole) -> u8 {
        match role {
            AdapterRole::Core => 0,
            AdapterRole::Platform => 1,
            AdapterRole::Adapter => 2,
            AdapterRole::Feature => 3,
        }
    }
}

impl PluginGraphLayout {
    pub(super) fn build(plugins: &[PluginDescriptorRow], selected_id: Option<&str>) -> Self {
        let graph = GraphColumns::index(plugins);
        let columns = graph.ordered(plugins);
        let highlight = GraphHighlight::compute(selected_id, &graph.by_id, &graph.dependents);
        let mut nodes = Vec::with_capacity(plugins.len());
        let mut coords: HashMap<&str, (f64, f64)> = HashMap::with_capacity(plugins.len());
        let mut max_rows = 0usize;
        for (col_idx, (&depth, col)) in columns.iter().enumerate() {
            max_rows = max_rows.max(col.len());
            let x = CANVAS_PAD + (col_idx as f64) * (NODE_W + COL_GAP);
            for (row_idx, &plugin) in col.iter().enumerate() {
                let y = CANVAS_PAD + (row_idx as f64) * (NODE_H + ROW_GAP);
                coords.insert(plugin.id.as_str(), (x, y));
                let in_count = plugin
                    .dependencies
                    .iter()
                    .filter(|d| {
                        graph.by_id.contains_key(d.as_str()) && d.as_str() != plugin.id.as_str()
                    })
                    .count();
                let out_count = graph.dependents.get(plugin.id.as_str()).map_or(0, Vec::len);
                nodes.push(GraphNode {
                    plugin: plugin.clone(),
                    depth,
                    x,
                    y,
                    in_count,
                    out_count,
                    highlight: highlight.node_state(&plugin.id),
                });
            }
        }
        let mut edges = Vec::new();
        for plugin in plugins {
            let Some(&(x2, y2_top)) = coords.get(plugin.id.as_str()) else {
                continue;
            };
            let y2 = y2_top + NODE_H * 0.5;
            for dep in &plugin.dependencies {
                if dep.as_str() == plugin.id.as_str() {
                    continue;
                }
                let Some(&(x1_left, y1_top)) = coords.get(dep.as_str()) else {
                    continue;
                };
                let x1 = x1_left + NODE_W;
                let y1 = y1_top + NODE_H * 0.5;
                let span = ((x2 - x1).abs() * 0.48).max(28.0);
                edges.push(GraphEdge {
                    id: format!("{dep}->{}", plugin.id),
                    path: format!(
                        "M {x1:.1} {y1:.1} C {:.1} {y1:.1}, {:.1} {y2:.1}, {x2:.1} {y2:.1}",
                        x1 + span,
                        x2 - span
                    ),
                    highlight: highlight.edge_state(dep, &plugin.id),
                });
            }
        }
        let col_count = columns.len().max(1);
        let width = CANVAS_PAD * 2.0
            + (col_count as f64) * NODE_W
            + (col_count.saturating_sub(1) as f64) * COL_GAP;
        let height = CANVAS_PAD * 2.0
            + (max_rows.max(1) as f64) * NODE_H
            + (max_rows.saturating_sub(1) as f64) * ROW_GAP;
        Self {
            width,
            height,
            nodes,
            edges,
        }
    }
}

#[component]
pub(super) fn PluginNodeGraph(
    plugins: Vec<PluginDescriptorRow>,
    selected_id: Option<String>,
) -> Element {
    let layout = PluginGraphLayout::build(&plugins, selected_id.as_deref());
    let canvas_style = format!("width:{:.0}px;height:{:.0}px;", layout.width, layout.height);
    let view_box = format!("0 0 {:.0} {:.0}", layout.width, layout.height);

    rsx! {
        div {
            class: "max-h-[72vh] overflow-auto rounded-xl border border-border/60 bg-card/40 bg-[radial-gradient(color-mix(in_srgb,var(--border)_65%,transparent)_1px,transparent_1px)] [background-size:16px_16px]",
            div {
                class: "relative",
                style: "{canvas_style}",
                svg {
                    class: "pointer-events-none absolute inset-0 h-full w-full",
                    view_box: "{view_box}",
                    for edge in layout.edges.iter() {
                        {
                            let (stroke_class, stroke_width) = match edge.highlight {
                                NodeHighlight::Upstream => ("stroke-emerald-500/85", "2"),
                                NodeHighlight::Downstream => ("stroke-sky-500/85", "2"),
                                NodeHighlight::Dimmed => ("stroke-border/35", "1"),
                                NodeHighlight::Normal | NodeHighlight::Selected => {
                                    ("stroke-foreground/25", "1.35")
                                }
                            };
                            rsx! {
                                path {
                                    key: "{edge.id}",
                                    d: "{edge.path}",
                                    fill: "none",
                                    class: "{stroke_class} transition-opacity duration-150",
                                    stroke_width: "{stroke_width}",
                                    stroke_linecap: "round",
                                }
                            }
                        }
                    }
                }
                for node in layout.nodes {
                    PluginGraphNodeCard {
                        key: "{node.plugin.id}",
                        node,
                    }
                }
            }
        }
    }
}

#[component]
fn PluginGraphNodeCard(node: GraphNode) -> Element {
    let id = node.plugin.id.clone();
    let role_label = match node.plugin.adapter_role {
        AdapterRole::Core => "core",
        AdapterRole::Feature => "feature",
        AdapterRole::Adapter => "adapter",
        AdapterRole::Platform => "platform",
    };
    let accent_bar = match node.plugin.adapter_role {
        AdapterRole::Core => "bg-sky-500/80",
        AdapterRole::Platform => "bg-warning/80",
        AdapterRole::Adapter => "bg-violet-500/80",
        AdapterRole::Feature => "bg-emerald-500/70",
    };
    let card_state = match node.highlight {
        NodeHighlight::Selected => {
            "border-foreground/50 bg-card shadow-md ring-2 ring-foreground/20"
        }
        NodeHighlight::Upstream => "border-emerald-500/55 bg-card shadow-sm",
        NodeHighlight::Downstream => "border-sky-500/55 bg-card shadow-sm",
        NodeHighlight::Dimmed => {
            "border-border/50 bg-card/85 opacity-75 hover:opacity-100 hover:border-border"
        }
        NodeHighlight::Normal => {
            "border-border/70 bg-card/95 shadow-xs hover:border-foreground/30 hover:bg-card"
        }
    };
    let style = format!(
        "left:{:.1}px;top:{:.1}px;width:{:.0}px;height:{:.0}px;",
        node.x, node.y, NODE_W, NODE_H
    );

    rsx! {
        button {
            r#type: "button",
            style: "{style}",
            class: "group absolute flex overflow-hidden rounded-lg border text-left transition-all duration-150 {card_state}",
            onclick: move |_| {
                let _ = send(&InspectorSelectPluginRequest {
                    plugin_id: Some(id.clone()),
                });
            },
            if node.in_count > 0 {
                span { class: "pointer-events-none absolute top-1/2 -left-1 h-2 w-2 -translate-y-1/2 rounded-full border border-background bg-foreground/45" }
            }
            if node.out_count > 0 {
                span { class: "pointer-events-none absolute top-1/2 -right-1 h-2 w-2 -translate-y-1/2 rounded-full border border-background bg-foreground/45" }
            }
            span { class: "h-full w-1 shrink-0 {accent_bar}" }
            div { class: "flex min-w-0 flex-1 flex-col justify-between px-2 py-1.5",
                div { class: "flex items-center justify-between gap-1.5",
                    span { class: "truncate text-[11px] font-semibold text-foreground", "{node.plugin.name}" }
                    span {
                        class: if node.plugin.enabled {
                            "h-1.5 w-1.5 shrink-0 rounded-full bg-emerald-500"
                        } else {
                            "h-1.5 w-1.5 shrink-0 rounded-full bg-muted-foreground/35"
                        }
                    }
                }
                div { class: "flex items-center justify-between gap-1.5",
                    span { class: "truncate font-mono text-[10px] text-muted-foreground", "{node.plugin.crate_name}" }
                    Badge { class: "shrink-0 rounded bg-foreground/[0.05] px-1 py-0.5 font-mono text-[9px] leading-none text-muted-foreground",
                        "{role_label}"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    fn sample_plugin(
        id: &str,
        name: &str,
        role: AdapterRole,
        deps: &[&str],
    ) -> PluginDescriptorRow {
        PluginDescriptorRow {
            id: id.into(),
            name: name.into(),
            crate_name: format!("vmux_{id}"),
            adapter_role: role,
            enabled: true,
            dependencies: deps.iter().map(|d| (*d).into()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn builds_layered_tree_columns_bezier_edges_and_highlights_chain() {
        let plugins = vec![
            sample_plugin("ecs", "Ecs", AdapterRole::Core, &[]),
            sample_plugin("account", "Account", AdapterRole::Feature, &["ecs"]),
            sample_plugin(
                "account_cloud",
                "Account Cloud",
                AdapterRole::Feature,
                &["account"],
            ),
            sample_plugin("git", "Git", AdapterRole::Feature, &[]),
        ];
        let layout = PluginGraphLayout::build(&plugins, Some("account"));
        let depth_of = |id: &str| {
            layout
                .nodes
                .iter()
                .find(|n| n.plugin.id == id)
                .map(|n| (n.depth, n.highlight))
                .unwrap()
        };
        assert_eq!(depth_of("ecs"), (0, NodeHighlight::Upstream));
        assert_eq!(depth_of("account"), (1, NodeHighlight::Selected));
        assert_eq!(depth_of("account_cloud"), (2, NodeHighlight::Downstream));
        assert_eq!(depth_of("git"), (0, NodeHighlight::Dimmed));
        assert_eq!(layout.edges.len(), 2);
        assert!(layout.edges.iter().all(|e| e.path.contains(" C ")));

        let mut dom = VirtualDom::new_with_props(
            PluginNodeGraph,
            PluginNodeGraphProps {
                plugins,
                selected_id: Some("account".into()),
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("<svg"), "{html}");
        assert!(html.contains("<path"), "{html}");
        assert!(html.contains("Account Cloud"), "{html}");
    }
}
