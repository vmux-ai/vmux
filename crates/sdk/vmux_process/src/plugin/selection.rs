use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_api::ProcessId;

use super::{ProcessSize, ProcessStepSet, ProcessUpdates};
use crate::emulator::{CellSelection, ProcessEmulator};
use crate::runtime::{self, ProcessRuntimeError, RuntimeInbox};
use crate::selection::{ProcessCopyMode, ProcessSelection, SelectionBounds};
use crate::viewport::{ProcessViewport, ViewportChangedRows};

pub(super) struct SelectionPlugin;

impl Plugin for SelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (set, extend, select_word, select_line)
                .chain()
                .in_set(ProcessStepSet::Select),
        );
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct SelectionProcess {
    pub(super) entity: Entity,
    pub(super) id: &'static ProcessId,
    pub(super) size: &'static ProcessSize,
    pub(super) updates: &'static ProcessUpdates,
    pub(super) emulator: &'static mut ProcessEmulator,
    pub(super) selection: &'static mut ProcessSelection,
    pub(super) copy_mode: &'static ProcessCopyMode,
}

fn set(
    mut requests: Single<&mut RuntimeInbox<runtime::SetSelectionRequest>>,
    mut processes: Query<SelectionProcess>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes.iter_mut().find(|p| *p.id == request.process_id) {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some(mut p) => {
                let (cols, rows) = (p.size.cols, p.size.rows);
                *p.selection =
                    ProcessSelection::from((SelectionBounds { cols, rows }, request.range));
                let emu = p.emulator.0.get();
                if let Ok(mut vp) = viewports.get_mut(p.entity) {
                    let _ = ViewportChangedRows::from((
                        &mut *vp,
                        &*emu,
                        &mut *p.selection,
                        p.copy_mode,
                        &p.updates.0,
                    ));
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn extend(
    mut requests: Single<&mut RuntimeInbox<runtime::ExtendSelectionRequest>>,
    mut processes: Query<SelectionProcess>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes.iter_mut().find(|p| *p.id == request.process_id) {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some(mut p) => {
                let (cols, rows) = (p.size.cols, p.size.rows);
                *p.selection = ProcessSelection::from((
                    SelectionBounds { cols, rows },
                    p.selection.0.take(),
                    request.col,
                    request.row,
                ));
                let emu = p.emulator.0.get();
                if let Ok(mut vp) = viewports.get_mut(p.entity) {
                    let _ = ViewportChangedRows::from((
                        &mut *vp,
                        &*emu,
                        &mut *p.selection,
                        p.copy_mode,
                        &p.updates.0,
                    ));
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn select_word(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectWordRequest>>,
    mut processes: Query<SelectionProcess>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes.iter_mut().find(|p| *p.id == request.process_id) {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some(mut p) => {
                let emu = p.emulator.0.get();
                if let Some(range) =
                    Option::from(CellSelection::Word(request.col, request.row, emu))
                {
                    p.selection.0 = Some(range);
                    if let Ok(mut vp) = viewports.get_mut(p.entity) {
                        let upd = &p.updates.0;
                        let _ = ViewportChangedRows::from((
                            &mut *vp,
                            &*emu,
                            &mut *p.selection,
                            p.copy_mode,
                            upd,
                        ));
                    }
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}

fn select_line(
    mut requests: Single<&mut RuntimeInbox<runtime::SelectLineRequest>>,
    mut processes: Query<SelectionProcess>,
    mut viewports: Query<&mut ProcessViewport>,
) {
    while let Ok(request) = requests.0.try_recv() {
        let result = match processes.iter_mut().find(|p| *p.id == request.process_id) {
            None => Err(ProcessRuntimeError::NotFound(request.process_id)),
            Some(mut p) => {
                let emu = p.emulator.0.get();
                if let Some(range) = Option::from(CellSelection::Line(request.row, emu)) {
                    p.selection.0 = Some(range);
                    if let Ok(mut vp) = viewports.get_mut(p.entity) {
                        let upd = &p.updates.0;
                        let _ = ViewportChangedRows::from((
                            &mut *vp,
                            &*emu,
                            &mut *p.selection,
                            p.copy_mode,
                            upd,
                        ));
                    }
                }
                Ok(())
            }
        };
        let _ = request.reply.send(result);
    }
}
