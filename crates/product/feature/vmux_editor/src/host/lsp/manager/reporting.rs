use super::{LspRequestOperation, LspSynced};
use crate::EditorSettings;
use crate::lsp::store;
use std::path::Path;
#[cfg(test)]
use vmux_contract::event::FileLine;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::Browsers;
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{
    DiagSeverity, FileDiagnostic, FileDiagnostics, FileLspStatus, LspServerState,
};
use vmux_ecs::page::PageReady;
use vmux_lsp::{DocumentBinding, ServerBinding, lsp_types};
use vmux_path::PathIdentity;

use super::{
    CodeActionSelection, DiagSent, DiagnosticsSet, DocumentPhase, DocumentSet, LintDiagnostics,
    LintRan, LspDiagnostics, LspInitialized, LspLine, LspManager, LspOpened, LspPendingRequest,
    LspStatusSent, OfferedCodeActions, ReqKind,
};
use crate::host::editor::{EditReadOnly, FileView};
use crate::lsp::registry::{LspRegistry, ResolvedLinter, ResolvedPackage, ResolvedServer};
use crate::lsp::{LintDiagnosticsInbox, LintDiagnosticsSender};

pub(super) struct DiagnosticsPlugin;

impl Plugin for DiagnosticsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(binding_removed::<DocumentBinding>)
            .add_observer(binding_removed::<ServerBinding>)
            .add_systems(
                Update,
                (
                    prune_diagnostics,
                    drain_diagnostics,
                    drain_lint,
                    emit_diagnostics,
                )
                    .chain()
                    .in_set(DiagnosticsSet)
                    .after(vmux_lsp::Set::Diagnostics)
                    .after(DocumentSet),
            )
            .add_systems(
                Update,
                (lint_on_open, publish_status)
                    .chain()
                    .in_set(DocumentPhase::Status),
            );
    }
}

impl LspManager<'_, '_> {
    pub(super) fn send_doc_request_at(
        &self,
        entity: Entity,
        path: &Path,
        method: &str,
        params_extra: serde_json::Value,
        kind: ReqKind,
    ) -> Option<LspPendingRequest> {
        let key = self.document_key_for(entity, path)?;
        let uri = LspManager::uri_for(path)?;
        let client = self.client(key)?;
        if !client.provides(method) {
            return None;
        }
        let mut params = serde_json::json!({ "textDocument": { "uri": uri } });
        if let (Some(obj), Some(ex)) = (params.as_object_mut(), params_extra.as_object()) {
            for (k, v) in ex {
                obj.insert(k.clone(), v.clone());
            }
        }
        let stamp = self.request_stamp(entity, path)?;
        let buffers = self.request_buffers(&kind, stamp.core.server);
        let request = self.lookup.request(entity, path, method, params)?;
        Some(LspPendingRequest {
            request,
            projection: LspRequestOperation {
                target: entity,
                kind,
                stamp,
            },
            buffers,
        })
    }

    pub(crate) fn format_document(&self, entity: Entity, path: &Path) -> Option<LspPendingRequest> {
        self.send_format(
            entity,
            path,
            "textDocument/formatting",
            serde_json::json!({}),
        )
    }

    pub(crate) fn format_range(
        &self,
        entity: Entity,
        path: &Path,
        from_line: u32,
        to_line: u32,
    ) -> Option<LspPendingRequest> {
        let end_col = self.line_len_utf16(entity, path, to_line);
        self.send_format(
            entity,
            path,
            "textDocument/rangeFormatting",
            serde_json::json!({
                "range": {
                    "start": { "line": from_line, "character": 0 },
                    "end": { "line": to_line, "character": end_col },
                }
            }),
        )
    }

    pub(crate) fn rename(
        &self,
        entity: Entity,
        path: &Path,
        line: u32,
        utf16_col: u32,
        new_name: &str,
    ) -> Option<LspPendingRequest> {
        let root = self
            .document_key_for(entity, path)
            .map(|key| key.root.clone())?;
        self.send_doc_request(
            entity,
            path,
            "textDocument/rename",
            line,
            utf16_col,
            serde_json::json!({ "newName": new_name }),
            ReqKind::Rename { root },
        )
    }
}

pub(super) struct LspDiagnosticsMapper<'a>(pub(super) &'a [lsp_types::Diagnostic]);

impl LspDiagnosticsMapper<'_> {
    #[cfg(test)]
    pub(super) fn map_lines(self, lines: &[FileLine]) -> Vec<FileDiagnostic> {
        self.map(|line| {
            lines
                .get(line as usize)
                .map(LspLine::from_file_line)
                .unwrap_or_default()
        })
    }

    fn map(self, line_text: impl Fn(u32) -> LspLine) -> Vec<FileDiagnostic> {
        self.0
            .iter()
            .map(|diagnostic| {
                let line = diagnostic.range.start.line;
                let text = line_text(line);
                let start_col = text.char_col(diagnostic.range.start.character);
                let end_col = if diagnostic.range.end.line == line {
                    text.char_col(diagnostic.range.end.character).max(start_col)
                } else {
                    text.as_str().chars().count() as u32
                };
                FileDiagnostic {
                    line,
                    start_col,
                    end_col,
                    severity: Self::severity(diagnostic.severity),
                    message: diagnostic.message.clone(),
                    source: diagnostic.source.clone(),
                }
            })
            .collect()
    }

    fn severity(severity: Option<lsp_types::DiagnosticSeverity>) -> DiagSeverity {
        match severity {
            Some(value) if value == lsp_types::DiagnosticSeverity::ERROR => DiagSeverity::Error,
            Some(value) if value == lsp_types::DiagnosticSeverity::WARNING => DiagSeverity::Warning,
            Some(value) if value == lsp_types::DiagnosticSeverity::HINT => DiagSeverity::Hint,
            _ => DiagSeverity::Info,
        }
    }
}

fn binding_removed<C: Component>(trigger: On<Remove<C>>, mut commands: Commands) {
    commands.entity(trigger.entity).try_remove::<(
        LspOpened,
        LspInitialized,
        LspDiagnostics,
        OfferedCodeActions,
        CodeActionSelection,
    )>();
}

fn emit_diagnostics(
    q: Populated<(Entity, &FileView, Option<&DiagSent>), With<PageReady>>,
    lsp_diagnostics: Query<&LspDiagnostics>,
    lint_diagnostics: Query<&LintDiagnostics>,
    browsers: NonSend<Browsers>,
    mut commands: Commands,
) {
    for (entity, fv, sent) in &q {
        if !browsers.can_emit_to(&entity) {
            continue;
        }
        let mut merged: Vec<FileDiagnostic> = Vec::new();
        if let Ok(diagnostics) = lsp_diagnostics.get(entity) {
            merged.extend(diagnostics.mapped.iter().cloned());
        }
        if let Ok(diagnostics) = lint_diagnostics.get(entity) {
            merged.extend(diagnostics.0.iter().cloned());
        }
        match sent {
            Some(s) if s.0 == fv.path && s.1 == merged => continue,
            None if merged.is_empty() => continue,
            _ => {}
        }
        commands.trigger(FileUiStateWrite::from_event(
            entity,
            &FileDiagnostics {
                path: fv.path.to_string_lossy().into_owned(),
                diagnostics: merged.clone(),
            },
        ));
        commands
            .entity(entity)
            .insert(DiagSent(fv.path.clone(), merged));
    }
}

fn prune_diagnostics(
    diagnostics: Populated<(Entity, &LspDiagnostics)>,
    lookup: vmux_lsp::Lookup,
    mut commands: Commands,
) {
    for (entity, _) in &diagnostics {
        if lookup.diagnostics(entity).is_none() {
            commands.entity(entity).remove::<LspDiagnostics>();
        }
    }
}

fn drain_diagnostics(
    views: Populated<(Entity, &FileView, EditReadOnly, Option<&LspDiagnostics>)>,
    bindings: Query<&DocumentBinding>,
    diagnostics: Query<Ref<vmux_lsp::Diagnostics>>,
    synced: Query<&LspSynced>,
    lookup: vmux_lsp::Lookup,
    mut commands: Commands,
) {
    for (owner, view, editor, previous) in &views {
        let Ok(binding) = bindings.get(owner) else {
            continue;
        };
        let Ok(diagnostics) = diagnostics.get(binding.0) else {
            continue;
        };
        let Some(stamp) = lookup.document(owner, &view.path) else {
            continue;
        };
        if lookup.diagnostics(owner).is_none() {
            continue;
        }
        if synced.get(owner).is_ok_and(|synced| {
            synced.0 != editor.core.content_version() || synced.1 != stamp.version
        }) {
            commands.entity(owner).remove::<LspDiagnostics>();
            continue;
        }
        let source = (stamp.document, stamp.version, editor.core.content_version());
        if !diagnostics.is_changed()
            && previous.is_some_and(|previous| previous.source == Some(source))
        {
            continue;
        }
        let mapped = LspDiagnosticsMapper(&diagnostics.0)
            .map(|line| LspLine::from_rope(&editor.core.buffer.rope, line));
        commands.entity(owner).insert(LspDiagnostics {
            mapped,
            source: Some(source),
        });
    }
}

fn drain_lint(
    inbox: Single<&LintDiagnosticsInbox>,
    views: Query<(Entity, &FileView)>,
    mut commands: Commands,
) {
    for (path, diags) in inbox.0.try_iter() {
        let target = PathIdentity::resolve(&path);
        for (entity, view) in &views {
            if PathIdentity::resolve(&view.path) == target {
                commands
                    .entity(entity)
                    .insert(LintDiagnostics(diags.clone()));
            }
        }
    }
}

fn lint_on_open(
    q: Populated<(Entity, &FileView, EditReadOnly), Without<LintRan>>,
    outbox: Single<&LintDiagnosticsSender>,
    registry: Single<&LspRegistry>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let store = store::PackageStore::from(vmux_profile::ProfilePaths::current().lsp());
    let path_env = store::ServerPathEnv::from(&store).0;
    let wake = wake
        .as_deref()
        .map(|wake: &vmux_ecs::JobWake| wake.0.clone());
    for (entity, fv, _edit) in &q {
        commands
            .entity(entity)
            .insert(LintRan)
            .remove::<LintDiagnostics>();
        let Some(ext) = fv.path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(spec) = ResolvedLinter::from((*registry, ext)).0 else {
            continue;
        };
        let program = match store::Resolution::from((&store, spec.command.as_str())) {
            store::Resolution::Managed(program) => program,
            store::Resolution::OnPath => std::path::PathBuf::from(&spec.command),
            store::Resolution::Missing => continue,
        };
        let path = fv.path.clone();
        let path_env = path_env.clone();
        let sink = LintDiagnosticsSender::clone(&outbox);
        let wake = wake.clone();
        std::thread::spawn(move || {
            let diags = spec.run(&path, &program, &path_env);
            if sink.0.send((path, diags)).is_ok()
                && let Some(wake) = wake.as_ref()
            {
                wake.wake_by_ref();
            }
        });
    }
}

fn publish_status(
    q: Populated<(Entity, &FileView, Option<&LspStatusSent>), With<PageReady>>,
    registry: Single<&LspRegistry>,
    If(settings): If<Single<&EditorSettings>>,
    manager: LspManager,
    browsers: NonSend<Browsers>,
    mut installs: MessageWriter<crate::lsp::manager_page::PackageInstallRequest>,
    mut commands: Commands,
) {
    let overrides = LspManager::server_overrides(*settings);
    let store = store::PackageStore::from(vmux_profile::ProfilePaths::current().lsp());
    for (entity, fv, sent) in &q {
        let Some(ext) = fv.path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(spec) = ResolvedServer::from((*registry, ext, &overrides)).0 else {
            continue;
        };
        let desired = match store::Resolution::from((&store, spec.command.as_str())) {
            store::Resolution::Missing => LspServerState::Missing,
            _ if manager.document_for(entity, &fv.path).is_some() => LspServerState::Ready,
            _ => LspServerState::Starting,
        };
        if sent.is_some_and(|s| s.state == desired && s.path == fv.path) {
            continue;
        }
        if !browsers.can_emit_to(&entity) {
            continue;
        }
        let package = (!overrides.contains_key(ext))
            .then(|| ResolvedPackage::from((*registry, ext)).0)
            .flatten()
            .map(str::to_string);
        commands.trigger(FileUiStateWrite::from_event(
            entity,
            &FileLspStatus {
                path: fv.path.to_string_lossy().into_owned(),
                server: spec.command.clone(),
                package: package.clone(),
                state: desired,
                capabilities: manager.menu_capabilities(entity, &fv.path),
            },
        ));
        if desired == LspServerState::Missing
            && !matches!(ext, "md" | "markdown")
            && let Some(name) = package
        {
            installs.write(crate::lsp::manager_page::PackageInstallRequest {
                target: entity,
                name,
                automatic: true,
            });
        }
        commands.entity(entity).insert(LspStatusSent {
            state: desired,
            path: fv.path.clone(),
        });
    }
}
