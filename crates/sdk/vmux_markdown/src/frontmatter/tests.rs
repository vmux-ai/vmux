use super::*;

#[test]
fn parses_frontmatter_boundaries_title_tags_and_body_offset() {
    let text = "---\ntitle: \"Page title\"\ntags: [#one]\n---\n\nBody\n";
    let metadata = FrontmatterMetadata::parse(text);
    assert_eq!(metadata.title, "Page title");
    assert_eq!(metadata.title_line, Some(1));
    assert_eq!(metadata.properties.len(), 2);
    assert_eq!(metadata.properties[1].kind, PropertyKind::Tags);
    assert_eq!(metadata.properties[1].values, ["one"]);
    assert_eq!(text.get(metadata.body_offset..), Some("\nBody\n"));
}

#[test]
fn parses_quoted_titles_and_alias_lists_without_splitting_commas() {
    let text = "---\ntitle: \"Research, Notes\"\naliases:\n  - RN\n  - \"Reading Notes\"\n---\n";
    let metadata = FrontmatterMetadata::parse(text);
    assert_eq!(metadata.title, "Research, Notes");
    assert_eq!(metadata.aliases, ["RN", "Reading Notes"]);
}

#[test]
fn inline_list_title_keeps_title_source_line() {
    let metadata = FrontmatterMetadata::parse("---\nstatus: draft\ntitle: [Primary, Alias]\n---\n");
    assert_eq!(metadata.title, "Primary");
    assert_eq!(metadata.title_line, Some(2));
}

#[test]
fn ignores_incomplete_or_missing_frontmatter() {
    assert_eq!(
        FrontmatterMetadata::parse("# Title\n"),
        FrontmatterMetadata::default()
    );
    assert_eq!(
        FrontmatterMetadata::parse("---\ntitle: Missing close\n"),
        FrontmatterMetadata::default()
    );
}

#[test]
fn parses_typed_properties_and_malformed_yaml_safely() {
    let metadata = FrontmatterMetadata::parse(
        "---\npublished: true\nrating: 4.5\ndue: 2026-07-25\nrelated: '[[Roadmap]]'\npeople:\n  - Ada\n  - Lin\n---\n",
    );
    let kinds: Vec<_> = metadata
        .properties
        .iter()
        .map(|property| property.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            PropertyKind::Checkbox,
            PropertyKind::Number,
            PropertyKind::Date,
            PropertyKind::Link,
            PropertyKind::List,
        ]
    );
    assert_eq!(metadata.properties[4].values, ["Ada", "Lin"]);

    let broken = "---\ntitle: [unterminated\n---\n\nBody\n";
    let fallback = FrontmatterMetadata::parse(broken);
    assert!(fallback.properties.is_empty());
    assert_eq!(broken.get(fallback.body_offset..), Some("\nBody\n"));
    assert_eq!(
        FrontmatterSlot::from((&fallback, "title")),
        FrontmatterSlot::Uneditable
    );

    let flow = "---\n{title: Old, aliases: [Alias]}\n---\n\nBody\n";
    let flow_meta = FrontmatterMetadata::parse(flow);
    assert_eq!(flow_meta.title, "Old");
    assert_eq!(flow_meta.aliases, ["Alias"]);
    assert_eq!(
        FrontmatterSlot::from((&flow_meta, "title")),
        FrontmatterSlot::Uneditable
    );
    assert_eq!(
        FrontmatterSlot::from((&flow_meta, "aliases")),
        FrontmatterSlot::Uneditable
    );
}

#[test]
fn yaml_aliases_keep_subsequent_keys_aligned_and_disable_block_editing() {
    let text = "---\nbase: &b \"hello\"\ntitle: *b\nstatus: draft\n---\n";
    let metadata = FrontmatterMetadata::parse(text);
    assert!(!metadata.editable);
    assert_eq!(
        FrontmatterSlot::from((&metadata, "status")),
        FrontmatterSlot::Uneditable
    );
    let status = metadata
        .properties
        .iter()
        .find(|prop| prop.key == "status")
        .unwrap();
    assert_eq!(status.values, ["draft"]);
}

#[test]
fn escaped_quotes_inside_double_quoted_strings_do_not_break_inline_hash_tag_quoting() {
    let text = "---\ntitle: \"5\\\" screen\"\ntags: [#rust]\n---\n";
    let metadata = FrontmatterMetadata::parse(text);
    assert_eq!(metadata.title, "5\" screen");
    let tags = metadata
        .properties
        .iter()
        .find(|prop| prop.key == "tags")
        .unwrap();
    assert_eq!(tags.values, ["rust"]);
}
