use std::mem;

use vmux_ecs::time::Instant;

use super::cell::{TerminalGrid, TerminalModes, TerminalParser};
use super::media::{DispatchKittyApc, KittyTransferState, MAX_APC_BUFFER_BYTES};
use super::performer::TerminalPerformer;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum ApcScanPhase {
    #[default]
    Normal,
    SawEsc,
    InApc,
    InApcSawEsc,
    IgnoreApc,
    IgnoreApcSawEsc,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ApcBuffer {
    pub(super) phase: ApcScanPhase,
    pub(super) data: Vec<u8>,
}

#[derive(Clone, Copy)]
struct AdvanceVte;

impl
    From<(
        &mut TerminalParser,
        &mut TerminalGrid,
        &mut TerminalModes,
        Instant,
        &[u8],
    )> for AdvanceVte
{
    fn from(
        (parser, grid, modes, now, slice): (
            &mut TerminalParser,
            &mut TerminalGrid,
            &mut TerminalModes,
            Instant,
            &[u8],
        ),
    ) -> Self {
        let mut performer = TerminalPerformer {
            grid,
            modes,
            sixel: &mut parser.sixel,
            now,
        };
        parser.vte.advance(&mut performer, slice);
        Self
    }
}

#[derive(Clone, Copy)]
struct StepApcPayload;

impl
    From<(
        &mut ApcBuffer,
        &mut TerminalGrid,
        bool,
        &mut KittyTransferState,
        u8,
    )> for StepApcPayload
{
    fn from(
        (apc, grid, alt_screen, kitty, byte): (
            &mut ApcBuffer,
            &mut TerminalGrid,
            bool,
            &mut KittyTransferState,
            u8,
        ),
    ) -> Self {
        match apc.phase {
            ApcScanPhase::InApc => {
                if byte == 0x1B {
                    apc.phase = ApcScanPhase::InApcSawEsc;
                } else if apc.data.is_empty() && byte != b'G' {
                    apc.phase = ApcScanPhase::IgnoreApc;
                } else if apc.data.len() >= MAX_APC_BUFFER_BYTES {
                    apc.data.clear();
                    apc.phase = ApcScanPhase::IgnoreApc;
                } else {
                    apc.data.push(byte);
                }
            }
            ApcScanPhase::InApcSawEsc => {
                if byte == b'\\' {
                    let payload = mem::take(&mut apc.data);
                    apc.phase = ApcScanPhase::Normal;
                    if payload.first() == Some(&b'G') {
                        let _ = DispatchKittyApc::from((grid, alt_screen, kitty, &payload[1..]));
                    }
                } else if byte == 0x1B {
                    if apc.data.len() >= MAX_APC_BUFFER_BYTES {
                        apc.data.clear();
                        apc.phase = ApcScanPhase::IgnoreApcSawEsc;
                    } else {
                        apc.data.push(0x1B);
                    }
                } else if apc.data.len() + 2 > MAX_APC_BUFFER_BYTES {
                    apc.data.clear();
                    apc.phase = ApcScanPhase::IgnoreApc;
                } else {
                    apc.data.push(0x1B);
                    apc.data.push(byte);
                    apc.phase = ApcScanPhase::InApc;
                }
            }
            ApcScanPhase::IgnoreApc => {
                if byte == 0x1B {
                    apc.phase = ApcScanPhase::IgnoreApcSawEsc;
                }
            }
            ApcScanPhase::IgnoreApcSawEsc => {
                if byte == b'\\' {
                    apc.phase = ApcScanPhase::Normal;
                } else if byte != 0x1B {
                    apc.phase = ApcScanPhase::IgnoreApc;
                }
            }
            ApcScanPhase::Normal | ApcScanPhase::SawEsc => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct AdvanceWithApc;

impl
    From<(
        &mut TerminalParser,
        &mut TerminalGrid,
        &mut TerminalModes,
        Instant,
        &[u8],
    )> for AdvanceWithApc
{
    fn from(
        (parser, grid, modes, now, bytes): (
            &mut TerminalParser,
            &mut TerminalGrid,
            &mut TerminalModes,
            Instant,
            &[u8],
        ),
    ) -> Self {
        let mut idx = 0usize;
        while idx < bytes.len() {
            match parser.apc.phase {
                ApcScanPhase::Normal => {
                    if let Some(rel) = bytes[idx..].iter().position(|&b| b == 0x1B) {
                        let esc_pos = idx + rel;
                        if esc_pos > idx {
                            let _ = AdvanceVte::from((
                                &mut *parser,
                                &mut *grid,
                                &mut *modes,
                                now,
                                &bytes[idx..esc_pos],
                            ));
                        }
                        if esc_pos + 1 < bytes.len() {
                            if bytes[esc_pos + 1] == b'_' {
                                parser.apc.data.clear();
                                parser.apc.phase = ApcScanPhase::InApc;
                                idx = esc_pos + 2;
                            } else {
                                let _ = AdvanceVte::from((
                                    &mut *parser,
                                    &mut *grid,
                                    &mut *modes,
                                    now,
                                    &[0x1B][..],
                                ));
                                idx = esc_pos + 1;
                            }
                        } else {
                            parser.apc.phase = ApcScanPhase::SawEsc;
                            idx = bytes.len();
                        }
                    } else {
                        let _ = AdvanceVte::from((
                            &mut *parser,
                            &mut *grid,
                            &mut *modes,
                            now,
                            &bytes[idx..],
                        ));
                        idx = bytes.len();
                    }
                }
                ApcScanPhase::SawEsc => {
                    let byte = bytes[idx];
                    if byte == b'_' {
                        parser.apc.data.clear();
                        parser.apc.phase = ApcScanPhase::InApc;
                        idx += 1;
                    } else if byte == 0x1B {
                        let _ = AdvanceVte::from((
                            &mut *parser,
                            &mut *grid,
                            &mut *modes,
                            now,
                            &[0x1B][..],
                        ));
                        idx += 1;
                    } else {
                        let _ = AdvanceVte::from((
                            &mut *parser,
                            &mut *grid,
                            &mut *modes,
                            now,
                            &[0x1B][..],
                        ));
                        parser.apc.phase = ApcScanPhase::Normal;
                    }
                }
                ApcScanPhase::InApc
                | ApcScanPhase::InApcSawEsc
                | ApcScanPhase::IgnoreApc
                | ApcScanPhase::IgnoreApcSawEsc => {
                    let _ = StepApcPayload::from((
                        &mut parser.apc,
                        &mut *grid,
                        modes.alt_screen,
                        &mut parser.kitty,
                        bytes[idx],
                    ));
                    idx += 1;
                }
            }
        }
        Self
    }
}
