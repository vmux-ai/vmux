#![cfg(feature = "manifest")]

use std::collections::BTreeMap;
use std::fs;

use serde::Deserialize;
use vmux_manifest::cli::CliProviders;
use vmux_manifest::manifest::{FeatureManifest, ManifestLocation, ParsedManifestSection};

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct SectionConfig {
    enabled: bool,
    #[serde(default)]
    label: Option<String>,
}

#[test]
fn implicit_some_manifest_parses_identically_to_explicit_some() {
    let explicit = FeatureManifest::try_from(
        r#"(
            metadata: Some((
                id: "example",
                version: "1.0.0",
            )),
            flags: [(
                key: "example.live",
                type: Boolean,
                class: Release,
                default: true,
                lifecycle: Temporary,
                owner: "vmux",
                expiry: Some("2027-01-01T00:00:00Z"),
                offline: RetainOff,
            )],
            pages: [(
                url: "vmux://example/",
                title: "Example",
                bookmark: Some(10),
                placement: Some((
                    group: "files",
                    split: Some((
                        anchor_group: "files",
                        allowed_groups: ["files"],
                        axis: Row,
                    )),
                )),
            )],
            tools: [(
                name: "example_run",
                description: "Run example",
                input_schema: (type: Object),
                group: Some("example"),
            )],
            cli: Some((
                default: Some("app.open"),
                providers: Some({"example": (enabled: true, label: Some("demo"))}),
            )),
            policy: Some((enabled: true, label: Some("strict"))),
            settings: Some((enabled: true, label: Some("light"))),
            session: Some((enabled: true, label: Some("main"))),
        )"#,
    )
    .unwrap();

    let implicit = FeatureManifest::try_from(
        r#"(
            metadata: (
                id: "example",
                version: "1.0.0",
            ),
            flags: [(
                key: "example.live",
                default: true,
                owner: "vmux",
                expiry: "2027-01-01T00:00:00Z",
                offline: RetainOff,
            )],
            pages: [(
                url: "vmux://example/",
                title: "Example",
                bookmark: 10,
                placement: (
                    group: "files",
                    split: (
                        anchor_group: "files",
                        allowed_groups: ["files"],
                        axis: Row,
                    ),
                ),
            )],
            tools: [(
                name: "example_run",
                description: "Run example",
                input_schema: (type: Object),
                group: "example",
            )],
            cli: (
                default: "app.open",
                providers: {"example": (enabled: true, label: "demo")},
            ),
            policy: (enabled: true, label: "strict"),
            settings: (enabled: true, label: "light"),
            session: (enabled: true, label: "main"),
        )"#,
    )
    .unwrap();

    assert_eq!(
        explicit.metadata.as_ref().map(|m| (&m.id, &m.version)),
        implicit.metadata.as_ref().map(|m| (&m.id, &m.version))
    );
    assert_eq!(explicit.flags[0].expiry, implicit.flags[0].expiry);
    assert_eq!(explicit.pages[0].bookmark, implicit.pages[0].bookmark);
    assert_eq!(
        explicit.pages[0].placement.as_ref().map(|p| &p.group),
        implicit.pages[0].placement.as_ref().map(|p| &p.group)
    );
    assert_eq!(explicit.tools[0].group, implicit.tools[0].group);
    assert_eq!(
        explicit.cli.as_ref().unwrap().default,
        implicit.cli.as_ref().unwrap().default
    );
    assert_eq!(
        CliProviders::<BTreeMap<String, SectionConfig>>::try_from(explicit.cli.as_ref().unwrap())
            .unwrap()
            .0,
        CliProviders::<BTreeMap<String, SectionConfig>>::try_from(implicit.cli.as_ref().unwrap())
            .unwrap()
            .0
    );
    assert_eq!(
        ParsedManifestSection::<SectionConfig>::try_from(&explicit.policy)
            .unwrap()
            .0,
        ParsedManifestSection::<SectionConfig>::try_from(&implicit.policy)
            .unwrap()
            .0
    );
    assert_eq!(
        ParsedManifestSection::<SectionConfig>::try_from(&explicit.settings)
            .unwrap()
            .0,
        ParsedManifestSection::<SectionConfig>::try_from(&implicit.settings)
            .unwrap()
            .0
    );
    assert_eq!(
        ParsedManifestSection::<SectionConfig>::try_from(&explicit.session)
            .unwrap()
            .0,
        ParsedManifestSection::<SectionConfig>::try_from(&implicit.session)
            .unwrap()
            .0
    );

    let none_sections =
        FeatureManifest::try_from("(cli: None, policy: None, settings: None, session: None)")
            .unwrap();
    assert!(none_sections.cli.is_none());
    assert_eq!(
        ParsedManifestSection::<SectionConfig>::try_from(&none_sections.policy)
            .unwrap()
            .0,
        None
    );
    assert_eq!(
        ParsedManifestSection::<SectionConfig>::try_from(&none_sections.settings)
            .unwrap()
            .0,
        None
    );
    assert_eq!(
        ParsedManifestSection::<SectionConfig>::try_from(&none_sections.session)
            .unwrap()
            .0,
        None
    );
}

#[test]
fn crate_manifest_discovery_supports_vmux_and_feature_ron_and_rejects_duplicates() {
    for relative in ["vmux.ron", "src/vmux.ron", "feature.ron", "src/feature.ron"] {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&target, "()").unwrap();
        let discovered = ManifestLocation::try_from(dir.path()).unwrap();
        assert_eq!(discovered.0, Some(target));
    }

    let empty = tempfile::tempdir().unwrap();
    assert_eq!(ManifestLocation::try_from(empty.path()).unwrap().0, None);

    let nested_sub = tempfile::tempdir().unwrap();
    fs::create_dir_all(nested_sub.path().join("src/ci")).unwrap();
    fs::write(nested_sub.path().join("src/feature.ron"), "()").unwrap();
    fs::write(nested_sub.path().join("src/ci/feature.ron"), "()").unwrap();
    assert_eq!(
        ManifestLocation::try_from(nested_sub.path()).unwrap().0,
        Some(nested_sub.path().join("src/feature.ron"))
    );

    for (first, second) in [
        ("vmux.ron", "feature.ron"),
        ("vmux.ron", "src/feature.ron"),
        ("src/vmux.ron", "feature.ron"),
        ("src/vmux.ron", "src/feature.ron"),
        ("vmux.ron", "src/vmux.ron"),
        ("feature.ron", "src/feature.ron"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        for relative in [first, second] {
            let target = dir.path().join(relative);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&target, "()").unwrap();
        }
        let error = ManifestLocation::try_from(dir.path()).unwrap_err();
        assert!(
            error.contains("duplicate crate manifests"),
            "expected duplicate error for ({first}, {second}), got: {error}"
        );
    }
}
