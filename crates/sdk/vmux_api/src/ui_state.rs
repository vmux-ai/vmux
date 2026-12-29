pub use vmux_ecs::channel::wire::ui_state::{
    UiState, UiStateFrame, UiStatePatch, UiStatePatchField, UiStateProjection, UiStateRegistrar,
    UiStateSet,
};

#[cfg(test)]
mod tests {
    use super::*;
    use rkyv::rancor::Error as RkyvError;

    #[vmux_api::ui_state_patch(Default)]
    struct TestPatch {
        number: Option<u32>,
        text: Option<String>,
    }

    #[test]
    fn derives_typed_patch_access() {
        let number = TestPatch::from(5u32);
        let text = TestPatch::from(String::from("ready"));
        assert_eq!(<TestPatch as UiStatePatch<u32>>::payload(&number), Some(&5),);
        let text = <TestPatch as UiStatePatch<String>>::payload(&text);
        assert_eq!(text.map(String::as_str), Some("ready"));
    }

    #[vmux_api::ui_state(Default)]
    struct TestSnapshot {
        value: u32,
    }

    #[vmux_api::ui_state_patch(Default)]
    struct TestProjectedPatch {
        value: Option<u32>,
        text: Option<String>,
    }

    #[vmux_api::ui_state(Default, Eq, patch = TestProjectedPatch)]
    struct TestProjectedState {
        value: u32,
        text: String,
    }

    impl UiStateProjection<TestProjectedPatch> for TestProjectedState {
        fn apply(&mut self, patch: TestProjectedPatch) {
            if let Some(value) = patch.value {
                self.value = value;
            }
            if let Some(text) = patch.text {
                self.text = text;
            }
        }

        fn retain(&mut self) {
            self.text.clear();
        }
    }

    #[test]
    fn derives_snapshot_state_without_patch_fields() {
        fn assert_state<T: UiState>() {}
        assert_state::<TestSnapshot>();
        assert_eq!(TestSnapshot::default().value, 0);
        let state = TestSnapshot::from_updates(None, vec![TestSnapshot { value: 9 }]);
        assert_eq!(state.value, 9);
        assert_eq!(state.retained().map(|state| state.value), Some(9));
    }

    #[vmux_api::ui_state(Default, Eq)]
    struct TestAutoDiffState {
        payload: Vec<String>,
        counter: u32,
        selected: Option<String>,
    }

    #[test]
    fn projected_state_retains_fields_between_update_batches() {
        let state = TestProjectedState::from_updates(None, vec![7u32.into()]);
        let state =
            TestProjectedState::from_updates(Some(state), vec![String::from("ready").into()]);

        assert_eq!(state.value, 7);
        assert_eq!(state.text, "ready");

        let state = TestProjectedState::from_updates(Some(state), vec![9u32.into()]);
        assert_eq!(state.value, 9);
        assert!(state.text.is_empty());
    }

    #[test]
    fn auto_diff_state_emits_compact_field_delta_and_round_trips() {
        const {
            assert!(TestAutoDiffState::AUTO_DIFF);
        }
        let payload: Vec<String> = (0..128)
            .map(|index| format!("item-{index:04}-{}", "x".repeat(80)))
            .collect();
        let initial = TestAutoDiffState {
            payload,
            counter: 1,
            selected: Some("first".to_string()),
        };
        assert_eq!(initial.diff_from(&initial), None);

        let full_snapshot =
            UiStateFrame::<TestAutoDiffState, <TestAutoDiffState as UiState>::Update>::Snapshot(
                initial.clone(),
            );
        let snapshot_bytes = rkyv::to_bytes::<RkyvError>(&full_snapshot).unwrap();
        assert!(snapshot_bytes.len() > 10_000);

        let updated = TestAutoDiffState {
            counter: 2,
            ..initial.clone()
        };
        let patch = updated.diff_from(&initial).expect("counter changed");
        assert!(patch.payload.is_none());
        assert_eq!(patch.counter, Some(2));
        assert!(patch.selected.is_none());

        let delta_frame =
            UiStateFrame::<TestAutoDiffState, <TestAutoDiffState as UiState>::Update>::Updates(
                vec![patch.clone()],
            );
        let delta_bytes = rkyv::to_bytes::<RkyvError>(&delta_frame).unwrap();
        assert!(
            delta_bytes.len() < 128,
            "expected delta patch < 128 bytes, got {} bytes",
            delta_bytes.len()
        );

        let decoded = rkyv::from_bytes::<
            UiStateFrame<TestAutoDiffState, <TestAutoDiffState as UiState>::Update>,
            RkyvError,
        >(&delta_bytes)
        .unwrap();
        let UiStateFrame::Updates(updates) = decoded else {
            panic!("expected updates frame");
        };
        let reconstructed = TestAutoDiffState::from_updates(Some(initial.clone()), updates);
        assert_eq!(reconstructed, updated);

        let cleared = TestAutoDiffState {
            selected: None,
            ..updated.clone()
        };
        let clear_patch = cleared.diff_from(&updated).expect("selected cleared");
        assert_eq!(clear_patch.selected, Some(None));
        assert!(clear_patch.payload.is_none());
        assert!(clear_patch.counter.is_none());

        let clear_json = serde_json::to_string(&clear_patch).unwrap();
        assert_eq!(clear_json, r#"{"selected":null}"#);
        let decoded_clear: TestAutoDiffStateAutoPatch = serde_json::from_str(&clear_json).unwrap();
        assert_eq!(decoded_clear, clear_patch);
        let reconstructed_cleared =
            TestAutoDiffState::from_updates(Some(updated), vec![decoded_clear]);
        assert_eq!(reconstructed_cleared, cleared);
    }
}
