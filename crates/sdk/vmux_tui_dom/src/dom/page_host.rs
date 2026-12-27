use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use vmux_ecs::clipboard::Clipboard;
use vmux_ui::transport::{BytesListener, HostBinding, HostEffect, PageHost};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Osc52Sequence(pub String);

impl From<(&str, bool)> for Osc52Sequence {
    fn from((text, tmux): (&str, bool)) -> Self {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bytes = text.as_bytes();
        let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0];
            let b1 = chunk.get(1).copied().unwrap_or(0);
            let b2 = chunk.get(2).copied().unwrap_or(0);
            encoded.push(TABLE[usize::from(b0 >> 2)] as char);
            encoded.push(TABLE[usize::from(((b0 & 0x03) << 4) | (b1 >> 4))] as char);
            if chunk.len() > 1 {
                encoded.push(TABLE[usize::from(((b1 & 0x0f) << 2) | (b2 >> 6))] as char);
            } else {
                encoded.push('=');
            }
            if chunk.len() > 2 {
                encoded.push(TABLE[usize::from(b2 & 0x3f)] as char);
            } else {
                encoded.push('=');
            }
        }
        if tmux {
            Self(format!("\x1bPtmux;\x1b\x1b]52;c;{encoded}\x07\x1b\\"))
        } else {
            Self(format!("\x1b]52;c;{encoded}\x07"))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TuiEffect {
    Focus(String),
    ScrollTo { id: String, row: u16 },
    RevealFirst { ids: Vec<String>, centered: bool },
    PlaceCaret { id: String, byte: usize },
    CaretToEnd(String),
    CopyClipboard(String),
}

#[derive(Default)]
struct PageHostState {
    outbound: Vec<(String, Vec<u8>)>,
    listeners: HashMap<String, Vec<BytesListener>>,
    effects: Vec<TuiEffect>,
    navigation_revision: u64,
}

#[derive(Default)]
pub struct TuiPageHost {
    state: RefCell<PageHostState>,
}

impl TuiPageHost {
    pub fn new(navigation_revision: u64) -> Self {
        Self {
            state: RefCell::new(PageHostState {
                navigation_revision,
                ..PageHostState::default()
            }),
        }
    }

    pub fn set_navigation_revision(&self, revision: u64) {
        self.state.borrow_mut().navigation_revision = revision;
    }

    pub fn deliver(&self, id: &str, bytes: &[u8]) -> bool {
        let mut listeners = {
            let mut state = self.state.borrow_mut();
            let Some(entries) = state.listeners.get_mut(id) else {
                return false;
            };
            std::mem::take(entries)
        };
        let mut delivered = false;
        let mut retained = Vec::with_capacity(listeners.len());
        for mut listener in listeners.drain(..) {
            delivered = true;
            if listener(bytes) {
                retained.push(listener);
            }
        }
        if !retained.is_empty() {
            let mut state = self.state.borrow_mut();
            let slot = state.listeners.entry(id.to_string()).or_default();
            retained.append(slot);
            *slot = retained;
        }
        delivered
    }

    pub fn drain_outbound(&self) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut self.state.borrow_mut().outbound)
    }

    pub fn has_outbound(&self) -> bool {
        !self.state.borrow().outbound.is_empty()
    }

    pub fn drain_effects(&self) -> Vec<TuiEffect> {
        std::mem::take(&mut self.state.borrow_mut().effects)
    }
}

pub struct TuiHostBinding(pub Rc<TuiPageHost>);

impl From<TuiHostBinding> for HostBinding {
    fn from(TuiHostBinding(host): TuiHostBinding) -> Self {
        let send_host = Rc::clone(&host);
        let listen_host = Rc::clone(&host);
        let revision_host = Rc::clone(&host);
        let effect_host = host;
        HostBinding::new(PageHost {
            send: Box::new(move |id, bytes| {
                send_host
                    .state
                    .borrow_mut()
                    .outbound
                    .push((id.to_string(), bytes.to_vec()));
                Ok(())
            }),
            listen: Box::new(move |id, on_bytes| {
                listen_host
                    .state
                    .borrow_mut()
                    .listeners
                    .entry(id.to_string())
                    .or_default()
                    .push(on_bytes);
                Ok(())
            }),
            navigation_revision: Some(Box::new(move || {
                revision_host.state.borrow().navigation_revision
            })),
            effect: Some(Box::new(move |effect| match effect {
                HostEffect::Focus { element } => effect_host
                    .state
                    .borrow_mut()
                    .effects
                    .push(TuiEffect::Focus(element)),
                HostEffect::ScrollIntoView { element }
                | HostEffect::ScrollIntoViewVertical { element } => {
                    effect_host
                        .state
                        .borrow_mut()
                        .effects
                        .push(TuiEffect::RevealFirst {
                            ids: vec![element],
                            centered: false,
                        });
                }
                HostEffect::RevealFirstRendered { elements, centered } => {
                    effect_host
                        .state
                        .borrow_mut()
                        .effects
                        .push(TuiEffect::RevealFirst {
                            ids: elements,
                            centered,
                        });
                }
                HostEffect::ScrollTo { element, top }
                | HostEffect::ScrollToSmooth { element, top } => {
                    effect_host
                        .state
                        .borrow_mut()
                        .effects
                        .push(TuiEffect::ScrollTo {
                            id: element,
                            row: top.max(0.0).round() as u16,
                        });
                }
                HostEffect::PlaceCaret { element, byte } => {
                    effect_host
                        .state
                        .borrow_mut()
                        .effects
                        .push(TuiEffect::PlaceCaret { id: element, byte });
                }
                HostEffect::CaretToEnd { element } => {
                    effect_host
                        .state
                        .borrow_mut()
                        .effects
                        .push(TuiEffect::CaretToEnd(element));
                }
                HostEffect::WriteClipboard { text } => {
                    Clipboard::write(text.clone());
                    effect_host
                        .state
                        .borrow_mut()
                        .effects
                        .push(TuiEffect::CopyClipboard(text));
                }
                _ => {}
            })),
            ..PageHost::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Osc52Sequence;

    #[test]
    fn osc52_encodes_plain_and_tmux_passthrough_sequences() {
        let plain = Osc52Sequence::from(("hello", false));
        assert_eq!(plain.0, "\x1b]52;c;aGVsbG8=\x07");

        let tmux = Osc52Sequence::from(("hello", true));
        assert_eq!(tmux.0, "\x1bPtmux;\x1b\x1b]52;c;aGVsbG8=\x07\x1b\\");

        let utf8 = Osc52Sequence::from(("日本", false));
        assert_eq!(utf8.0, "\x1b]52;c;5pel5pys\x07");
    }
}
