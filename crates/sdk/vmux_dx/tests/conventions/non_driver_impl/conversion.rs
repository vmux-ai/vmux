use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

use super::cross_file::{TypeOwnerKey, owner_key, resolve_owner_file};
use super::{
    InherentImplStats, ParsedFileImpls, Workspace, crate_dir_of, format_digest_prefix,
    is_driver_source, load_base_crates_files, parse_file_impls, parsed_crate_fixture,
    read_git_blobs, resolve_base_ref, walk_production_sources,
};

const CONVERSION_IMPL_BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/lints/conversion_impl.baseline";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ConversionMethodKey {
    owner: TypeOwnerKey,
    method: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ConversionMethodSummary {
    lines: usize,
    fingerprint: String,
}

#[derive(Default)]
struct ConversionMethodAccumulator {
    lines: usize,
    file_fingerprints: BTreeMap<String, String>,
}

#[test]
fn non_driver_conversion_impls_do_not_grow_beyond_merge_base() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let base_ref = resolve_base_ref(&root);
    let mut crates: BTreeMap<String, BTreeMap<String, ParsedFileImpls>> = BTreeMap::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let crate_dir = crate_dir_of(&rel);
        let parsed = parse_file_impls(&file, is_driver_source(rel_path));
        crates.entry(crate_dir).or_default().insert(rel, parsed);
    });

    let mut current_by_crate = BTreeMap::new();
    let mut crates_needing_base = BTreeSet::new();
    for (crate_dir, files) in &crates {
        let methods = collect_crate_conversion_methods(crate_dir, files);
        if !methods.is_empty() {
            crates_needing_base.insert(crate_dir.clone());
        }
        current_by_crate.insert(crate_dir.clone(), methods);
    }

    let base_crates = load_base_crates_files(&root, &base_ref, &crates_needing_base);
    let mut violations = Vec::new();
    for crate_dir in &crates_needing_base {
        let base_methods = base_crates
            .get(crate_dir)
            .map(|files| collect_crate_conversion_methods(crate_dir, files))
            .unwrap_or_default();
        if let Some(current_methods) = current_by_crate.get(crate_dir) {
            for (key, summary) in current_methods {
                if let Some(error) = evaluate_conversion_method(key, summary, base_methods.get(key))
                {
                    violations.push(error);
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "inherent encode/decode/into_*/to_* methods outside src/driver.rs or src/driver/ must use From/TryFrom/Display/FromStr, Reflect/codec registries, or private Bevy systems:\n{}",
        violations.join("\n")
    );
}

#[test]
fn conversion_impl_baseline_is_sorted_valid_and_never_grows() {
    let root = Workspace::current().0;
    let baseline_path = root.join(CONVERSION_IMPL_BASELINE_REL_PATH);
    let current_text = std::fs::read_to_string(&baseline_path)
        .expect("crates/sdk/vmux_dx/lints/conversion_impl.baseline must exist");
    let current = parse_conversion_baseline(&current_text).expect("valid conversion_impl.baseline");
    let base_ref = resolve_base_ref(&root);
    let blobs = read_git_blobs(
        &root,
        &base_ref,
        &[CONVERSION_IMPL_BASELINE_REL_PATH.to_string()],
    );
    if let Some(base_text) = blobs.get(CONVERSION_IMPL_BASELINE_REL_PATH) {
        let base =
            parse_conversion_baseline(base_text).expect("valid base conversion_impl.baseline");
        let added: Vec<_> = current.difference(&base).cloned().collect();
        assert!(
            added.is_empty(),
            "conversion_impl.baseline is frozen and may only shrink; remove newly added entries:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn conversion_impl_audit_rejects_new_methods_and_allows_traits_and_system_params() {
    let invalid = parsed_crate_fixture(&[(
        "crates/demo/src/wire.rs",
        r#"
        struct Payload(String);

        impl Payload {
            fn encode(&self) -> Vec<u8> {
                self.0.as_bytes().to_vec()
            }

            fn decode(bytes: &[u8]) -> Option<Self> {
                String::from_utf8(bytes.to_vec()).ok().map(Self)
            }

            fn into_string(self) -> String {
                self.0
            }

            fn to_header(&self) -> String {
                format!("x: {}", self.0)
            }
        }

        struct SgrMouse<'a>(&'a Payload);

        impl SgrMouse<'_> {
            fn encode_bytes(&self) -> Vec<u8> {
                self.0.0.as_bytes().to_vec()
            }
        }
        "#,
    )]);
    let collected = collect_crate_conversion_methods("crates/demo", &invalid);
    for (ty, method) in [
        ("Payload", "encode"),
        ("Payload", "decode"),
        ("Payload", "into_string"),
        ("Payload", "to_header"),
        ("SgrMouse", "encode_bytes"),
    ] {
        let key = conversion_key("crates/demo/src/wire.rs", ty, method);
        assert!(collected.contains_key(&key), "missing {ty}::{method}");
        assert!(evaluate_conversion_method(&key, &collected[&key], None).is_some());
    }

    let allowed = parsed_crate_fixture(&[
        (
            "crates/demo/src/wire.rs",
            r#"
            struct Payload(String);

            impl Payload {
                fn new(text: impl Into<String>) -> Self {
                    Self(text.into())
                }

                fn from_bytes(bytes: &[u8]) -> Option<Self> {
                    String::from_utf8(bytes.to_vec()).ok().map(Self)
                }

                fn with_suffix(mut self, suffix: &str) -> Self {
                    self.0.push_str(suffix);
                    self
                }
            }

            impl From<Payload> for String {
                fn from(value: Payload) -> Self {
                    value.0
                }
            }

            impl TryFrom<&[u8]> for Payload {
                type Error = &'static str;

                fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
                    std::str::from_utf8(bytes)
                        .map(|text| Self(text.to_owned()))
                        .map_err(|_| "utf8")
                }
            }

            #[derive(SystemParam)]
            struct PayloadParam<'w, 's> {
                items: Query<'w, 's, &'static Payload>,
            }

            impl PayloadParam<'_, '_> {
                fn encode_all(&self) -> Vec<String> {
                    Vec::new()
                }
            }

            #[cfg(test)]
            mod tests {
                use super::Payload;

                impl Payload {
                    fn encode_test(&self) -> Vec<u8> {
                        Vec::new()
                    }
                }
            }
            "#,
        ),
        (
            "crates/demo/src/driver/io.rs",
            r#"
            struct SocketFrame(Vec<u8>);

            impl SocketFrame {
                fn encode(&self) -> &[u8] {
                    &self.0
                }
            }
            "#,
        ),
    ]);
    assert!(collect_crate_conversion_methods("crates/demo", &allowed).is_empty());
}

#[test]
fn conversion_impl_ratchet_allows_unchanged_or_shrinking_legacy_and_rejects_growth() {
    let base_files = parsed_crate_fixture(&[(
        "crates/demo/src/wire.rs",
        r#"
        struct LegacyWire(String);

        impl LegacyWire {
            fn encode(&self) -> Vec<u8> {
                let bytes = self.0.as_bytes();
                bytes.to_vec()
            }
        }
        "#,
    )]);
    let shrunk_files = parsed_crate_fixture(&[(
        "crates/demo/src/wire.rs",
        r#"
        struct LegacyWire(String);

        impl LegacyWire {
            fn encode(&self) -> Vec<u8> {
                self.0.as_bytes().to_vec()
            }
        }
        "#,
    )]);
    let grown_files = parsed_crate_fixture(&[(
        "crates/demo/src/wire.rs",
        r#"
        struct LegacyWire(String);

        impl LegacyWire {
            fn encode(&self) -> Vec<u8> {
                let mut out = Vec::new();
                out.extend_from_slice(self.0.as_bytes());
                out
            }
        }
        "#,
    )]);
    let key = conversion_key("crates/demo/src/wire.rs", "LegacyWire", "encode");
    let base = collect_crate_conversion_methods("crates/demo", &base_files);
    let shrunk = collect_crate_conversion_methods("crates/demo", &shrunk_files);
    let grown = collect_crate_conversion_methods("crates/demo", &grown_files);
    assert!(evaluate_conversion_method(&key, &base[&key], base.get(&key)).is_none());
    assert!(evaluate_conversion_method(&key, &shrunk[&key], base.get(&key)).is_none());
    assert!(evaluate_conversion_method(&key, &grown[&key], base.get(&key)).is_some());
}

#[test]
fn conversion_impl_baseline_parser_rejects_unsorted_duplicate_and_malformed_entries() {
    let valid = "conversion_impl|a::Foo::encode\nconversion_impl|b::Bar::into_inner\n";
    assert_eq!(parse_conversion_baseline(valid).unwrap().len(), 2);
    assert!(parse_conversion_baseline("ref_wrapper|a::Foo\n").is_err());
    assert!(
        parse_conversion_baseline(
            "conversion_impl|b::Bar::encode\nconversion_impl|a::Foo::encode\n"
        )
        .is_err()
    );
    assert!(
        parse_conversion_baseline(
            "conversion_impl|a::Foo::encode\nconversion_impl|a::Foo::encode\n"
        )
        .is_err()
    );
}

fn conversion_key(owner: &str, type_name: &str, method: &str) -> ConversionMethodKey {
    ConversionMethodKey {
        owner: owner_key(owner, type_name),
        method: method.to_string(),
    }
}

fn collect_crate_conversion_methods(
    crate_dir: &str,
    files: &BTreeMap<String, ParsedFileImpls>,
) -> BTreeMap<ConversionMethodKey, ConversionMethodSummary> {
    let mut defs_by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (rel, parsed) in files {
        for type_name in &parsed.defined_types {
            defs_by_type
                .entry(type_name.clone())
                .or_default()
                .insert(rel.clone());
        }
    }

    let mut exempt_owners = BTreeSet::new();
    for (rel, parsed) in files {
        for type_name in &parsed.exempt_conversion_types {
            let owner = resolve_owner_file(
                crate_dir,
                rel,
                type_name,
                parsed.explicit_remote.contains(type_name),
                &defs_by_type,
            );
            exempt_owners.insert(owner_key(&owner, type_name));
        }
    }

    let mut grouped: BTreeMap<ConversionMethodKey, ConversionMethodAccumulator> = BTreeMap::new();
    for (rel, parsed) in files {
        if parsed.is_driver {
            continue;
        }
        for (type_name, methods) in &parsed.conversion_methods {
            let owner = resolve_owner_file(
                crate_dir,
                rel,
                type_name,
                parsed.explicit_remote.contains(type_name),
                &defs_by_type,
            );
            if files.get(&owner).is_some_and(|file| file.is_driver) {
                continue;
            }
            let type_key = owner_key(&owner, type_name);
            if exempt_owners.contains(&type_key) {
                continue;
            }
            for (method_name, stat) in methods {
                let key = ConversionMethodKey {
                    owner: type_key.clone(),
                    method: method_name.clone(),
                };
                record_conversion_stat(grouped.entry(key).or_default(), rel, stat);
            }
        }
    }

    grouped
        .into_iter()
        .map(|(key, acc)| {
            let mut hasher = Sha256::new();
            for (file, fp) in &acc.file_fingerprints {
                hasher.update(file.as_bytes());
                hasher.update(b":");
                hasher.update(fp.as_bytes());
                hasher.update(b"\n");
            }
            let summary = ConversionMethodSummary {
                lines: acc.lines,
                fingerprint: format_digest_prefix(&hasher.finalize()),
            };
            (key, summary)
        })
        .collect()
}

fn record_conversion_stat(
    acc: &mut ConversionMethodAccumulator,
    rel: &str,
    stat: &InherentImplStats,
) {
    acc.lines += stat.lines;
    acc.file_fingerprints
        .insert(rel.to_string(), stat.fingerprint.clone());
}

fn evaluate_conversion_method(
    key: &ConversionMethodKey,
    current: &ConversionMethodSummary,
    base: Option<&ConversionMethodSummary>,
) -> Option<String> {
    if let Some(base) = base {
        let unchanged = base.fingerprint == current.fingerprint;
        let shrank = current.lines < base.lines;
        if unchanged || shrank {
            return None;
        }
    }
    Some(format!(
        "{} (`{}::{}`): inherent conversion/codec method has {} production token lines (use From/TryFrom/Display/FromStr, Reflect/codec registries, or private Bevy systems)",
        key.owner.owner, key.owner.type_name, key.method, current.lines,
    ))
}

fn parse_conversion_baseline(content: &str) -> Result<BTreeSet<String>, String> {
    let mut entries = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for (index, raw) in content.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if !line.starts_with("conversion_impl|") {
            return Err(format!(
                "line {}: invalid conversion_impl.baseline entry `{line}`",
                index + 1
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: conversion_impl.baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        entries.insert(line.to_string());
    }
    Ok(entries)
}
