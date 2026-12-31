mod timestamp_tests {
    use super::super::*;
    use vmux_markdown::HtmlRenderer;

    #[test]
    fn message_timestamp_is_local_clock_time() {
        let timestamp =
            Option::<String>::from(MessageTimestamp(1_788_979_740_000)).expect("timestamp");

        assert_eq!(timestamp.len(), 5);
        assert_eq!(timestamp.as_bytes()[2], b':');
        assert!(!timestamp.contains('-'));
    }

    #[test]
    fn missing_message_timestamp_stays_hidden() {
        assert_eq!(Option::<String>::from(MessageTimestamp(0)), None);
    }

    #[test]
    fn streaming_markdown_animates_each_new_word() {
        let html = String::from(HtmlRenderer {
            source: "Hello brave world",
            previous: Some("Hello "),
            plain_text: false,
        });

        assert_eq!(html.matches("chat-stream-word").count(), 2);
        assert!(html.contains("Hello "));
        assert!(html.contains("brave"));
        assert!(html.contains("world"));
    }

    #[test]
    fn streaming_markdown_keeps_existing_words_stable() {
        let html = String::from(HtmlRenderer {
            source: "One two three",
            previous: Some("One two"),
            plain_text: false,
        });

        assert_eq!(html.matches("chat-stream-word").count(), 1);
        assert!(html.contains("One two "));
    }
}

mod disclosure_tests {
    use super::super::super::FilePlacement;
    use super::super::block::{
        NestedToolResult, NestedToolResultProps, OutputPreview, StandaloneToolResult,
        StandaloneToolResultProps,
    };
    use super::super::subagent::{ToolChildCall, ToolChildCallProps};
    use super::super::tool::{
        FileReference, FinishedToolCalls, FinishedToolCallsProps, ToolCall, ToolCallProps,
        ToolFileLink, ToolFileLinkProps,
    };
    use super::super::turn::TurnViewProps;
    use super::super::*;
    use dioxus::core::{AttributeValue, Mutation};
    use dioxus::prelude::Event as UiEvent;
    use dioxus_html::geometry::PixelsSize;
    use dioxus_html::{
        Code, EventData, Key, Location, Modifiers, SerializedHtmlEventConverter,
        SerializedKeyboardData, SerializedMouseData, SerializedResizeData,
    };
    use rkyv::rancor;
    use std::cell::RefCell;
    use std::rc::Rc;
    use vmux_api::BinEvent;
    use vmux_api::chat::{
        ChatBlock, ChatToolArguments, ChatToolCall, ChatToolChildCall, ChatToolKind, ChatTurn,
        ChatTurnRow,
    };
    use vmux_api::command_bar::OpenRequest;
    use vmux_api::open_target::{OpenTarget, PaneDirection, PaneOpenMode, PaneTarget};
    use vmux_api::protocol::AgentPromptComposition;
    use vmux_ui::transport::{HostBinding, PageHost};

    #[component]
    fn VideoAttachmentFixture() -> Element {
        rsx! { UserAttachment {
            attachment: ChatAttachment {
                path: "/tmp/clip.mov".into(),
                name: "clip.mov".into(),
                mime_type: "video/mp4".into(),
                media_url: "http://127.0.0.1:12345/capability".into(),
                ..Default::default()
            },
            onload: move |_| {},
        } }
    }

    #[test]
    fn video_attachment_has_a_preview_play_button_and_no_autoplay() {
        let mut dom = VirtualDom::new(VideoAttachmentFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("<video"));
        assert!(html.contains("src=\"http://127.0.0.1:12345/capability#t=0.001\""));
        assert!(html.contains(&translate("agent-video-play")));
        assert!(!html.contains("autoplay"));
    }

    #[component]
    fn PastedVideoFixture() -> Element {
        rsx! { ChatItemRow {
            absolute_index: 0,
            item: ChatItem::User { event_id: String::new(), text: r"inspect /tmp/Screen\ Recording.mov".into(), context: None, attachments: Vec::new(), created_at_ms: 0 },
            agent_id: String::new(), agent_name: String::new(), agent_avatar: None, agent_color: String::new(),
            user_name: "Junichi".to_string(), user_color: "#888888".to_string(),
            on_media_load: move |_| {},
        } }
    }

    #[test]
    fn pasted_video_reserves_its_preview_before_host_hydration() {
        let mut dom = VirtualDom::new(PastedVideoFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("<video"));
        assert!(html.contains("disabled"));
        assert!(html.contains(r"inspect /tmp/Screen\ Recording.mov"));
    }

    #[derive(Default)]
    struct FileHost(
        RefCell<Vec<OpenRequest>>,
        RefCell<Vec<crate::event::ChatToolFileOpen>>,
    );

    impl FileHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let host = Rc::clone(self);
            HostBinding::from(PageHost {
                send: Box::new(move |id, bytes| {
                    if id == crate::event::ChatToolFileOpen::id() {
                        let request = rkyv::from_bytes::<
                            crate::event::ChatToolFileOpen,
                            rancor::Error,
                        >(bytes)
                        .unwrap();
                        host.0.borrow_mut().push(OpenRequest {
                            value: request.url.clone(),
                            open: request.open,
                        });
                        host.1.borrow_mut().push(request);
                    }
                    if id == OpenRequest::id() {
                        host.0
                            .borrow_mut()
                            .push(rkyv::from_bytes::<OpenRequest, rancor::Error>(bytes).unwrap());
                    }
                    Ok(())
                }),
                ..PageHost::default()
            })
        }
    }

    #[test]
    fn read_only_exploration_stays_inside_the_expandable_call_details() {
        let arguments = ChatToolArguments::Raw("cat /work/skills/caveman/SKILL.md".into());
        let mut call = VirtualDom::new_with_props(
            ToolCall,
            ToolCallProps {
                call: ChatToolCall {
                    kind: ChatToolKind::Command,
                    arguments: arguments.clone(),
                    ..Default::default()
                },
                active: false,
            },
        );
        call.rebuild_in_place();
        let mut child = VirtualDom::new_with_props(
            ToolChildCall,
            ToolChildCallProps {
                call: ChatToolChildCall {
                    kind: ChatToolKind::Command,
                    arguments,
                    ..Default::default()
                },
            },
        );
        child.rebuild_in_place();
        for dom in [&call, &child] {
            let html = dioxus_ssr::render(dom);
            let summary = html
                .split("<summary")
                .nth(1)
                .unwrap()
                .split("</summary>")
                .next()
                .unwrap();
            assert!(summary.contains(&translate("agent-tool-read-files")));
            assert!(summary.contains("caveman/SKILL.md"));
            let (details, following) = html.split_once("</details>").unwrap();
            let read = translate_with(
                "agent-tool-explore-read",
                &[("path", TranslationValue::String("caveman/SKILL.md"))],
            );
            assert!(details.contains(&read));
            assert!(!following.contains(&read));
        }
    }

    #[test]
    fn inter_agent_output_is_labelled_as_agent_message_and_keeps_its_input_expandable() {
        let input = String::from(AgentPromptComposition(
            "Review the next PR\nKeep the existing branch.",
            Some("private project instructions"),
        ));
        let content = format!(
            "<codex_delegation><source_thread_id>peer</source_thread_id><input>{input}</input></codex_delegation>"
        );
        let mut dom = VirtualDom::new_with_props(
            StandaloneToolResult,
            StandaloneToolResultProps {
                result_key: 0,
                content,
                is_error: false,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains(&translate("agent-incoming-message")));
        assert!(html.contains("Review the next PR\nKeep the existing branch."));
        assert!(!html.contains("codex_delegation"));
        assert!(!html.contains("private project instructions"));
        assert!(!html.contains("chat-user-bubble"));
    }

    #[test]
    fn output_summaries_preview_one_line_and_keep_the_full_output_expandable() {
        for error in [false, true] {
            let content = "\nFirst result\nSecond result".to_string();
            let mut nested = VirtualDom::new_with_props(
                NestedToolResult,
                NestedToolResultProps {
                    result_key: 0,
                    content: content.clone(),
                    is_error: error,
                },
            );
            nested.rebuild_in_place();
            let mut standalone = VirtualDom::new_with_props(
                StandaloneToolResult,
                StandaloneToolResultProps {
                    result_key: 0,
                    content,
                    is_error: error,
                },
            );
            standalone.rebuild_in_place();
            for dom in [&nested, &standalone] {
                let html = dioxus_ssr::render(dom);
                let summary = html
                    .split("<summary")
                    .nth(1)
                    .unwrap()
                    .split("</summary>")
                    .next()
                    .unwrap();
                assert!(summary.contains("First result"));
                assert!(!summary.contains("Second result"));
                let full = html
                    .split("<pre")
                    .nth(1)
                    .unwrap()
                    .split("</pre>")
                    .next()
                    .unwrap();
                assert!(full.contains("First result\nSecond result"));
            }
        }
        let content = "Script completed\nWall time 0.2 seconds\nOutput:\n{\"exit_code\":0,\"output\":\"Actual output\\nRemaining output\"}";
        assert_eq!(OutputPreview::from(content).0, "Actual output");
        assert_eq!(OutputPreview::from("Script completed\n\nclean").0, "clean");
        assert_eq!(
            OutputPreview::from("Script completed successfully\n\nDetails").0,
            "Script completed successfully"
        );
        assert_eq!(
            OutputPreview::from("First line\n\nSecond line").0,
            "First line"
        );
    }

    #[test]
    fn folded_reads_and_batches_keep_clickable_file_names() {
        let path = "/work/skills/caveman/SKILL.md";
        let call = ChatToolCall {
            kind: ChatToolKind::ReadFile,
            arguments: ChatToolArguments::Raw(format!(
                "text(await tools.exec_command({{cmd: \"cat {path}\"}}));"
            )),
            ..Default::default()
        };
        let mut row = VirtualDom::new_with_props(
            ToolCall,
            ToolCallProps {
                call: call.clone(),
                active: false,
            },
        );
        row.rebuild_in_place();
        let mut batch = VirtualDom::new_with_props(
            FinishedToolCalls,
            FinishedToolCallsProps {
                calls: vec![call],
                open: false,
                active: false,
                identity: String::new(),
            },
        );
        batch.rebuild_in_place();
        for dom in [&row, &batch] {
            let html = dioxus_ssr::render(dom);
            let summary = html
                .split("<summary")
                .nth(1)
                .unwrap()
                .split("</summary>")
                .next()
                .unwrap();
            assert!(summary.contains("caveman/SKILL.md"));
            assert!(summary.contains("href=\"file:///work/skills/caveman/SKILL.md\""));
        }
    }

    #[test]
    fn file_references_resolve_relative_paths_and_preserve_editor_locations() {
        let file = FileReference::from(("src/a #?.rs", "/work/p root"));
        assert_eq!(
            file.url.as_deref(),
            Some("file:///work/p%20root/src/a%20%23%3F.rs")
        );
        assert_eq!(file.label, "src/a #?.rs");
        let file = FileReference::from(("file:///work/src/main.rs#L9", "/work"));
        assert_eq!(file.url.as_deref(), Some("file:///work/src/main.rs#L9"));
        assert_eq!(file.label, "src/main.rs");
        assert!(FileReference::from(("src/main.rs", "")).url.is_none());
        assert!(
            FileReference::from(("https://example.com/main.rs", "/work"))
                .url
                .is_none()
        );
    }

    #[test]
    fn file_clicks_send_native_open_requests_without_toggling_the_disclosure() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        for (meta, shift, target) in [
            (false, false, OpenTarget::InNewStack),
            (true, false, OpenTarget::InNewStack),
            (true, true, OpenTarget::InNewTab),
        ] {
            let host = Rc::new(FileHost::default());
            let mut dom = VirtualDom::new_with_props(
                ToolFileLink,
                ToolFileLinkProps {
                    path: "/work/a #?.rs".into(),
                    read: false,
                },
            );
            dom.provide_root_context(host.binding());
            let edits = dom.rebuild_to_vec();
            let link = edits
                .edits
                .iter()
                .find_map(|edit| match edit {
                    Mutation::SetAttribute {
                        name: "href",
                        value: AttributeValue::Text(url),
                        id,
                        ..
                    } if url == "file:///work/a%20%23%3F.rs" => Some(*id),
                    _ => None,
                })
                .unwrap();
            let mut data = serde_json::to_value(SerializedMouseData::default()).unwrap();
            data["meta_key"] = meta.into();
            data["shift_key"] = shift.into();
            let mouse = serde_json::from_value::<SerializedMouseData>(data).unwrap();
            let event = UiEvent::new(EventData::Mouse(mouse).into_any(), true);
            dom.runtime().handle_event("click", event.clone(), link);
            assert!(!event.default_action_enabled());
            assert!(!event.propagates());
            let opened = host.0.borrow();
            assert_eq!(opened.len(), 1);
            assert_eq!(opened[0].value, "file:///work/a%20%23%3F.rs");
            assert_eq!(opened[0].open, if meta { Some(target) } else { None });
        }
    }

    #[component]
    fn ResponsiveFileLink() -> Element {
        let mut placement = FilePlacement::default();
        rsx! {
            main {
                onresize: move |event: UiEvent<ResizeData>| {
                    if let Ok(size) = event.data().get_content_box_size() {
                        placement.0.set(size.width);
                    }
                },
                ToolFileLink { path: "/work/main.rs" }
            }
        }
    }

    #[test]
    fn file_clicks_adapt_to_pane_resizing_and_keep_modifier_destinations() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let host = Rc::new(FileHost::default());
        let mut dom = VirtualDom::new(ResponsiveFileLink);
        dom.provide_root_context(host.binding());
        let edits = dom.rebuild_to_vec();
        let resize = edits
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if name == "resize" => Some(*id),
                _ => None,
            })
            .unwrap();
        let link = edits
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "href",
                    value: AttributeValue::Text(url),
                    id,
                    ..
                } if url == "file:///work/main.rs" => Some(*id),
                _ => None,
            })
            .unwrap();
        for (width, meta, shift, target) in [
            (800.0, false, false, OpenTarget::InNewStack),
            (
                1600.0,
                false,
                false,
                OpenTarget::InPane {
                    direction: PaneDirection::Right,
                    target: PaneTarget::Existing,
                    mode: PaneOpenMode::NewStack,
                },
            ),
            (900.0, false, false, OpenTarget::InNewStack),
            (1600.0, true, false, OpenTarget::InNewStack),
            (1600.0, true, true, OpenTarget::InNewTab),
        ] {
            let size = PixelsSize::new(width, 900.0);
            dom.runtime().handle_event(
                "resize",
                UiEvent::new(
                    EventData::Resize(SerializedResizeData::new(size, size)).into_any(),
                    true,
                ),
                resize,
            );
            dom.render_immediate_to_vec();
            let mut data = serde_json::to_value(SerializedMouseData::default()).unwrap();
            data["meta_key"] = meta.into();
            data["shift_key"] = shift.into();
            let mouse = serde_json::from_value::<SerializedMouseData>(data).unwrap();
            let event = UiEvent::new(EventData::Mouse(mouse).into_any(), true);
            dom.runtime().handle_event("click", event.clone(), link);
            assert!(!event.default_action_enabled());
            assert!(!event.propagates());
            assert_eq!(
                host.0.borrow().last().unwrap().open,
                if meta { Some(target) } else { None }
            );
            assert_eq!(host.1.borrow().last().unwrap().width, width);
        }
        assert_eq!(host.0.borrow().len(), 5);
    }

    #[test]
    fn file_context_menu_opens_the_editor_in_the_chosen_container() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        for (index, target) in [
            OpenTarget::InPane {
                direction: PaneDirection::Right,
                target: PaneTarget::NewSplit,
                mode: PaneOpenMode::NewStack,
            },
            OpenTarget::InNewStack,
            OpenTarget::InNewTab,
        ]
        .into_iter()
        .enumerate()
        {
            let host = Rc::new(FileHost::default());
            let mut dom = VirtualDom::new(MenuFileLink);
            dom.provide_root_context(host.binding());
            let edits = dom.rebuild_to_vec();
            let trigger = edits
                .edits
                .iter()
                .find_map(|edit| match edit {
                    Mutation::SetAttribute {
                        name: "href",
                        value: AttributeValue::Text(url),
                        id,
                        ..
                    } if url == "file:///work/main.rs" => Some(*id),
                    _ => None,
                })
                .unwrap();
            dom.runtime().handle_event(
                "contextmenu",
                UiEvent::new(
                    EventData::Mouse(SerializedMouseData::default()).into_any(),
                    true,
                ),
                trigger,
            );
            let opened = dom.render_immediate_to_vec();
            let html = dioxus_ssr::render(&dom);
            let (row, popup) = html.split_once("</details>").unwrap();
            assert!(!row.contains("role=\"menu\""));
            assert!(popup.contains("role=\"menu\""));
            let buttons = opened
                .edits
                .iter()
                .filter_map(|edit| match edit {
                    Mutation::NewEventListener { name, id } if name == "pointerenter" => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(buttons.len(), 4);
            dom.runtime().handle_event(
                "keydown",
                UiEvent::new(
                    EventData::Keyboard(SerializedKeyboardData::new(
                        Key::Enter,
                        Code::Enter,
                        Location::Standard,
                        false,
                        Modifiers::empty(),
                        false,
                    ))
                    .into_any(),
                    true,
                ),
                buttons[index],
            );
            let opened = host.0.borrow();
            assert_eq!(opened.len(), 1);
            assert_eq!(opened[0].value, "file:///work/main.rs");
            assert_eq!(opened[0].open, Some(target));
        }
    }

    #[component]
    fn MenuFileLink() -> Element {
        rsx! {
            ToolFileMenu {
                details { summary { ToolFileLink { path: "/work/main.rs" } } }
            }
        }
    }

    #[test]
    fn command_rows_show_exploration_steps_and_real_commands_instead_of_the_wrapper() {
        let call = ChatToolCall {
            kind: ChatToolKind::Command,
            arguments: ChatToolArguments::Raw(r#"text(await tools.exec_command({cmd:"sed -n '1,10p' src/host.rs; rg -n 'fixed' crates"}));"#.into()),
            ..Default::default()
        };
        let mut dom = VirtualDom::new_with_props(
            ToolCall,
            ToolCallProps {
                call,
                active: false,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains(&translate("agent-tool-explored")));
        assert!(html.contains("host.rs"));
        assert!(html.contains("fixed"));
        assert!(!html.contains("tools.exec_command"));
    }

    #[component]
    fn ToolBatch(first_done: bool, second_done: bool, text: bool, latest: bool) -> Element {
        let mut blocks = Vec::new();
        let mut calls = Vec::new();
        for (index, call_id) in ["first", "second"].into_iter().enumerate() {
            blocks.push(ChatBlock::ToolUse {
                call_id: call_id.into(),
                name: "read_file".into(),
                args: "{}".into(),
                parent_call_id: None,

                kind: None,
            });
            calls.push(ChatToolCall {
                index: index as u32,
                name: "read_file".into(),
                fallback_label: call_id.into(),
                ..Default::default()
            });
        }
        for (done, call_id) in [(first_done, "first"), (second_done, "second")] {
            if done {
                blocks.push(ChatBlock::ToolResult {
                    call_id: call_id.into(),
                    content: "done".into(),
                    is_error: false,
                });
            }
        }
        let mut rows = vec![ChatTurnRow::FinishedTools { index: 0, calls }];
        if text {
            rows.push(ChatTurnRow::Text {
                index: blocks.len() as u32,
                text: "Continue".into(),
            });
            blocks.push(ChatBlock::Text("Continue".into()));
        }
        rsx! {
            TurnView {
                turn_index: 0,
                turn: ChatTurn { blocks, rows, ..Default::default() },
                agent_id: "codex", agent_name: "Codex",
                agent_avatar: None, agent_color: String::new(), latest,
            }
        }
    }

    #[test]
    fn finished_tool_batches_stay_collapsed_by_default_and_active_rows_shimmer() {
        for (first_done, second_done, text, latest) in [
            (false, false, false, true),
            (true, true, false, true),
            (true, false, true, true),
            (true, true, true, true),
            (false, false, false, false),
        ] {
            let mut dom = VirtualDom::new_with_props(
                ToolBatch,
                ToolBatchProps {
                    first_done,
                    second_done,
                    text,
                    latest,
                },
            );
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            let disclosure = html
                .split("<details")
                .nth(1)
                .unwrap()
                .split('>')
                .next()
                .unwrap();
            assert!(!disclosure.contains(" open"), "{html}");
        }

        let mut running = VirtualDom::new_with_props(
            TurnView,
            TurnViewProps {
                turn_index: 0,
                turn: ChatTurn {
                    running: true,
                    rows: vec![ChatTurnRow::Thinking {
                        index: 0,
                        text: "checking".into(),
                        latest: true,
                    }],
                    ..Default::default()
                },
                agent_id: "claude".into(),
                agent_name: "Claude Code".into(),
                agent_avatar: None,
                agent_color: String::new(),
                retry_action: None,
                latest: true,
            },
        );
        running.rebuild_in_place();
        let html = dioxus_ssr::render(&running);
        assert!(html.contains("chat-active-shimmer"), "{html}");
        assert!(!html.contains("🧠"), "{html}");
        assert!(!html.contains("animate-bounce"), "{html}");
    }

    #[test]
    fn finished_turn_folds_activity_rows_into_one_subtle_log_while_keeping_answer_outside() {
        let mut dom = VirtualDom::new_with_props(
            TurnView,
            TurnViewProps {
                turn_index: 0,
                turn: ChatTurn {
                    running: false,
                    duration_secs: Some(12),
                    step_count: 3,
                    rows: vec![
                        ChatTurnRow::Thinking {
                            index: 0,
                            text: "inspecting".into(),
                            latest: false,
                        },
                        ChatTurnRow::FinishedTools {
                            index: 1,
                            calls: vec![ChatToolCall {
                                index: 1,
                                name: "read_file".into(),
                                fallback_label: "read".into(),
                                ..Default::default()
                            }],
                        },
                        ChatTurnRow::Text {
                            index: 2,
                            text: "Final answer".into(),
                        },
                    ],
                    ..Default::default()
                },
                agent_id: "claude".into(),
                agent_name: "Claude Code".into(),
                agent_avatar: None,
                agent_color: String::new(),
                retry_action: None,
                latest: false,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("chat-log-0-"), "{html}");
        assert!(html.contains("12s"), "{html}");
        let (before_answer, after_answer) = html.split_once("Final answer").unwrap();
        assert!(before_answer.contains("</details>"), "{html}");
        assert!(!after_answer.contains("12s"), "{html}");
    }

    #[test]
    fn running_turn_folds_multiple_activity_rows_into_one_animated_disclosure() {
        let mut dom = VirtualDom::new_with_props(
            TurnView,
            TurnViewProps {
                turn_index: 0,
                turn: ChatTurn {
                    running: true,
                    rows: vec![
                        ChatTurnRow::Thinking {
                            index: 0,
                            text: "step 1".into(),
                            latest: false,
                        },
                        ChatTurnRow::FinishedTools {
                            index: 1,
                            calls: vec![ChatToolCall {
                                index: 1,
                                name: "read_file".into(),
                                fallback_label: "read".into(),
                                ..Default::default()
                            }],
                        },
                        ChatTurnRow::Thinking {
                            index: 2,
                            text: "step 2".into(),
                            latest: true,
                        },
                    ],
                    ..Default::default()
                },
                agent_id: "gemini".into(),
                agent_name: "Gemini CLI".into(),
                agent_avatar: None,
                agent_color: String::new(),
                retry_action: None,
                latest: true,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert_eq!(html.matches("chat-log-0-").count(), 1, "{html}");
        assert!(html.contains("chat-active-shimmer"), "{html}");
        let outer = html
            .split("<details")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        assert!(!outer.contains(" open"), "{html}");
    }

    #[component]
    fn UserUrlFixture() -> Element {
        rsx! {
            ChatItemRow {
                absolute_index: 0,
                item: ChatItem::User {
                    event_id: String::new(),
                    text: "Check https://github.com/vmux-ai/vmux/pull/1671 please.".into(),
                    context: None,
                    attachments: Vec::new(),
                    created_at_ms: 0,
                },
                agent_id: String::new(),
                agent_name: String::new(),
                agent_avatar: None,
                agent_color: String::new(),
                user_name: "Junichi".to_string(),
                user_color: "#888888".to_string(),
                on_media_load: move |_| {},
            }
        }
    }

    #[test]
    fn user_message_parses_urls_into_favicon_chips() {
        let mut dom = VirtualDom::new(UserUrlFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("chat-url-chip"), "{html}");
        assert!(html.contains("vmux#1671"), "{html}");
        assert!(
            html.contains("vmux://favicon/host/github.com.png"),
            "{html}"
        );
    }

    #[component]
    fn TurnActionButtonsFixture() -> Element {
        let edit_action: Option<EventHandler<()>> = Some(EventHandler::new(move |()| {}));
        let retry_action: Option<EventHandler<()>> = Some(EventHandler::new(move |()| {}));
        rsx! {
            ChatItemRow {
                absolute_index: 0,
                item: ChatItem::from("hello"),
                agent_id: "claude".to_string(),
                agent_name: "Claude".to_string(),
                agent_avatar: None,
                agent_color: String::new(),
                user_name: "Junichi".to_string(),
                user_color: "#888888".to_string(),
                edit_action,
                on_media_load: move |_| {},
            }
            ChatItemRow {
                absolute_index: 1,
                item: ChatItem::Turn(ChatTurn {
                    running: false,
                    rows: vec![ChatTurnRow::Text {
                        index: 0,
                        text: "world".into(),
                    }],
                    copy_text: "world".into(),
                    ..Default::default()
                }),
                agent_id: "claude".to_string(),
                agent_name: "Claude".to_string(),
                agent_avatar: None,
                agent_color: String::new(),
                user_name: "Junichi".to_string(),
                user_color: "#888888".to_string(),
                retry_action,
                on_media_load: move |_| {},
            }
        }
    }

    #[test]
    fn message_hover_actions_render_edit_and_retry_buttons() {
        let mut dom = VirtualDom::new(TurnActionButtonsFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains(&translate("agent-edit-prompt")), "{html}");
        assert!(html.contains(&translate("common-retry")), "{html}");
    }
}
