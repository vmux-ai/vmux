use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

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

impl TryFrom<(&str, &[CrateSpec])> for LicenseAudit {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((metadata_json, catalog): (&str, &[CrateSpec])) -> Result<Self> {
        let audit = Self::default();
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
        let visited = SdkClosure::from((packages.as_slice(), nodes.as_slice(), &sdk_set)).0;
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
            if !SpdxAllowed::from((&audit.allowed, license)).0 {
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
        Ok(audit)
    }
}

struct SpdxAllowed(bool);

impl From<(&BTreeSet<&'static str>, &str)> for SpdxAllowed {
    fn from((allowed, expression): (&BTreeSet<&'static str>, &str)) -> Self {
        let normalized = expression.replace('/', " OR ");
        Self(SpdxOr::from((allowed, normalized.trim())).0)
    }
}

struct SpdxOr(bool);

impl From<(&BTreeSet<&'static str>, &str)> for SpdxOr {
    fn from((allowed, expr): (&BTreeSet<&'static str>, &str)) -> Self {
        let stripped = StrippedSpdx::from(expr).0;
        let parts = SplitSpdx::from((stripped, b"OR".as_slice())).0;
        if parts.len() > 1 {
            return Self(parts.into_iter().any(|part| Self::from((allowed, part)).0));
        }
        Self(SpdxAnd::from((allowed, stripped)).0)
    }
}

struct SpdxAnd(bool);

impl From<(&BTreeSet<&'static str>, &str)> for SpdxAnd {
    fn from((allowed, expr): (&BTreeSet<&'static str>, &str)) -> Self {
        let stripped = StrippedSpdx::from(expr).0;
        let parts = SplitSpdx::from((stripped, b"AND".as_slice())).0;
        if parts.len() > 1 {
            return Self(
                parts
                    .into_iter()
                    .all(|part| SpdxOr::from((allowed, part)).0),
            );
        }
        Self(allowed.contains(stripped))
    }
}

struct StrippedSpdx<'a>(&'a str);

impl<'a> From<&'a str> for StrippedSpdx<'a> {
    fn from(mut expr: &'a str) -> Self {
        loop {
            let trimmed = expr.trim();
            if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
                return Self(trimmed);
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
                return Self(trimmed);
            }
            let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else {
                return Self(trimmed);
            };
            expr = inner;
        }
    }
}

struct SplitSpdx<'a>(Vec<&'a str>);

impl<'a> From<(&'a str, &[u8])> for SplitSpdx<'a> {
    fn from((expr, operator): (&'a str, &[u8])) -> Self {
        let mut parts = Vec::new();
        let mut depth = 0usize;
        let mut start = 0usize;
        let bytes = expr.as_bytes();
        let mut index = 0usize;
        while index < bytes.len() {
            match bytes[index] {
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                _ if depth == 0 => {
                    let end = index + operator.len();
                    let matches_operator = end <= bytes.len()
                        && &bytes[index..end] == operator
                        && index > 0
                        && (bytes[index - 1].is_ascii_whitespace() || bytes[index - 1] == b')')
                        && end < bytes.len()
                        && (bytes[end].is_ascii_whitespace() || bytes[end] == b'(');
                    if matches_operator {
                        parts.push(expr.get(start..index).unwrap_or_default().trim());
                        index += operator.len();
                        start = index;
                        continue;
                    }
                }
                _ => {}
            }
            index += 1;
        }
        parts.push(expr.get(start..).unwrap_or_default().trim());
        Self(parts)
    }
}

struct SdkClosure<'a>(BTreeSet<&'a str>);

impl<'a>
    From<(
        &'a [serde_json::Value],
        &'a [serde_json::Value],
        &BTreeSet<&str>,
    )> for SdkClosure<'a>
{
    fn from(
        (packages, nodes, roots): (
            &'a [serde_json::Value],
            &'a [serde_json::Value],
            &BTreeSet<&str>,
        ),
    ) -> Self {
        let deps_by_id: BTreeMap<&'a str, &'a serde_json::Value> = nodes
            .iter()
            .filter_map(|node| Some((node.get("id")?.as_str()?, node)))
            .collect();
        let mut stack: Vec<&'a str> = packages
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
            let Some(deps) = deps_by_id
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
        Self(visited)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_audit_accepts_permissive_dual_options_and_rejects_gpl_only() {
        let audit = LicenseAudit::default();
        assert!(SpdxAllowed::from((&audit.allowed, "MIT OR Apache-2.0")).0);
        assert!(SpdxAllowed::from((&audit.allowed, "Apache-2.0 OR GPL-2.0-only")).0);
        assert!(SpdxAllowed::from((&audit.allowed, "MIT OR Apache-2.0 OR LGPL-2.1-or-later")).0);
        assert!(SpdxAllowed::from((&audit.allowed, "(MIT OR Apache-2.0) AND Unicode-3.0")).0);
        assert!(SpdxAllowed::from((&audit.allowed, "MIT/Apache-2.0")).0);
        assert!(SpdxAllowed::from((&audit.allowed, "MPL-2.0")).0);
        assert!(SpdxAllowed::from((&audit.allowed, "MIT OR GPL-3.0-only AND GPL-2.0-only")).0);
        assert!(SpdxAllowed::from((&audit.allowed, "(MIT OR Apache-2.0)AND BSD-3-Clause")).0);
        assert!(!SpdxAllowed::from((&audit.allowed, "(MIT OR GPL-3.0-only) AND GPL-2.0-only")).0);
        assert!(!SpdxAllowed::from((&audit.allowed, "é")).0);
        assert!(!SpdxAllowed::from((&audit.allowed, "GPL-3.0-or-later")).0);
        assert!(!SpdxAllowed::from((&audit.allowed, "MIT AND GPL-3.0-only")).0);
        assert!(!SpdxAllowed::from((&audit.allowed, "AGPL-3.0-only")).0);
    }
}
