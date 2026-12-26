use cef::sys::cef_v8_propertyattribute_t;
use cef_dll_sys::cef_process_id_t;
use std::collections::{HashMap, VecDeque};
use std::os::raw::c_int;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cef::{
    Browser, Frame, ImplBrowser, ImplFrame, ImplListValue, ImplProcessMessage, ImplV8Context,
    ImplV8Value, ProcessId, V8Context, V8Value, process_message_create, sys,
    v8_value_create_string,
};

use crate::embedded_page::{CefEmbeddedPageEnvConfig, has_embedded_scheme_with};
use crate::render_process::render_process_handler::PROCESS_MESSAGE_BIN_DOCUMENT_CONTEXT;
use crate::v8::cef_string_into_string;

const MAX_LISTENERS_PER_CHANNEL: usize = 64;
const MAX_CHANNELS_PER_BROWSER: usize = 256;
const BIN_DOCUMENT_IDENTITY_KEY: &str = "__vmuxBinDocumentIdentity";

static NEXT_BIN_DOCUMENT_REVISION: AtomicU64 = AtomicU64::new(0);

pub(crate) struct InitScript {
    pub(crate) source: String,
    pub(crate) url: String,
}

struct RenderBrowserState<T = V8Value> {
    surface_generation: Option<u64>,
    ipc_epoch: Option<u64>,
    init_script: Option<InitScript>,
    active_main_token: Option<String>,
    listeners: HashMap<(String, String), Vec<T>>,
    channel_order: VecDeque<(String, String)>,
}

impl<T> Default for RenderBrowserState<T> {
    fn default() -> Self {
        Self {
            surface_generation: None,
            ipc_epoch: None,
            init_script: None,
            active_main_token: None,
            listeners: HashMap::new(),
            channel_order: VecDeque::new(),
        }
    }
}

pub(crate) struct RenderBrowserRegistry<T = V8Value> {
    browsers: HashMap<c_int, RenderBrowserState<T>>,
}

impl<T> Default for RenderBrowserRegistry<T> {
    fn default() -> Self {
        Self {
            browsers: HashMap::new(),
        }
    }
}

impl<T: Clone> RenderBrowserRegistry<T> {
    pub(crate) fn register_browser(
        &mut self,
        browser_id: c_int,
        surface_generation: Option<u64>,
        ipc_epoch: Option<u64>,
        init_script: Option<InitScript>,
    ) {
        self.browsers.insert(
            browser_id,
            RenderBrowserState {
                surface_generation,
                ipc_epoch,
                init_script,
                active_main_token: None,
                listeners: HashMap::new(),
                channel_order: VecDeque::new(),
            },
        );
    }

    pub(crate) fn set_ipc_epoch(&mut self, browser_id: c_int, epoch: u64) {
        self.browsers.entry(browser_id).or_default().ipc_epoch = Some(epoch);
    }

    pub(crate) fn surface_generation(&self, browser_id: c_int) -> Option<u64> {
        self.browsers
            .get(&browser_id)
            .and_then(|state| state.surface_generation)
    }

    pub(crate) fn ipc_epoch(&self, browser_id: c_int) -> Option<u64> {
        self.browsers
            .get(&browser_id)
            .and_then(|state| state.ipc_epoch)
    }

    pub(crate) fn init_script_for(
        &self,
        browser_id: c_int,
        frame_url: &str,
        is_main: bool,
    ) -> Option<String> {
        let script = self.browsers.get(&browser_id)?.init_script.as_ref()?;
        should_inject_init_script(&script.url, frame_url, is_main).then(|| script.source.clone())
    }

    pub(crate) fn add_listener(
        &mut self,
        browser_id: c_int,
        token: String,
        id: String,
        callback: T,
    ) {
        let state = self.browsers.entry(browser_id).or_default();
        state.active_main_token = Some(token.clone());
        let key = (token, id);
        if !state.listeners.contains_key(&key) {
            while state.listeners.len() >= MAX_CHANNELS_PER_BROWSER {
                let Some(oldest) = state.channel_order.pop_front() else {
                    break;
                };
                state.listeners.remove(&oldest);
            }
            state.channel_order.push_back(key.clone());
        }
        let entry = state.listeners.entry(key).or_default();
        if entry.len() >= MAX_LISTENERS_PER_CHANNEL {
            entry.remove(0);
        }
        entry.push(callback);
    }

    pub(crate) fn listeners(&self, browser_id: c_int, token: &str, id: &str) -> Option<Vec<T>> {
        self.browsers
            .get(&browser_id)?
            .listeners
            .get(&(token.to_string(), id.to_string()))
            .cloned()
    }

    pub(crate) fn release_context(&mut self, browser_id: c_int, token: &str) {
        if let Some(state) = self.browsers.get_mut(&browser_id) {
            state
                .listeners
                .retain(|(registered_token, _), _| registered_token != token);
            state
                .channel_order
                .retain(|(registered_token, _)| registered_token != token);
            if state.active_main_token.as_deref() == Some(token) {
                state.active_main_token = None;
            }
        }
    }

    pub(crate) fn release_active_context(&mut self, browser_id: c_int) {
        if let Some(token) = self
            .browsers
            .get(&browser_id)
            .and_then(|state| state.active_main_token.clone())
        {
            self.release_context(browser_id, &token);
        }
    }

    pub(crate) fn destroy_browser(&mut self, browser_id: c_int) {
        self.browsers.remove(&browser_id);
    }
}

#[derive(Default)]
pub(crate) struct RenderProcessState {
    pub(crate) registry: RenderBrowserRegistry,
    pub(crate) embedded_config: CefEmbeddedPageEnvConfig,
    pub(crate) extensions: Option<Vec<(String, String)>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BinDocumentIdentity {
    pub(crate) surface_generation: u64,
    pub(crate) navigation_revision: u64,
}

pub(crate) fn next_bin_document_identity(surface_generation: u64) -> BinDocumentIdentity {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let mut current = NEXT_BIN_DOCUMENT_REVISION.load(Ordering::Acquire);
    let navigation_revision = loop {
        let next = now.max(current.wrapping_add(1).max(1));
        match NEXT_BIN_DOCUMENT_REVISION.compare_exchange_weak(
            current,
            next,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break next,
            Err(observed) => current = observed,
        }
    };
    BinDocumentIdentity {
        surface_generation,
        navigation_revision,
    }
}

pub(crate) fn bin_document_token(identity: BinDocumentIdentity) -> String {
    format!(
        "{:016x}{:016x}",
        identity.surface_generation, identity.navigation_revision
    )
}

pub(crate) fn parse_bin_document_token(token: &str) -> Option<BinDocumentIdentity> {
    if token.len() != 32 || !token.is_ascii() {
        return None;
    }
    let (gen_hex, rev_hex) = token.split_at_checked(16)?;
    let surface_generation = u64::from_str_radix(gen_hex, 16).ok()?;
    let navigation_revision = u64::from_str_radix(rev_hex, 16).ok()?;
    (surface_generation != 0 && navigation_revision != 0).then_some(BinDocumentIdentity {
        surface_generation,
        navigation_revision,
    })
}

pub(crate) fn current_bin_document_token(context: &V8Context) -> Option<String> {
    let global = context.global()?;
    let identity = global.value_bykey(Some(&BIN_DOCUMENT_IDENTITY_KEY.into()))?;
    if !identity.is_string().is_positive() {
        return None;
    }
    let token = cef_string_into_string(identity.string_value());
    parse_bin_document_token(&token)?;
    Some(token)
}

pub(crate) fn install_bin_document_identity(
    identity: BinDocumentIdentity,
    context: &mut V8Context,
) -> bool {
    if context.enter() == 0 {
        return false;
    }
    let installed = context.global().is_some_and(|global| {
        let token = bin_document_token(identity);
        let mut identity_val = v8_value_create_string(Some(&token.as_str().into()));
        let attributes = sys::cef_v8_propertyattribute_t(
            [
                cef_v8_propertyattribute_t::V8_PROPERTY_ATTRIBUTE_READONLY,
                cef_v8_propertyattribute_t::V8_PROPERTY_ATTRIBUTE_DONTENUM,
                cef_v8_propertyattribute_t::V8_PROPERTY_ATTRIBUTE_DONTDELETE,
            ]
            .into_iter()
            .fold(0, |value, attribute| value | attribute.0),
        )
        .into();
        global.set_value_bykey(
            Some(&BIN_DOCUMENT_IDENTITY_KEY.into()),
            identity_val.as_mut(),
            attributes,
        ) != 0
    });
    context.exit();
    installed
}

pub(crate) fn bind_bin_document_identity(
    state: &RenderProcessState,
    browser: &mut Browser,
    frame: &mut Frame,
    context: &mut V8Context,
) {
    let frame_url = cef_string_into_string(frame.url());
    if frame.is_main() == 0 || !has_embedded_scheme_with(&frame_url, &state.embedded_config) {
        return;
    }
    let Some(surface_generation) = state.registry.surface_generation(browser.identifier()) else {
        return;
    };
    let identity = next_bin_document_identity(surface_generation);
    if !install_bin_document_identity(identity, context) {
        return;
    }
    let Some(mut process) =
        process_message_create(Some(&PROCESS_MESSAGE_BIN_DOCUMENT_CONTEXT.into()))
    else {
        return;
    };
    let Some(arguments) = process.argument_list() else {
        return;
    };
    let token = bin_document_token(identity);
    arguments.set_string(0, Some(&token.as_str().into()));
    frame.send_process_message(
        ProcessId::from(cef_process_id_t::PID_BROWSER),
        Some(&mut process),
    );
}

fn should_inject_init_script(expected_url: &str, frame_url: &str, is_main: bool) -> bool {
    is_main && expected_url == frame_url
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_CHANNELS_PER_BROWSER, RenderBrowserRegistry, parse_bin_document_token,
        should_inject_init_script,
    };

    #[test]
    fn init_script_is_scoped_to_initial_main_frame() {
        let expected = "chrome-extension://aaaaaaaa/vmux_bridge.html";
        assert!(should_inject_init_script(expected, expected, true));
        assert!(!should_inject_init_script(expected, expected, false));
        assert!(!should_inject_init_script(
            expected,
            "https://example.com/",
            true
        ));
    }

    #[test]
    fn render_browser_registry_bounds_distinct_channels_and_releases_context_budget() {
        let mut registry = RenderBrowserRegistry::<usize>::default();
        for idx in 0..(MAX_CHANNELS_PER_BROWSER + 5) {
            registry.add_listener(1, "tok-a".to_string(), format!("ch-{idx}"), idx);
        }
        assert!(registry.listeners(1, "tok-a", "ch-0").is_none());
        assert_eq!(
            registry.listeners(1, "tok-a", &format!("ch-{}", MAX_CHANNELS_PER_BROWSER + 4)),
            Some(vec![MAX_CHANNELS_PER_BROWSER + 4])
        );
        assert_eq!(
            registry.browsers.get(&1).unwrap().listeners.len(),
            MAX_CHANNELS_PER_BROWSER
        );

        registry.release_context(1, "tok-a");
        assert!(registry.browsers.get(&1).unwrap().listeners.is_empty());
        assert!(registry.browsers.get(&1).unwrap().channel_order.is_empty());
    }

    #[test]
    fn bin_document_identity_from_token_rejects_non_ascii_32_byte_string() {
        let non_ascii = format!("a{}a", "é".repeat(15));
        assert_eq!(non_ascii.len(), 32);
        assert_eq!(parse_bin_document_token(&non_ascii), None);
    }
}
