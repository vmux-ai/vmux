use std::collections::HashSet;

use agent_client_protocol::schema::v1::{
    ToolCall, ToolCallContent, ToolCallLocation, ToolCallStatus,
};
use bevy_ecs::prelude::Entity;
use vmux_api::protocol::FileTouchKind;

use super::file_touch::FileTouchTracker;
use super::{
    AcpToolInput, EmitFileTouched, EmitProposedDiff, EmitTranscriptSnapshot, TranscriptWriter,
};

impl TranscriptWriter<'_, '_> {
    pub(super) fn apply_tool_call(
        &mut self,
        session: Entity,
        tc: &ToolCall,
        replay_active: bool,
        touches: &mut FileTouchTracker,
    ) {
        let call_id = tc.tool_call_id.to_string();
        let mut pending = Vec::new();
        self.upsert_tool_use(
            session,
            &call_id,
            &tc.title,
            &AcpToolInput::from_raw(tc.raw_input.as_ref()),
            Some(Self::classify_tool_kind(tc.kind)),
            &mut pending,
        );
        let diff_locs = tc
            .locations
            .is_empty()
            .then(|| Self::diff_locations(&tc.content));
        let locations = diff_locs.as_deref().unwrap_or(&tc.locations);
        let order = self.next_order(session);
        let touched = touches.project(
            session,
            &call_id,
            Some(tc.kind),
            Some(locations),
            Some(tc.status),
            true,
            order,
        );
        let failed = matches!(tc.status, ToolCallStatus::Failed);
        let has_raw = tc.raw_output.as_ref().is_some_and(|v| !v.is_null());
        let diffs = self.record_tool_content(
            session,
            &call_id,
            &tc.content,
            failed,
            has_raw,
            &mut pending,
        );
        if !Self::has_text_content(&tc.content) {
            self.record_raw_output(session, &call_id, tc.raw_output.as_ref(), failed);
        }
        if !replay_active {
            self.emit_tool_events(session, touched, diffs);
        }
    }

    pub(super) fn emit_tool_events(
        &mut self,
        session: Entity,
        touched: Vec<(String, Option<u32>, FileTouchKind)>,
        diffs: Vec<(String, String, Option<String>, String)>,
    ) {
        self.commands.trigger(EmitTranscriptSnapshot { session });
        for (path, line, kind) in touched {
            self.commands.trigger(EmitFileTouched {
                session,
                path,
                line,
                kind,
            });
        }
        for (call_id, path, old_text, new_text) in diffs {
            self.commands.trigger(EmitProposedDiff {
                session,
                call_id,
                path,
                old_text,
                new_text,
            });
        }
    }

    pub(super) fn diff_locations(content: &[ToolCallContent]) -> Vec<ToolCallLocation> {
        let mut paths = HashSet::new();
        let mut locations = Vec::new();
        for item in content {
            if let ToolCallContent::Diff(diff) = item
                && paths.insert(diff.path.clone())
            {
                locations.push(ToolCallLocation::new(diff.path.clone()));
            }
        }
        locations
    }
}
