use std::collections::{BTreeMap, BTreeSet};

use crate::Result;

use super::catalog::CrateSpec;

pub struct LicenseAudit {
    allowed: BTreeSet<&'static str>,
}

impl Default for LicenseAudit {
    fn default() -> Self {
        Self {
            allowed: BTreeSet::from([
                "0BSD",
                "Apache-2.0",
                "Apache-2.0 WITH LLVM-exception",
                "BSD-2-Clause",
                "BSD-3-Clause",
                "BSL-1.0",
                "CC0-1.0",
                "CDLA-Permissive-2.0",
                "ISC",
                "MIT",
                "MIT-0",
                "MPL-2.0",
                "Unicode-3.0",
                "Unlicense",
                "Zlib",
                "bzip2-1.0.6",
            ]),
        }
    }
}

impl LicenseAudit {
    pub fn verify_metadata(&self, metadata_json: &str, catalog: &[CrateSpec]) -> Result<()> {
        let parsed: serde_json::Value = serde_json::from_str(metadata_json)?;
        let packages = parsed
            .get("packages")
            .and_then(serde_json::Value::as_array)
            .ok_or("cargo metadata missing packages array")?;
        let nodes = parsed
            .get("resolve")
            .and_then(|value| value.get("nodes"))
            .and_then(serde_json::Value::as_array)
            .ok_or("cargo metadata missing resolve.nodes array")?;
        let by_id: BTreeMap<&str, &serde_json::Value> = packages
            .iter()
            .filter_map(|pkg| Some((pkg.get("id")?.as_str()?, pkg)))
            .collect();
        let sdk_set: BTreeSet<&str> = catalog
            .iter()
            .filter(|spec| spec.in_sdk_closure)
            .map(|spec| spec.name.as_str())
            .collect();
        let visited = MetadataGraph::new(packages, nodes).closure(&sdk_set);
        let mut violations = Vec::new();
        for id in visited {
            let Some(pkg) = by_id.get(id) else {
                continue;
            };
            let name = pkg
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("<unknown>");
            let version = pkg
                .get("version")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("?");
            if sdk_set.contains(name) {
                continue;
            }
            let Some(license) = pkg.get("license").and_then(serde_json::Value::as_str) else {
                violations.push(format!("{name} {version}: missing SPDX license expression"));
                continue;
            };
            if !self.is_expression_allowed(license) {
                violations.push(format!("{name} {version}: disallowed license {license:?}"));
            }
        }
        if !violations.is_empty() {
            return Err(format!(
                "SDK third-party license audit failed:\n{}",
                violations.join("\n")
            )
            .into());
        }
        Ok(())
    }

    pub fn is_expression_allowed(&self, expression: &str) -> bool {
        SpdxEvaluator::new(&self.allowed).eval(expression)
    }
}

struct SpdxEvaluator<'a> {
    allowed: &'a BTreeSet<&'static str>,
}

impl<'a> SpdxEvaluator<'a> {
    fn new(allowed: &'a BTreeSet<&'static str>) -> Self {
        Self { allowed }
    }

    fn eval(&self, expression: &str) -> bool {
        let normalized = expression.replace('/', " OR ");
        self.eval_or(normalized.trim())
    }

    fn eval_or(&self, expr: &str) -> bool {
        let stripped = Self::strip_outer_parens(expr);
        let parts = Self::split_top_level(stripped, b"OR");
        if parts.len() > 1 {
            return parts.into_iter().any(|part| self.eval_or(part));
        }
        self.eval_and(stripped)
    }

    fn eval_and(&self, expr: &str) -> bool {
        let stripped = Self::strip_outer_parens(expr);
        let parts = Self::split_top_level(stripped, b"AND");
        if parts.len() > 1 {
            return parts.into_iter().all(|part| self.eval_or(part));
        }
        self.allowed.contains(stripped)
    }

    fn strip_outer_parens(mut expr: &str) -> &str {
        loop {
            let trimmed = expr.trim();
            if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
                return trimmed;
            }
            let mut depth = 0usize;
            let wraps_all = trimmed.char_indices().all(|(index, ch)| {
                if ch == '(' {
                    depth += 1;
                } else if ch == ')' {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && index + 1 < trimmed.len() {
                        return false;
                    }
                }
                true
            });
            if !wraps_all {
                return trimmed;
            }
            let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else {
                return trimmed;
            };
            expr = inner;
        }
    }

    fn split_top_level<'b>(expr: &'b str, operator: &[u8]) -> Vec<&'b str> {
        let mut parts = Vec::new();
        let mut depth = 0usize;
        let mut start = 0usize;
        let bytes = expr.as_bytes();
        let mut index = 0usize;
        while index < bytes.len() {
            match bytes[index] {
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                _ if depth == 0 && Self::is_operator_at(bytes, index, operator) => {
                    parts.push(expr.get(start..index).unwrap_or_default().trim());
                    index += operator.len();
                    start = index;
                    continue;
                }
                _ => {}
            }
            index += 1;
        }
        parts.push(expr.get(start..).unwrap_or_default().trim());
        parts
    }

    fn is_operator_at(bytes: &[u8], index: usize, operator: &[u8]) -> bool {
        let end = index + operator.len();
        if end > bytes.len() || &bytes[index..end] != operator {
            return false;
        }
        let left_ok =
            index > 0 && (bytes[index - 1].is_ascii_whitespace() || bytes[index - 1] == b')');
        let right_ok =
            end < bytes.len() && (bytes[end].is_ascii_whitespace() || bytes[end] == b'(');
        left_ok && right_ok
    }
}

struct MetadataGraph<'a> {
    packages: &'a [serde_json::Value],
    deps_by_id: BTreeMap<&'a str, &'a serde_json::Value>,
}

impl<'a> MetadataGraph<'a> {
    fn new(packages: &'a [serde_json::Value], nodes: &'a [serde_json::Value]) -> Self {
        let deps_by_id = nodes
            .iter()
            .filter_map(|node| Some((node.get("id")?.as_str()?, node)))
            .collect();
        Self {
            packages,
            deps_by_id,
        }
    }

    fn closure(&self, roots: &BTreeSet<&str>) -> BTreeSet<&'a str> {
        let mut stack: Vec<&'a str> = self
            .packages
            .iter()
            .filter_map(|pkg| {
                let name = pkg.get("name")?.as_str()?;
                let id = pkg.get("id")?.as_str()?;
                roots.contains(name).then_some(id)
            })
            .collect();
        let mut visited = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            let Some(deps) = self
                .deps_by_id
                .get(id)
                .and_then(|node| node.get("deps"))
                .and_then(serde_json::Value::as_array)
            else {
                continue;
            };
            for dep in deps {
                let is_runtime = dep
                    .get("dep_kinds")
                    .and_then(serde_json::Value::as_array)
                    .is_none_or(|kinds| {
                        kinds.iter().any(|kind| {
                            matches!(
                                kind.get("kind").and_then(serde_json::Value::as_str),
                                None | Some("build")
                            )
                        })
                    });
                if is_runtime && let Some(pkg) = dep.get("pkg").and_then(serde_json::Value::as_str)
                {
                    stack.push(pkg);
                }
            }
        }
        visited
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_audit_accepts_permissive_dual_options_and_rejects_gpl_only() {
        let audit = LicenseAudit::default();
        assert!(audit.is_expression_allowed("MIT OR Apache-2.0"));
        assert!(audit.is_expression_allowed("Apache-2.0 OR GPL-2.0-only"));
        assert!(audit.is_expression_allowed("MIT OR Apache-2.0 OR LGPL-2.1-or-later"));
        assert!(audit.is_expression_allowed("(MIT OR Apache-2.0) AND Unicode-3.0"));
        assert!(audit.is_expression_allowed("MIT/Apache-2.0"));
        assert!(audit.is_expression_allowed("MPL-2.0"));
        assert!(audit.is_expression_allowed("MIT OR GPL-3.0-only AND GPL-2.0-only"));
        assert!(audit.is_expression_allowed("(MIT OR Apache-2.0)AND BSD-3-Clause"));
        assert!(!audit.is_expression_allowed("(MIT OR GPL-3.0-only) AND GPL-2.0-only"));
        assert!(!audit.is_expression_allowed("é"));
        assert!(!audit.is_expression_allowed("GPL-3.0-or-later"));
        assert!(!audit.is_expression_allowed("MIT AND GPL-3.0-only"));
        assert!(!audit.is_expression_allowed("AGPL-3.0-only"));
    }
}
