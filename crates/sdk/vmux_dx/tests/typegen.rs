use vmux_dx::typegen::{ContractSchema, SourceBatch, SourceUnit, TypeScriptModule};

#[test]
fn emits_structs_with_primitives_and_containers() {
    let source = r#"
        use std::borrow::Cow;
        use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
        use std::path::PathBuf;

        #[derive(Serialize)]
        pub struct WorkspaceSnapshot<'a> {
            pub active: bool,
            pub count: usize,
            pub score: f64,
            pub title: String,
            pub slice_label: &'a str,
            pub root: PathBuf,
            pub borrowed: Cow<'a, str>,
            pub unit_marker: (),
            pub maybe_tag: Option<String>,
            pub items: Vec<u32>,
            pub fixed: [i32; 4],
            pub unique_ids: HashSet<String>,
            pub ordered_ids: BTreeSet<u64>,
            pub labels: HashMap<String, String>,
            pub scores: BTreeMap<String, f32>,
            pub range: (u32, u32),
            pub boxed: Box<Option<bool>>,
        }
    "#;

    let dts = TypeScriptModule::try_from(source)
        .expect("typegen succeeds")
        .content;

    assert_eq!(
        dts,
        concat!(
            "export interface WorkspaceSnapshot {\n",
            "  active: boolean;\n",
            "  count: number;\n",
            "  score: number;\n",
            "  title: string;\n",
            "  slice_label: string;\n",
            "  root: string;\n",
            "  borrowed: string;\n",
            "  unit_marker: null;\n",
            "  maybe_tag: string | null;\n",
            "  items: number[];\n",
            "  fixed: number[];\n",
            "  unique_ids: string[];\n",
            "  ordered_ids: number[];\n",
            "  labels: Record<string, string>;\n",
            "  scores: Record<string, number>;\n",
            "  range: [number, number];\n",
            "  boxed: boolean | null;\n",
            "}\n",
        )
    );
}

#[test]
fn applies_serde_rename_all_rename_skip_transparent_and_flatten() {
    let source = r#"
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        pub struct UserProfile {
            pub user_id: String,
            #[serde(rename = "display-name")]
            pub full_name: String,
            #[serde(skip)]
            pub internal_secret: String,
            #[serde(skip_serializing_if = "Option::is_none")]
            pub avatar_url: Option<String>,
        }

        #[derive(Serialize)]
        #[serde(transparent)]
        pub struct SessionId(pub String);

        #[derive(Serialize)]
        pub struct AuditMeta {
            pub created_at: u64,
        }

        #[derive(Serialize)]
        #[serde(rename_all = "kebab-case")]
        pub struct AuditedRecord {
            pub record_id: SessionId,
            #[serde(flatten)]
            pub meta: AuditMeta,
        }

        #[derive(Serialize)]
        #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
        pub enum Severity {
            LowPriority,
            HighPriority,
        }

        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        pub struct PascalRecord {
            pub first_name: String,
        }

        #[derive(Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum SnakeKind {
            HttpServer,
            LocalFile,
        }
    "#;

    let dts = TypeScriptModule::try_from(source)
        .expect("typegen succeeds")
        .content;

    assert!(dts.contains("export interface UserProfile {\n  userId: string;\n  \"display-name\": string;\n  avatarUrl?: string | null;\n}\n"));
    assert!(!dts.contains("internal_secret"));
    assert!(!dts.contains("internalSecret"));
    assert!(dts.contains("export type SessionId = string;\n"));
    assert!(
        dts.contains("export type AuditedRecord = { \"record-id\": SessionId } & AuditMeta;\n")
    );
    assert!(dts.contains("export type Severity = \"LOW_PRIORITY\" | \"HIGH_PRIORITY\";\n"));
    assert!(dts.contains("export interface PascalRecord {\n  FirstName: string;\n}\n"));
    assert!(dts.contains("export type SnakeKind = \"http_server\" | \"local_file\";\n"));
}

#[test]
fn emits_unit_external_internal_adjacent_and_untagged_enums() {
    let source = r#"
        #[derive(Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Status {
            Idle,
            Running,
        }

        #[derive(Serialize)]
        pub enum ExternalEvent {
            Reset,
            Count(u32),
            Pair(u32, String),
            Moved { x: f32, y: f32 },
        }

        #[derive(Serialize)]
        #[serde(tag = "type", rename_all = "camelCase")]
        pub enum InternalEvent {
            Idle,
            Loading { progress_pct: f32 },
            Wrapped(Payload),
        }

        #[derive(Serialize)]
        pub struct Payload {
            pub id: String,
        }

        #[derive(Serialize)]
        #[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
        pub enum AdjacentFrame<S, U> {
            Empty,
            Snapshot(S),
            Updates(Vec<U>),
            Error { message: String },
        }

        #[derive(Serialize)]
        #[serde(untagged)]
        pub enum UntaggedValue {
            Null,
            Text(String),
            Coords { x: f64, y: f64 },
            Pair(u32, bool),
        }
    "#;

    let dts = TypeScriptModule::try_from(source)
        .expect("typegen succeeds")
        .content;

    assert!(dts.contains("export type Status = \"idle\" | \"running\";\n"));
    assert!(dts.contains(concat!(
        "export type ExternalEvent =\n",
        "  | \"Reset\"\n",
        "  | { Count: number }\n",
        "  | { Pair: [number, string] }\n",
        "  | { Moved: { x: number; y: number } };\n",
    )));
    assert!(dts.contains(concat!(
        "export type InternalEvent =\n",
        "  | { type: \"idle\" }\n",
        "  | { type: \"loading\"; progress_pct: number }\n",
        "  | { type: \"wrapped\" } & Payload;\n",
    )));
    assert!(dts.contains(concat!(
        "export type AdjacentFrame<S, U> =\n",
        "  | { kind: \"empty\" }\n",
        "  | { kind: \"snapshot\"; payload: S }\n",
        "  | { kind: \"updates\"; payload: U[] }\n",
        "  | { kind: \"error\"; payload: { message: string } };\n",
    )));
    assert!(dts.contains(concat!(
        "export type UntaggedValue =\n",
        "  | null\n",
        "  | string\n",
        "  | { x: number; y: number }\n",
        "  | [number, boolean];\n",
    )));
}

#[test]
fn emits_vmux_ui_event_map_and_ui_state_map() {
    let source = r#"
        #[vmux_api::ui_event("todo.add")]
        pub struct AddTodoRequest {
            pub title: String,
        }

        #[ui_event(id = "todo.toggle")]
        pub struct ToggleTodoRequest {
            pub id: u64,
        }

        #[vmux_api::ui_event(Eq, version = 2)]
        pub struct PaneFocusRequest {
            pub pane_id: String,
        }

        #[vmux_api::ui_event]
        pub struct ResetViewRequest;

        #[vmux_api::ui_event("filter.change")]
        #[serde(rename_all = "snake_case")]
        pub enum FilterChangeEvent {
            All,
            Active,
            Completed,
        }

        #[vmux_api::ui_state(Default)]
        pub struct TodoState {
            pub items: Vec<String>,
        }
    "#;

    let schema = ContractSchema::try_from(source).expect("extract schema");
    assert_eq!(schema.ui_events.len(), 5);
    assert_eq!(schema.ui_states.len(), 1);

    let dts = schema.to_string();
    assert!(dts.contains("export type ResetViewRequest = null;\n"));
    assert!(dts.contains(concat!(
        "export interface VmuxUiEventMap {\n",
        "  \"filter.change\": FilterChangeEvent;\n",
        "  \"pane_focus@2\": PaneFocusRequest;\n",
        "  \"reset_view@1\": ResetViewRequest;\n",
        "  \"todo.add\": AddTodoRequest;\n",
        "  \"todo.toggle\": ToggleTodoRequest;\n",
        "}\n",
    )));
    assert!(dts.contains(concat!(
        "export interface VmuxUiStateMap {\n",
        "  \"todo_state@1\": TodoState;\n",
        "}\n",
    )));
}

#[test]
fn output_is_byte_for_byte_deterministic_across_input_order() {
    let file_a = r#"
        #[vmux_api::ui_event("z.action")]
        pub struct ZebraRequest {
            pub z: bool,
        }

        #[derive(Serialize)]
        pub struct Beta {
            pub id: u32,
        }
    "#;
    let file_b = r#"
        #[vmux_api::ui_event("a.action")]
        pub struct AlphaRequest {
            pub a: String,
        }

        #[derive(Serialize)]
        pub struct Alpha {
            pub name: String,
        }
    "#;

    let forward = TypeScriptModule::try_from(SourceBatch::from(vec![
        SourceUnit {
            name: "a.rs".into(),
            source: file_a.into(),
        },
        SourceUnit {
            name: "b.rs".into(),
            source: file_b.into(),
        },
    ]))
    .expect("forward batch");
    let reversed = TypeScriptModule::try_from(SourceBatch::from(vec![
        SourceUnit {
            name: "b.rs".into(),
            source: file_b.into(),
        },
        SourceUnit {
            name: "a.rs".into(),
            source: file_a.into(),
        },
    ]))
    .expect("reversed batch");

    assert_eq!(forward.content, reversed.content);
    let alpha_pos = forward.content.find("export interface Alpha {").unwrap();
    let beta_pos = forward.content.find("export interface Beta {").unwrap();
    let zebra_pos = forward
        .content
        .find("export interface ZebraRequest {")
        .unwrap();
    assert!(alpha_pos < beta_pos);
    assert!(beta_pos < zebra_pos);
}

#[test]
fn ignores_non_serializable_and_cfg_test_items_and_reports_errors() {
    let source = r#"
        pub struct InternalOnly {
            pub count: usize,
        }

        #[derive(Serialize)]
        pub struct Exported {
            pub ok: bool,
        }

        #[cfg(test)]
        mod tests {
            #[derive(Serialize)]
            pub struct TestOnlyFixture {
                pub secret: String,
            }
        }
    "#;

    let dts = TypeScriptModule::try_from(source)
        .expect("valid source")
        .content;
    assert!(dts.contains("export interface Exported"));
    assert!(!dts.contains("InternalOnly"));
    assert!(!dts.contains("TestOnlyFixture"));

    let syntax_err = ContractSchema::try_from("pub struct Broken {").unwrap_err();
    assert!(syntax_err.to_string().contains("failed to parse"));

    let bad_case = ContractSchema::try_from(
        r#"
        #[derive(Serialize)]
        #[serde(rename_all = "unknownCase")]
        pub struct BadCase {
            pub x: u32,
        }
        "#,
    )
    .unwrap_err();
    assert!(bad_case.to_string().contains("unknownCase"));
}

#[test]
fn real_vmux_api_sources_extract_cleanly() {
    let batch = SourceBatch::from(vec![
        SourceUnit {
            name: "crates/sdk/vmux_api/src/bookmark.rs".into(),
            source: include_str!("../../vmux_api/src/bookmark.rs").into(),
        },
        SourceUnit {
            name: "crates/sdk/vmux_api/src/editor.rs".into(),
            source: include_str!("../../vmux_api/src/editor.rs").into(),
        },
        SourceUnit {
            name: "crates/sdk/vmux_ecs/src/channel/wire/ui_state.rs".into(),
            source: include_str!("../../vmux_ecs/src/channel/wire/ui_state.rs").into(),
        },
    ]);

    let schema = ContractSchema::try_from(&batch).expect("parse real vmux_api files");
    let dts = schema.to_string();

    assert!(schema.types.contains_key("BookmarkRow"));
    assert!(schema.types.contains_key("BookmarkOpenRequest"));
    assert!(schema.types.contains_key("SmartBookmarkFolder"));
    assert!(schema.types.contains_key("KeymapKind"));
    assert!(schema.types.contains_key("WordWrap"));
    assert!(schema.types.contains_key("UiStateFrame"));
    assert!(!schema.types.contains_key("TestSnapshot"));
    assert!(!schema.types.contains_key("TreeWidth"));

    assert!(
        dts.contains(
            "export type SmartBookmarkFolder = \"projects\" | \"knowledge\" | \"tools\";\n"
        )
    );
    assert!(dts.contains("export type KeymapKind = \"standard\" | \"vim\";\n"));
    assert!(
        dts.contains(
            "export type WordWrap = \"off\" | \"on\" | \"wordWrapColumn\" | \"bounded\";\n"
        )
    );
    assert!(dts.contains(concat!(
        "export type UiStateFrame<S, U> =\n",
        "  | { kind: \"snapshot\"; payload: S }\n",
        "  | { kind: \"updates\"; payload: U[] };\n",
    )));
    assert!(dts.contains("\"bookmark_open@1\": BookmarkOpenRequest;\n"));
    assert!(dts.contains("\"bookmark_toggle@1\": BookmarkToggleRequest;\n"));
}
