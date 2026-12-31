use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purl {
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
    pub version: Option<String>,
    pub qualifiers: BTreeMap<String, String>,
    pub subpath: Option<String>,
}

impl TryFrom<&str> for Purl {
    type Error = ();

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let decode = |input: &str| -> String {
            let bytes = input.as_bytes();
            let mut out = Vec::with_capacity(bytes.len());
            let mut index = 0usize;
            while index < bytes.len() {
                if bytes[index] == b'%'
                    && index + 2 < bytes.len()
                    && let (Some(hi), Some(lo)) = (
                        (bytes[index + 1] as char).to_digit(16),
                        (bytes[index + 2] as char).to_digit(16),
                    )
                {
                    out.push(((hi << 4) | lo) as u8);
                    index += 3;
                    continue;
                }
                out.push(bytes[index]);
                index += 1;
            }
            String::from_utf8(out)
                .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
        };
        let valid = |value: &str, allow_slash: bool| -> bool {
            !value.is_empty()
                && !value.starts_with('-')
                && !value
                    .chars()
                    .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\')
                && (allow_slash || !value.contains('/'))
                && !value
                    .split('/')
                    .any(|segment| segment.is_empty() || segment == "." || segment == "..")
        };
        let rest = source.strip_prefix("pkg:").ok_or(())?;
        let (rest, subpath) = match rest.split_once('#') {
            Some((before, after)) => {
                let trimmed = after.trim_matches('/');
                (before, (!trimmed.is_empty()).then(|| decode(trimmed)))
            }
            None => (rest, None),
        };
        let (rest, qualifiers) = match rest.split_once('?') {
            Some((before, query)) => {
                let mut map = BTreeMap::new();
                for pair in query.split('&') {
                    if let Some((key, value)) = pair.split_once('=')
                        && !key.is_empty()
                        && !value.is_empty()
                    {
                        map.insert(key.to_ascii_lowercase(), decode(value));
                    }
                }
                (before, map)
            }
            None => (rest, BTreeMap::new()),
        };
        let (kind, remainder) = rest.trim_start_matches('/').split_once('/').ok_or(())?;
        let remainder = remainder.trim_start_matches('/');
        let (path, version) = match remainder.rsplit_once('@') {
            Some((before, after)) if !before.is_empty() && !before.ends_with('/') => {
                (before, (!after.is_empty()).then(|| decode(after)))
            }
            _ => (remainder, None),
        };
        let (namespace, name) = match path.rsplit_once('/') {
            Some((ns, name)) => ((!ns.is_empty()).then(|| decode(ns)), decode(name)),
            None => (None, decode(path)),
        };
        if !valid(kind, false)
            || !valid(name.as_str(), false)
            || namespace.as_deref().is_some_and(|v| !valid(v, true))
            || version.as_deref().is_some_and(|v| !valid(v, false))
            || subpath.as_deref().is_some_and(|v| !valid(v, true))
            || qualifiers.values().any(|v| !valid(v.as_str(), false))
        {
            return Err(());
        }
        Ok(Self {
            kind: kind.to_string(),
            namespace,
            name,
            version,
            qualifiers,
            subpath,
        })
    }
}

impl TryFrom<&Purl> for &'static str {
    type Error = ();

    fn try_from(purl: &Purl) -> Result<Self, Self::Error> {
        match purl.kind.as_str() {
            "npm" => Ok("npm"),
            "pypi" => Ok("python3"),
            "cargo" => Ok("cargo"),
            "golang" => Ok("go"),
            _ => Err(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_with_namespace_and_version() {
        let p = Purl::try_from("pkg:github/rust-lang/rust-analyzer@2026-05-25").unwrap();
        assert_eq!(p.kind, "github");
        assert_eq!(p.namespace.as_deref(), Some("rust-lang"));
        assert_eq!(p.name, "rust-analyzer");
        assert_eq!(p.version.as_deref(), Some("2026-05-25"));
        assert!(p.qualifiers.is_empty());
        assert_eq!(p.subpath, None);
    }

    #[test]
    fn npm_no_namespace_no_version() {
        let p = Purl::try_from("pkg:npm/typescript-language-server").unwrap();
        assert_eq!(p.kind, "npm");
        assert_eq!(p.namespace, None);
        assert_eq!(p.name, "typescript-language-server");
        assert_eq!(p.version, None);
    }

    #[test]
    fn cargo_with_version() {
        let p = Purl::try_from("pkg:cargo/taplo-cli@0.9.0").unwrap();
        assert_eq!(p.kind, "cargo");
        assert_eq!(p.name, "taplo-cli");
        assert_eq!(p.version.as_deref(), Some("0.9.0"));
    }

    #[test]
    fn golang_with_nested_namespace_and_subpath() {
        let p = Purl::try_from("pkg:golang/golang.org/x/tools@v0.16.2#gopls").unwrap();
        assert_eq!(p.kind, "golang");
        assert_eq!(p.namespace.as_deref(), Some("golang.org/x"));
        assert_eq!(p.name, "tools");
        assert_eq!(p.version.as_deref(), Some("v0.16.2"));
        assert_eq!(p.subpath.as_deref(), Some("gopls"));
        assert!(p.qualifiers.is_empty());
    }

    #[test]
    fn cargo_with_qualifiers() {
        let p = Purl::try_from("pkg:cargo/taplo-cli@0.9.3?features=lsp&locked=true").unwrap();
        assert_eq!(p.kind, "cargo");
        assert_eq!(p.namespace, None);
        assert_eq!(p.name, "taplo-cli");
        assert_eq!(p.version.as_deref(), Some("0.9.3"));
        assert_eq!(
            p.qualifiers.get("features").map(String::as_str),
            Some("lsp")
        );
        assert_eq!(p.qualifiers.get("locked").map(String::as_str), Some("true"));
        assert_eq!(p.subpath, None);
    }

    #[test]
    fn scoped_npm_percent_encoded_and_unencoded() {
        let encoded = Purl::try_from("pkg:npm/%40tailwindcss/language-server@0.0.27").unwrap();
        assert_eq!(encoded.kind, "npm");
        assert_eq!(encoded.namespace.as_deref(), Some("@tailwindcss"));
        assert_eq!(encoded.name, "language-server");
        assert_eq!(encoded.version.as_deref(), Some("0.0.27"));

        let unencoded = Purl::try_from("pkg:npm/@vue/language-server@2.0.28").unwrap();
        assert_eq!(unencoded.namespace.as_deref(), Some("@vue"));
        assert_eq!(unencoded.name, "language-server");
        assert_eq!(unencoded.version.as_deref(), Some("2.0.28"));

        let unversioned = Purl::try_from("pkg:npm/@vue/language-server").unwrap();
        assert_eq!(unversioned.namespace.as_deref(), Some("@vue"));
        assert_eq!(unversioned.name, "language-server");
        assert_eq!(unversioned.version, None);
    }

    #[test]
    fn rejects_garbage() {
        assert!(Purl::try_from("rust-analyzer").is_err());
        assert!(Purl::try_from("pkg:").is_err());
        assert!(Purl::try_from("pkg:golang/-toolexec=sh").is_err());
        assert!(Purl::try_from("pkg:cargo/--git=https://evil.example/repo").is_err());
        assert!(Purl::try_from("pkg:pypi/--index-url=https://evil.example").is_err());
        assert!(Purl::try_from("pkg:npm/foo@1.0.0#../../escape").is_err());
    }
}
