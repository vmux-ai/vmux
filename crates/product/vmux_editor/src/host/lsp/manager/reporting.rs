use std::collections::BTreeMap;
use std::path::PathBuf;
use std::thread;

use super::LspSynced;
use super::buffers::{MenuCapabilities, ServerOverrides};
use crate::EditorSettings;
use crate::lsp::manager_page::PackageInstallRequest;
use crate::lsp::store;
#[cfg(test)]
use vmux_contract::event::FileLine;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{
    DiagSeverity, FileDiagnostic, FileDiagnostics, FileLspStatus, LspServerState,
};
use vmux_ecs::page::PageReady;
use vmux_lsp::lint::LintDiagnostics as LspLintDiagnostics;
use vmux_lsp::{DocumentBinding, Lookup, ServerBinding, lsp_types};
use vmux_path::PathIdentity;

use super::{
    CodeActionSelection, DiagSent, DiagnosticsSet, DocumentPhase, DocumentSet, LintDiagnostics,
    LintRan, LspDiagnostics, LspInitialized, LspLine, LspOpened, LspStatusSent, OfferedCodeActions,
};
use crate::host::editor::{EditReadOnly, FileView};
use crate::lsp::registry::{Registry, ResolvedLinter, ResolvedPackage, ResolvedServer};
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

#[cfg(test)]
pub(super) struct LspDiagnosticsMapper<'a>(pub(super) &'a [lsp_types::Diagnostic]);

#[cfg(test)]
impl LspDiagnosticsMapper<'_> {
    pub(super) fn map_lines(self, lines: &[FileLine]) -> Vec<FileDiagnostic> {
        self.0
            .iter()
            .map(|diagnostic| {
                let line = diagnostic.range.start.line;
                let text = lines
                    .get(line as usize)
                    .map(LspLine::from_file_line)
                    .unwrap_or_default();
                let start_col = text.char_col(diagnostic.range.start.character);
                let end_col = if diagnostic.range.end.line == line {
                    text.char_col(diagnostic.range.end.character).max(start_col)
                } else {
                    text.as_ref().chars().count() as u32
                };
                let severity = match diagnostic.severity {
                    Some(value) if value == lsp_types::DiagnosticSeverity::ERROR => {
                        DiagSeverity::Error
                    }
                    Some(value) if value == lsp_types::DiagnosticSeverity::WARNING => {
                        DiagSeverity::Warning
                    }
                    Some(value) if value == lsp_types::DiagnosticSeverity::HINT => {
                        DiagSeverity::Hint
                    }
                    _ => DiagSeverity::Info,
                };
                FileDiagnostic {
                    line,
                    start_col,
                    end_col,
                    severity,
                    message: diagnostic.message.clone(),
                    source: diagnostic.source.clone(),
                }
            })
            .collect()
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
        if !can_emit_to(&browsers, &entity) {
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
    lookup: Lookup,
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
    lookup: Lookup,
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
            synced.0 != editor.core.revision.content || synced.1 != stamp.version
        }) {
            commands.entity(owner).remove::<LspDiagnostics>();
            continue;
        }
        let source = (stamp.document, stamp.version, editor.core.revision.content);
        if !diagnostics.is_changed()
            && previous.is_some_and(|previous| previous.source == Some(source))
        {
            continue;
        }
        let mapped = diagnostics
            .0
            .iter()
            .map(|diagnostic| {
                let line = diagnostic.range.start.line;
                let text = LspLine::from((&editor.core.buffer.rope, line));
                let mut utf16 = 0u32;
                let mut start_col = 0u32;
                for character in text.as_ref().chars() {
                    if utf16 >= diagnostic.range.start.character {
                        break;
                    }
                    utf16 += character.len_utf16() as u32;
                    start_col += 1;
                }
                let end_col = if diagnostic.range.end.line == line {
                    let mut end_utf16 = 0u32;
                    let mut end_chars = 0u32;
                    for character in text.as_ref().chars() {
                        if end_utf16 >= diagnostic.range.end.character {
                            break;
                        }
                        end_utf16 += character.len_utf16() as u32;
                        end_chars += 1;
                    }
                    end_chars.max(start_col)
                } else {
                    text.as_ref().chars().count() as u32
                };
                let severity = match diagnostic.severity {
                    Some(value) if value == lsp_types::DiagnosticSeverity::ERROR => {
                        DiagSeverity::Error
                    }
                    Some(value) if value == lsp_types::DiagnosticSeverity::WARNING => {
                        DiagSeverity::Warning
                    }
                    Some(value) if value == lsp_types::DiagnosticSeverity::HINT => {
                        DiagSeverity::Hint
                    }
                    _ => DiagSeverity::Info,
                };
                FileDiagnostic {
                    line,
                    start_col,
                    end_col,
                    severity,
                    message: diagnostic.message.clone(),
                    source: diagnostic.source.clone(),
                }
            })
            .collect();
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
    for (path, diags) in inbox.0.drain() {
        let target = PathIdentity::from(&path);
        for (entity, view) in &views {
            if PathIdentity::from(&view.path) == target {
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
    registry: Single<&Registry>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let store = store::PackageStore::from(vmux_profile::Paths::from(()).data.join("lsp"));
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
            store::Resolution::OnPath => PathBuf::from(&spec.command),
            store::Resolution::Missing => continue,
        };
        let path = fv.path.clone();
        let path_env = path_env.clone();
        let sink = LintDiagnosticsSender::clone(&outbox);
        let wake = wake.clone();
        thread::spawn(move || {
            let diags = LspLintDiagnostics::from((
                &spec,
                path.as_path(),
                program.as_path(),
                path_env.as_os_str(),
            ))
            .0;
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
    registry: Single<&Registry>,
    If(settings): If<Single<&EditorSettings>>,
    lookup: Lookup,
    browsers: NonSend<Browsers>,
    mut installs: MessageWriter<PackageInstallRequest>,
    mut commands: Commands,
) {
    let overrides = BTreeMap::from(ServerOverrides(*settings));
    let store = store::PackageStore::from(vmux_profile::Paths::from(()).data.join("lsp"));
    for (entity, fv, sent) in &q {
        let Some(ext) = fv.path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(spec) = ResolvedServer::from((*registry, ext, &overrides)).0 else {
            continue;
        };
        let desired = match store::Resolution::from((&store, spec.command.as_str())) {
            store::Resolution::Missing => LspServerState::Missing,
            _ if lookup.document(entity, &fv.path).is_some() => LspServerState::Ready,
            _ => LspServerState::Starting,
        };
        if sent.is_some_and(|s| s.state == desired && s.path == fv.path) {
            continue;
        }
        if !can_emit_to(&browsers, &entity) {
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
                capabilities: Vec::from(MenuCapabilities {
                    owner: entity,
                    path: fv.path.as_path(),
                    lookup: &lookup,
                }),
            },
        ));
        if desired == LspServerState::Missing
            && !matches!(ext, "md" | "markdown")
            && let Some(name) = package
        {
            installs.write(PackageInstallRequest {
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
