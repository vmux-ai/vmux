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

impl Purl {
    pub fn parse(source: &str) -> Option<Self> {
        let rest = source.strip_prefix("pkg:")?;
        let (rest, subpath) = match rest.split_once('#') {
            Some((before, after)) => {
                let trimmed = after.trim_matches('/');
                let subpath = (!trimmed.is_empty()).then(|| Self::percent_decode(trimmed));
                (before, subpath)
            }
            None => (rest, None),
        };
        let (rest, qualifiers) = match rest.split_once('?') {
            Some((before, query)) => (before, Self::parse_qualifiers(query)),
            None => (rest, BTreeMap::new()),
        };
        let (kind, remainder) = rest.trim_start_matches('/').split_once('/')?;
        let remainder = remainder.trim_start_matches('/');
        let (path, version) = match remainder.rsplit_once('@') {
            Some((before, after)) if !before.is_empty() && !before.ends_with('/') => (
                before,
                (!after.is_empty()).then(|| Self::percent_decode(after)),
            ),
            _ => (remainder, None),
        };
        let (namespace, name) = match path.rsplit_once('/') {
            Some((ns, name)) => (
                (!ns.is_empty()).then(|| Self::percent_decode(ns)),
                Self::percent_decode(name),
            ),
            None => (None, Self::percent_decode(path)),
        };
        if !PurlField::valid(kind, false)
            || !PurlField::valid(&name, false)
            || namespace
                .as_deref()
                .is_some_and(|value| !PurlField::valid(value, true))
            || version
                .as_deref()
                .is_some_and(|value| !PurlField::valid(value, false))
            || subpath
                .as_deref()
                .is_some_and(|value| !PurlField::valid(value, true))
            || qualifiers
                .values()
                .any(|value| !PurlField::valid(value, false))
        {
            return None;
        }
        Some(Self {
            kind: kind.to_string(),
            namespace,
            name,
            version,
            qualifiers,
            subpath,
        })
    }

    pub fn toolchain(&self) -> Option<&'static str> {
        match self.kind.as_str() {
            "npm" => Some("npm"),
            "pypi" => Some("python3"),
            "cargo" => Some("cargo"),
            "golang" => Some("go"),
            _ => None,
        }
    }

    fn parse_qualifiers(query: &str) -> BTreeMap<String, String> {
        let mut qualifiers = BTreeMap::new();
        for pair in query.split('&') {
            if let Some((key, value)) = pair.split_once('=')
                && !key.is_empty()
                && !value.is_empty()
            {
                qualifiers.insert(key.to_ascii_lowercase(), Self::percent_decode(value));
            }
        }
        qualifiers
    }

    fn percent_decode(input: &str) -> String {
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
    }
}

struct PurlField<'a>(&'a str);

impl PurlField<'_> {
    fn valid(value: &str, allow_slash: bool) -> bool {
        PurlField(value).is_safe(allow_slash)
    }

    fn is_safe(&self, allow_slash: bool) -> bool {
        let value = self.0;
        if value.is_empty() || value.starts_with('-') {
            return false;
        }
        if value
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\')
        {
            return false;
        }
        if !allow_slash && value.contains('/') {
            return false;
        }
        !value
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_with_namespace_and_version() {
        let p = Purl::parse("pkg:github/rust-lang/rust-analyzer@2026-05-25").unwrap();
        assert_eq!(p.kind, "github");
        assert_eq!(p.namespace.as_deref(), Some("rust-lang"));
        assert_eq!(p.name, "rust-analyzer");
        assert_eq!(p.version.as_deref(), Some("2026-05-25"));
        assert!(p.qualifiers.is_empty());
        assert_eq!(p.subpath, None);
    }

    #[test]
    fn npm_no_namespace_no_version() {
        let p = Purl::parse("pkg:npm/typescript-language-server").unwrap();
        assert_eq!(p.kind, "npm");
        assert_eq!(p.namespace, None);
        assert_eq!(p.name, "typescript-language-server");
        assert_eq!(p.version, None);
    }

    #[test]
    fn cargo_with_version() {
        let p = Purl::parse("pkg:cargo/taplo-cli@0.9.0").unwrap();
        assert_eq!(p.kind, "cargo");
        assert_eq!(p.name, "taplo-cli");
        assert_eq!(p.version.as_deref(), Some("0.9.0"));
    }

    #[test]
    fn golang_with_nested_namespace_and_subpath() {
        let p = Purl::parse("pkg:golang/golang.org/x/tools@v0.16.2#gopls").unwrap();
        assert_eq!(p.kind, "golang");
        assert_eq!(p.namespace.as_deref(), Some("golang.org/x"));
        assert_eq!(p.name, "tools");
        assert_eq!(p.version.as_deref(), Some("v0.16.2"));
        assert_eq!(p.subpath.as_deref(), Some("gopls"));
        assert!(p.qualifiers.is_empty());
    }

    #[test]
    fn cargo_with_qualifiers() {
        let p = Purl::parse("pkg:cargo/taplo-cli@0.9.3?features=lsp&locked=true").unwrap();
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
        let encoded = Purl::parse("pkg:npm/%40tailwindcss/language-server@0.0.27").unwrap();
        assert_eq!(encoded.kind, "npm");
        assert_eq!(encoded.namespace.as_deref(), Some("@tailwindcss"));
        assert_eq!(encoded.name, "language-server");
        assert_eq!(encoded.version.as_deref(), Some("0.0.27"));

        let unencoded = Purl::parse("pkg:npm/@vue/language-server@2.0.28").unwrap();
        assert_eq!(unencoded.namespace.as_deref(), Some("@vue"));
        assert_eq!(unencoded.name, "language-server");
        assert_eq!(unencoded.version.as_deref(), Some("2.0.28"));

        let unversioned = Purl::parse("pkg:npm/@vue/language-server").unwrap();
        assert_eq!(unversioned.namespace.as_deref(), Some("@vue"));
        assert_eq!(unversioned.name, "language-server");
        assert_eq!(unversioned.version, None);
    }

    #[test]
    fn rejects_garbage() {
        assert!(Purl::parse("rust-analyzer").is_none());
        assert!(Purl::parse("pkg:").is_none());
        assert!(Purl::parse("pkg:golang/-toolexec=sh").is_none());
        assert!(Purl::parse("pkg:cargo/--git=https://evil.example/repo").is_none());
        assert!(Purl::parse("pkg:pypi/--index-url=https://evil.example").is_none());
        assert!(Purl::parse("pkg:npm/foo@1.0.0#../../escape").is_none());
    }
}
