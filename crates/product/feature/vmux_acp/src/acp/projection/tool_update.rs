use agent_client_protocol::schema::v1::{ToolCallStatus, ToolCallUpdate, ToolKind};
use bevy_ecs::prelude::Entity;

use super::file_touch::FileTouchTracker;
use super::{AcpToolInput, TranscriptWriter};

impl TranscriptWriter<'_, '_> {
    pub(super) fn apply_tool_call_update(
        &mut self,
        session: Entity,
        update: &ToolCallUpdate,
        replay_active: bool,
        touches: &mut FileTouchTracker,
    ) {
        let call_id = update.tool_call_id.to_string();
        let title = update.fields.title.as_deref().unwrap_or_default();
        let mut pending = Vec::new();
        self.upsert_tool_use(
            session,
            &call_id,
            title,
            &AcpToolInput::from_raw(update.fields.raw_input.as_ref()),
            update.fields.kind.map(Self::classify_tool_kind),
            &mut pending,
        );
        let diff_locs = update
            .fields
            .content
            .as_deref()
            .map(Self::diff_locations)
            .unwrap_or_default();
        let locations = update.fields.locations.as_deref();
        let locations = if locations.is_none_or(|items| items.is_empty()) && !diff_locs.is_empty() {
            Some(diff_locs.as_slice())
        } else {
            locations
        };
        let order = self.next_order(session);
        let touched = touches.project(
            session,
            &call_id,
            update.fields.kind,
            locations,
            update.fields.status,
            false,
            order,
        );
        let mut diffs = Vec::new();
        if let Some(content) = &update.fields.content {
            let failed = matches!(update.fields.status, Some(ToolCallStatus::Failed));
            let has_raw = update
                .fields
                .raw_output
                .as_ref()
                .is_some_and(|v| !v.is_null());
            diffs =
                self.record_tool_content(session, &call_id, content, failed, has_raw, &mut pending);
            if !Self::has_text_content(content) {
                self.record_raw_output(
                    session,
                    &call_id,
                    update.fields.raw_output.as_ref(),
                    failed,
                );
            }
        } else {
            self.push_assistant_blocks(session, pending);
            if matches!(
                update.fields.status,
                Some(ToolCallStatus::Completed | ToolCallStatus::Failed)
            ) {
                let failed = matches!(update.fields.status, Some(ToolCallStatus::Failed));
                self.record_raw_output(
                    session,
                    &call_id,
                    update.fields.raw_output.as_ref(),
                    failed,
                );
            }
        }
        if !replay_active {
            self.emit_tool_events(session, touched, diffs);
        }
    }

    pub(super) fn classify_tool_kind(kind: ToolKind) -> vmux_api::session::ToolKind {
        match kind {
            ToolKind::Read => vmux_api::session::ToolKind::Read,
            ToolKind::Edit => vmux_api::session::ToolKind::Edit,
            ToolKind::Delete => vmux_api::session::ToolKind::Delete,
            ToolKind::Move => vmux_api::session::ToolKind::Move,
            ToolKind::Search => vmux_api::session::ToolKind::Search,
            ToolKind::Execute => vmux_api::session::ToolKind::Execute,
            ToolKind::Think => vmux_api::session::ToolKind::Think,
            ToolKind::Fetch => vmux_api::session::ToolKind::Fetch,
            ToolKind::SwitchMode => vmux_api::session::ToolKind::SwitchMode,
            _ => vmux_api::session::ToolKind::Other,
        }
    }
}
