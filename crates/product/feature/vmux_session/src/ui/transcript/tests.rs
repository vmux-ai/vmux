use dioxus::core::VirtualDom;
use dioxus::prelude::*;
use vmux_api::chat::{ChatItem, ChatTurn, ChatTurnRow};
use vmux_ui::components::virtual_list::VirtualScrollAlign;

use super::super::state::{Chat, use_chat};
use super::jump_rail::{JumpRailTicks, MAX_RAIL_TICKS, TurnAnchor, TurnJumpRail};
use super::virtual_list::{PrependTracker, TranscriptVirtualPlan};
use super::*;
use crate::event::{ChatSnapshot, ChatTranscriptState, ChatViewportState};
use crate::state::ChatUiState;

fn build_large_transcript_items(turn_count: usize) -> Vec<ChatItem> {
    let mut items = Vec::with_capacity(turn_count * 2);
    for index in 0..turn_count {
        items.push(ChatItem::User {
            event_id: format!("user-{index}"),
            text: format!("Prompt number {index}"),
            context: None,
            attachments: Vec::new(),
            created_at_ms: (index as u64 + 1) * 1_000,
        });
        items.push(ChatItem::Turn(ChatTurn {
            rows: vec![ChatTurnRow::Text {
                index: 0,
                text: format!("Assistant reply for turn {index}"),
            }],
            block_ids: vec![format!("reply-{index}")],
            created_at_ms: (index as u64 + 1) * 1_000 + 500,
            ..Default::default()
        }));
    }
    items
}

#[component]
fn LargeTranscriptFixture(turn_count: usize, loaded_start: u32, has_older: bool) -> Element {
    let items = build_large_transcript_items(turn_count);
    let total = loaded_start + items.len() as u32;
    let state = ChatUiState {
        snapshot: ChatSnapshot {
            status: "idle".into(),
            agent_id: "codex".into(),
            header_name: "Codex".into(),
            user_name: "Tester".into(),
            ..Default::default()
        },
        snapshot_ready: true,
        transcript: ChatTranscriptState {
            generation: 1,
            request_id: 1,
            prepend_revision: 0,
            items,
            loaded_start,
            total,
            loading: false,
            has_older,
            ..Default::default()
        },
        transcript_revision: 1,
        viewport: ChatViewportState {
            session: "long-session".into(),
            position: None,
        },
        ..Default::default()
    };
    let binding = vmux_ui::hooks::use_ui_state::<ChatUiState>();
    let mut root = binding.state;
    use_hook(move || {
        root.set(state);
    });
    let _file_placement = super::super::FilePlacement::provide();
    let chat: Chat = use_chat("long-session".into());
    rsx! { ChatTranscript { chat } }
}

#[test]
fn virtual_transcript_bounds_dom_for_over_two_thousand_turns_and_pins_latest() {
    let mut dom = VirtualDom::new_with_props(
        LargeTranscriptFixture,
        LargeTranscriptFixtureProps {
            turn_count: 2_048,
            loaded_start: 80,
            has_older: true,
        },
    );
    dom.rebuild_in_place();
    dom.render_immediate_to_vec();
    let html = dioxus_ssr::render(&dom);

    let mounted_turn_rows = html.matches("data-vmux-sticky-section").count();
    let mounted_virtual_rows = html.matches("data-vmux-virtual-index=").count();
    assert!(html.contains("data-vmux-virtual-list"), "{html}");
    assert!(html.contains("data-vmux-virtual-total=\"2048\""), "{html}");
    assert!(
        mounted_turn_rows > 0 && mounted_turn_rows < 40,
        "expected strictly bounded transcript DOM (< 40 mounted turns) for 2,048 turns, got {mounted_turn_rows}"
    );
    assert!(
        mounted_virtual_rows > 0 && mounted_virtual_rows < 80,
        "expected total mounted virtual rows across transcript + jump rail < 80, got {mounted_virtual_rows}"
    );
    assert!(html.contains("data-vmux-latest-turn"), "{html}");
    assert!(html.contains("Prompt number 2047"), "{html}");
    assert!(html.contains("Assistant reply for turn 2047"), "{html}");
    assert!(!html.contains("Prompt number 1000"), "{html}");
}

#[test]
fn jump_rail_bounds_ticks_and_buttons_for_two_thousand_turns() {
    let anchors: Vec<TurnAnchor> = (0..2_100)
        .map(|index| TurnAnchor {
            turn_index: index,
            target: format!("chat-item-{index}"),
            label: format!("Turn #{index}"),
        })
        .collect();
    let sampled = JumpRailTicks(anchors.len()).sample();
    assert_eq!(sampled.len(), MAX_RAIL_TICKS);
    assert_eq!(sampled.first().copied(), Some(0));
    assert_eq!(sampled.last().copied(), Some(2_099));

    #[component]
    fn RailFixture(anchors: Vec<TurnAnchor>) -> Element {
        rsx! {
            TurnJumpRail {
                anchors,
                on_jump: move |_| {},
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(RailFixture, RailFixtureProps { anchors });
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    let button_count = html.matches("<button").count();
    assert!(
        button_count > 0 && button_count < 32,
        "expected virtualized jump rail buttons < 32 for 2,100 turns, got {button_count}"
    );
}

#[test]
fn prepend_tracker_reports_exact_turn_deltas_and_resets_on_generation_switch() {
    let mut tracker = PrependTracker::default();
    assert_eq!(tracker.observe(1, 0, 24), None);
    assert_eq!(tracker.observe(1, 0, 25), None);
    assert_eq!(tracker.observe(1, 1, 45), Some((1, 20)));
    assert_eq!(tracker.observe(1, 1, 46), Some((1, 20)));
    assert_eq!(tracker.observe(1, 2, 66), Some((2, 20)));
    assert_eq!(tracker.observe(2, 0, 12), None);
}

#[test]
fn transcript_virtual_plan_preserves_stick_to_bottom_and_jump_targets() {
    let following = TranscriptVirtualPlan::compute(2_000, true, None);
    assert_eq!(following.scroll_to_index, Some(1_999));
    assert_eq!(following.scroll_align, VirtualScrollAlign::End);
    assert_eq!(following.pinned_indices, vec![1_999]);

    let reading = TranscriptVirtualPlan::compute(2_000, false, None);
    assert_eq!(reading.scroll_to_index, None);
    assert_eq!(reading.scroll_align, VirtualScrollAlign::Auto);
    assert_eq!(reading.pinned_indices, vec![1_999]);

    let jumped = TranscriptVirtualPlan::compute(2_000, false, Some(42));
    assert_eq!(jumped.scroll_to_index, Some(42));
    assert_eq!(jumped.scroll_align, VirtualScrollAlign::Start);
    assert_eq!(jumped.pinned_indices, vec![1_999, 42]);
}
