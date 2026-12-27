use super::{DomError, DomNode, DomSnapshot};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DomSelection {
    pub nodes: Vec<DomNode>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DomText(pub String);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DomAttr(pub Option<String>);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DomCount(pub usize);

impl TryFrom<(&DomSnapshot, &str)> for DomSelection {
    type Error = DomError;

    fn try_from((snapshot, selector): (&DomSnapshot, &str)) -> Result<Self, Self::Error> {
        let _ = SelectorSyntax::try_from(selector)?;
        let fresh;
        let nodes: &[DomNode] = if snapshot.html == snapshot.parsed_html {
            &snapshot.nodes
        } else {
            fresh = DomSnapshot::from(snapshot.html.as_str());
            &fresh.nodes
        };
        let mut groups = Vec::new();
        let _ = GroupSplitter::from((selector, &mut groups));
        let mut matched = Vec::new();
        for (idx, node) in nodes.iter().enumerate() {
            let mut hit = false;
            for group in &groups {
                if ChainMatch::try_from((nodes, idx, *group))?.0 {
                    hit = true;
                    break;
                }
            }
            if hit {
                matched.push(node.clone());
            }
        }
        Ok(Self { nodes: matched })
    }
}

impl TryFrom<(&DomSnapshot, &str)> for DomText {
    type Error = DomError;

    fn try_from((snapshot, selector): (&DomSnapshot, &str)) -> Result<Self, Self::Error> {
        let selection = DomSelection::try_from((snapshot, selector))?;
        let Some(first) = selection.nodes.into_iter().next() else {
            return Err(DomError::ElementNotFound {
                selector: selector.to_string(),
            });
        };
        Ok(Self(first.text))
    }
}

impl TryFrom<(&DomSnapshot, &str, &str)> for DomAttr {
    type Error = DomError;

    fn try_from(
        (snapshot, selector, attr): (&DomSnapshot, &str, &str),
    ) -> Result<Self, Self::Error> {
        let selection = DomSelection::try_from((snapshot, selector))?;
        let Some(first) = selection.nodes.into_iter().next() else {
            return Err(DomError::ElementNotFound {
                selector: selector.to_string(),
            });
        };
        let needle = attr.to_ascii_lowercase();
        let value = first
            .attributes
            .into_iter()
            .find(|(name, _)| *name == needle)
            .map(|(_, val)| val);
        Ok(Self(value))
    }
}

impl TryFrom<(&DomSnapshot, &str)> for DomCount {
    type Error = DomError;

    fn try_from((snapshot, selector): (&DomSnapshot, &str)) -> Result<Self, Self::Error> {
        let selection = DomSelection::try_from((snapshot, selector))?;
        Ok(Self(selection.nodes.len()))
    }
}

#[derive(Clone, Copy)]
struct GroupSplitter;

impl<'a> From<(&'a str, &mut Vec<&'a str>)> for GroupSplitter {
    fn from((selector, out): (&'a str, &mut Vec<&'a str>)) -> Self {
        let mut depth = 0usize;
        let mut quote: Option<char> = None;
        let mut start = 0usize;
        for (idx, ch) in selector.char_indices() {
            if let Some(active) = quote {
                if ch == active {
                    quote = None;
                }
            } else if ch == '"' || ch == '\'' {
                quote = Some(ch);
            } else if ch == '[' {
                depth += 1;
            } else if ch == ']' {
                depth = depth.saturating_sub(1);
            } else if ch == ',' && depth == 0 {
                out.push(selector.get(start..idx).unwrap_or("").trim());
                start = idx + 1;
            }
        }
        out.push(selector.get(start..).unwrap_or("").trim());
        Self
    }
}

#[derive(Clone, Copy)]
struct ChainSplitter;

impl<'a> TryFrom<(&'a str, &mut Vec<(bool, &'a str)>)> for ChainSplitter {
    type Error = DomError;

    fn try_from((chain, out): (&'a str, &mut Vec<(bool, &'a str)>)) -> Result<Self, Self::Error> {
        let mut rest = chain.trim_start();
        let mut direct_child = false;
        while !rest.is_empty() {
            if let Some(after_gt) = rest.strip_prefix('>') {
                if out.is_empty() || direct_child {
                    return Err(DomError::InvalidSelector {
                        selector: chain.to_string(),
                        reason: "unexpected `>` combinator".to_string(),
                    });
                }
                direct_child = true;
                rest = after_gt.trim_start();
                continue;
            }
            let mut bracket_depth = 0usize;
            let mut quote: Option<char> = None;
            let mut token_end = rest.len();
            for (idx, ch) in rest.char_indices() {
                if let Some(active) = quote {
                    if ch == active {
                        quote = None;
                    }
                } else if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                } else if ch == '[' {
                    bracket_depth += 1;
                } else if ch == ']' {
                    if bracket_depth == 0 {
                        return Err(DomError::InvalidSelector {
                            selector: chain.to_string(),
                            reason: "unmatched `]`".to_string(),
                        });
                    }
                    bracket_depth -= 1;
                } else if bracket_depth == 0 && (ch.is_ascii_whitespace() || ch == '>') {
                    token_end = idx;
                    break;
                }
            }
            if quote.is_some() || bracket_depth > 0 {
                return Err(DomError::InvalidSelector {
                    selector: chain.to_string(),
                    reason: "unclosed attribute selector or quote".to_string(),
                });
            }
            out.push((direct_child, rest.get(..token_end).unwrap_or("")));
            direct_child = false;
            rest = rest.get(token_end..).unwrap_or("").trim_start();
        }
        if direct_child || out.is_empty() {
            return Err(DomError::InvalidSelector {
                selector: chain.to_string(),
                reason: "empty or trailing combinator".to_string(),
            });
        }
        Ok(Self)
    }
}

#[derive(Clone, Copy)]
struct SelectorSyntax;

impl TryFrom<&str> for SelectorSyntax {
    type Error = DomError;

    fn try_from(selector: &str) -> Result<Self, Self::Error> {
        let trimmed = selector.trim();
        if trimmed.is_empty() {
            return Err(DomError::InvalidSelector {
                selector: selector.to_string(),
                reason: "selector must not be empty".to_string(),
            });
        }
        let mut groups = Vec::new();
        let _ = GroupSplitter::from((trimmed, &mut groups));
        let probe = DomNode::default();
        for group in groups {
            let mut parts = Vec::new();
            let _ = ChainSplitter::try_from((group, &mut parts))?;
            for (_, compound) in parts {
                let _ = CompoundMatch::try_from((&probe, compound))?;
            }
        }
        Ok(Self)
    }
}

#[derive(Clone, Copy)]
struct ChainMatch(bool);

impl TryFrom<(&[DomNode], usize, &str)> for ChainMatch {
    type Error = DomError;

    fn try_from((nodes, node_idx, chain): (&[DomNode], usize, &str)) -> Result<Self, Self::Error> {
        let mut parts = Vec::new();
        let _ = ChainSplitter::try_from((chain, &mut parts))?;
        let Some(&(mut need_direct, last)) = parts.last() else {
            return Ok(Self(false));
        };
        if !CompoundMatch::try_from((&nodes[node_idx], last))?.0 {
            return Ok(Self(false));
        }
        let mut current = nodes[node_idx].parent;
        for &(next_direct, compound) in parts[..parts.len() - 1].iter().rev() {
            if need_direct {
                let Some(parent_idx) = current else {
                    return Ok(Self(false));
                };
                if !CompoundMatch::try_from((&nodes[parent_idx], compound))?.0 {
                    return Ok(Self(false));
                }
                current = nodes[parent_idx].parent;
            } else {
                let mut found = false;
                while let Some(anc_idx) = current {
                    current = nodes[anc_idx].parent;
                    if CompoundMatch::try_from((&nodes[anc_idx], compound))?.0 {
                        found = true;
                        break;
                    }
                }
                if !found {
                    return Ok(Self(false));
                }
            }
            need_direct = next_direct;
        }
        Ok(Self(true))
    }
}

#[derive(Clone, Copy)]
struct CompoundMatch(bool);

impl TryFrom<(&DomNode, &str)> for CompoundMatch {
    type Error = DomError;

    fn try_from((node, compound): (&DomNode, &str)) -> Result<Self, Self::Error> {
        if compound.is_empty() {
            return Err(DomError::InvalidSelector {
                selector: compound.to_string(),
                reason: "empty compound selector".to_string(),
            });
        }
        let mut rest = compound;
        let mut matched = true;
        if let Some(after_star) = rest.strip_prefix('*') {
            rest = after_star;
        } else if !rest.starts_with(['#', '.', '[']) {
            let end = rest.find(['#', '.', '[']).unwrap_or(rest.len());
            let tag = rest.get(..end).unwrap_or("");
            if !tag
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
            {
                return Err(DomError::InvalidSelector {
                    selector: compound.to_string(),
                    reason: format!("invalid tag name `{tag}`"),
                });
            }
            if !node.tag.eq_ignore_ascii_case(tag) {
                matched = false;
            }
            rest = rest.get(end..).unwrap_or("");
        }
        while !rest.is_empty() {
            if let Some(after_id) = rest.strip_prefix('#') {
                let end = after_id.find(['#', '.', '[']).unwrap_or(after_id.len());
                let ident = after_id.get(..end).unwrap_or("");
                if ident.is_empty() {
                    return Err(DomError::InvalidSelector {
                        selector: compound.to_string(),
                        reason: "missing identifier after `#`".to_string(),
                    });
                }
                if node.id.as_deref() != Some(ident) {
                    matched = false;
                }
                rest = after_id.get(end..).unwrap_or("");
            } else if let Some(after_class) = rest.strip_prefix('.') {
                let end = after_class
                    .find(['#', '.', '['])
                    .unwrap_or(after_class.len());
                let ident = after_class.get(..end).unwrap_or("");
                if ident.is_empty() {
                    return Err(DomError::InvalidSelector {
                        selector: compound.to_string(),
                        reason: "missing identifier after `.`".to_string(),
                    });
                }
                if !node.classes.iter().any(|class| class == ident) {
                    matched = false;
                }
                rest = after_class.get(end..).unwrap_or("");
            } else if let Some(after_open) = rest.strip_prefix('[') {
                let Some((inner, tail)) = after_open.split_once(']') else {
                    return Err(DomError::InvalidSelector {
                        selector: compound.to_string(),
                        reason: "unclosed `[`".to_string(),
                    });
                };
                if !AttrMatch::try_from((node, inner.trim(), compound))?.0 {
                    matched = false;
                }
                rest = tail;
            } else {
                return Err(DomError::InvalidSelector {
                    selector: compound.to_string(),
                    reason: format!("unexpected token in `{compound}`"),
                });
            }
        }
        Ok(Self(matched))
    }
}

#[derive(Clone, Copy)]
struct AttrMatch(bool);

impl TryFrom<(&DomNode, &str, &str)> for AttrMatch {
    type Error = DomError;

    fn try_from((node, expr, selector): (&DomNode, &str, &str)) -> Result<Self, Self::Error> {
        if expr.is_empty() {
            return Err(DomError::InvalidSelector {
                selector: selector.to_string(),
                reason: "empty attribute selector".to_string(),
            });
        }
        let Some((raw_name, raw_val)) = expr.split_once('=') else {
            let name = expr.trim().to_ascii_lowercase();
            let exists = node.attributes.iter().any(|(key, _)| *key == name);
            return Ok(Self(exists));
        };
        let name = raw_name.trim().to_ascii_lowercase();
        if name.is_empty() {
            return Err(DomError::InvalidSelector {
                selector: selector.to_string(),
                reason: "empty attribute name".to_string(),
            });
        }
        let trimmed = raw_val.trim();
        let expected = trimmed
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .or_else(|| {
                trimmed
                    .strip_prefix('\'')
                    .and_then(|rest| rest.strip_suffix('\''))
            })
            .unwrap_or(trimmed);
        let found = node
            .attributes
            .iter()
            .any(|(key, val)| *key == name && val == expected);
        Ok(Self(found))
    }
}
