use std::cell::RefCell;
use std::collections::HashMap;

use vmux_ui::hooks::EventListenerError;
use vmux_ui::transport::{BytesListener, PageHost};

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

impl PageHost for TuiPageHost {
    fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        self.state
            .borrow_mut()
            .outbound
            .push((id.to_string(), bytes.to_vec()));
        Ok(())
    }

    fn navigation_revision(&self) -> u64 {
        self.state.borrow().navigation_revision
    }

    fn listen(&self, id: &str, on_bytes: BytesListener) -> Result<(), EventListenerError> {
        self.state
            .borrow_mut()
            .listeners
            .entry(id.to_string())
            .or_default()
            .push(on_bytes);
        Ok(())
    }

    fn focus_element(&self, element_id: &str) {
        self.state
            .borrow_mut()
            .effects
            .push(TuiEffect::Focus(element_id.to_string()));
    }

    fn scroll_element_into_view(&self, element_id: &str) {
        self.state
            .borrow_mut()
            .effects
            .push(TuiEffect::RevealFirst {
                ids: vec![element_id.to_string()],
                centered: false,
            });
    }

    fn scroll_element_into_view_vertical(&self, element_id: &str) {
        self.scroll_element_into_view(element_id);
    }

    fn reveal_first_rendered(&self, element_ids: &[&str], centered: bool) {
        self.state
            .borrow_mut()
            .effects
            .push(TuiEffect::RevealFirst {
                ids: element_ids.iter().map(|id| (*id).to_string()).collect(),
                centered,
            });
    }

    fn scroll_element_to(&self, element_id: &str, top: f64) {
        self.state.borrow_mut().effects.push(TuiEffect::ScrollTo {
            id: element_id.to_string(),
            row: top.max(0.0).round() as u16,
        });
    }

    fn place_caret(&self, element_id: &str, byte: usize) {
        self.state.borrow_mut().effects.push(TuiEffect::PlaceCaret {
            id: element_id.to_string(),
            byte,
        });
    }

    fn caret_to_end(&self, element_id: &str) {
        self.state
            .borrow_mut()
            .effects
            .push(TuiEffect::CaretToEnd(element_id.to_string()));
    }

    fn write_to_clipboard(&self, text: &str) {
        vmux_ecs::clipboard::Clipboard::write(text.to_string());
        self.state
            .borrow_mut()
            .effects
            .push(TuiEffect::CopyClipboard(text.to_string()));
    }
}
