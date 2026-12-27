use std::collections::{BTreeMap, BTreeSet};

const FLOWCHART_SKIP: &[&str] = &[
    "flowchart",
    "graph",
    "subgraph",
    "end",
    "classdef",
    "class ",
    "style ",
    "linkstyle",
    "click ",
    "direction ",
];

pub(super) struct MermaidBlock {
    pub(super) index: usize,
    pub(super) start_line: usize,
    pub(super) lines: Vec<String>,
}

pub(super) struct FlowchartGraph(pub(super) BTreeMap<String, BTreeSet<String>>);

impl From<&MermaidBlock> for Option<FlowchartGraph> {
    fn from(block: &MermaidBlock) -> Self {
        let header = block
            .lines
            .iter()
            .map(|l| l.trim())
            .find(|l| !l.is_empty() && !l.starts_with("%%"))?;
        let lower = header.to_ascii_lowercase();
        if !lower.starts_with("flowchart") && !lower.starts_with("graph") {
            return None;
        }
        let extract_id = |raw: &str| -> Option<String> {
            let mut text = raw.trim();
            if let Some((before, _)) = text.rsplit_once("--")
                && !before.trim().is_empty()
            {
                text = before.trim();
            }
            if let Some(rest) = text.strip_prefix('"') {
                let quoted = rest.split('"').next().unwrap_or_default().trim();
                return (!quoted.is_empty()).then(|| quoted.to_owned());
            }
            let id: String = text
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                .collect();
            (!id.is_empty()).then_some(id)
        };
        let mut edges = BTreeMap::<String, BTreeSet<String>>::new();
        for raw_line in &block.lines {
            let clean = raw_line.split("%%").next().unwrap_or_default();
            for stmt in clean.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                let sl = stmt.to_ascii_lowercase();
                if FLOWCHART_SKIP.iter().any(|kw| sl.starts_with(kw)) {
                    continue;
                }
                let normalized = stmt.replace("-.->", "-->").replace("==>", "-->");
                let parts: Vec<&str> = normalized.split("-->").collect();
                if parts.len() < 2 {
                    continue;
                }
                let mut prev = extract_id(parts[0]);
                for raw in parts.iter().skip(1) {
                    let t = raw.trim();
                    let target = t
                        .strip_prefix('|')
                        .and_then(|r| r.split_once('|').map(|(_, tail)| tail))
                        .unwrap_or(t);
                    let next = extract_id(target);
                    if let (Some(src), Some(dst)) = (prev.as_ref(), next.as_ref()) {
                        edges.entry(src.clone()).or_default().insert(dst.clone());
                    }
                    prev = next;
                }
            }
        }
        Some(FlowchartGraph(edges))
    }
}

pub(super) struct DetectedCycles(pub(super) Vec<Vec<String>>);

impl From<&FlowchartGraph> for DetectedCycles {
    fn from(graph: &FlowchartGraph) -> Self {
        let mut state = BTreeMap::<String, u8>::new();
        let (mut cycles, mut reported) = (Vec::new(), BTreeSet::new());
        for start in graph.0.keys() {
            if state.get(start).copied().unwrap_or(0) != 0 {
                continue;
            }
            let adj = |k: &String| -> Vec<String> {
                graph
                    .0
                    .get(k)
                    .map(|s| s.iter().cloned().collect())
                    .unwrap_or_default()
            };
            let (mut path, mut stack) = (vec![start.clone()], vec![(start.clone(), adj(start), 0)]);
            state.insert(start.clone(), 1);
            while let Some((node, neighbors, idx)) = stack.last_mut() {
                if *idx >= neighbors.len() {
                    state.insert(node.clone(), 2);
                    stack.pop();
                    path.pop();
                    continue;
                }
                let next = neighbors[*idx].clone();
                *idx += 1;
                match state.get(&next).copied().unwrap_or(0) {
                    1 => {
                        if let Some(pos) = path.iter().position(|e| e == &next) {
                            let mut cycle = path[pos..].to_vec();
                            cycle.push(next);
                            if reported.insert(cycle.join(" -> ")) {
                                cycles.push(cycle);
                            }
                        }
                    }
                    0 => {
                        state.insert(next.clone(), 1);
                        path.push(next.clone());
                        stack.push((next.clone(), adj(&next), 0));
                    }
                    _ => {}
                }
            }
        }
        Self(cycles)
    }
}
