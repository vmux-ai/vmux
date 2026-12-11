use crate::core::prelude::{EXTENSIONS_SWITCH, IntoString};
use crate::render_process::cef_api_handler::CefApiHandler;
use crate::util::json_to_v8;
use crate::util::v8_accessor::V8DefaultAccessorBuilder;
use crate::util::v8_interceptor::V8DefaultInterceptorBuilder;
use cef::rc::{Rc, RcImpl};
use cef::{
    Browser, CefString, DictionaryValue, Frame, ImplBinaryValue, ImplBrowser, ImplCommandLine,
    ImplDictionaryValue, ImplFrame, ImplListValue, ImplProcessMessage, ImplRenderProcessHandler,
    ImplV8Context, ImplV8Exception, ImplV8Value, ProcessId, ProcessMessage, V8Context, V8Handler,
    V8Propertyattribute, V8Value, WrapRenderProcessHandler, command_line_get_global,
    process_message_create, sys, v8_value_create_array_buffer_with_copy, v8_value_create_function,
    v8_value_create_object, v8_value_create_string,
};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::os::raw::c_int;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

const MAX_LISTENERS_PER_CHANNEL: usize = 64;
const MAX_CHANNELS_PER_BROWSER: usize = 256;

struct InitScript {
    source: String,
    url: String,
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
    fn register_browser(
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

    fn set_ipc_epoch(&mut self, browser_id: c_int, epoch: u64) {
        self.browsers.entry(browser_id).or_default().ipc_epoch = Some(epoch);
    }

    fn surface_generation(&self, browser_id: c_int) -> Option<u64> {
        self.browsers
            .get(&browser_id)
            .and_then(|state| state.surface_generation)
    }

    fn ipc_epoch(&self, browser_id: c_int) -> Option<u64> {
        self.browsers
            .get(&browser_id)
            .and_then(|state| state.ipc_epoch)
    }

    fn init_script_for(&self, browser_id: c_int, frame_url: &str, is_main: bool) -> Option<String> {
        let script = self.browsers.get(&browser_id)?.init_script.as_ref()?;
        should_inject_init_script(&script.url, frame_url, is_main).then(|| script.source.clone())
    }

    fn add_listener(&mut self, browser_id: c_int, token: String, id: String, callback: T) {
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

    fn listeners(&self, browser_id: c_int, token: &str, id: &str) -> Option<Vec<T>> {
        self.browsers
            .get(&browser_id)?
            .listeners
            .get(&(token.to_string(), id.to_string()))
            .cloned()
    }

    fn release_context(&mut self, browser_id: c_int, token: &str) {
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

    fn release_active_context(&mut self, browser_id: c_int) {
        if let Some(token) = self
            .browsers
            .get(&browser_id)
            .and_then(|state| state.active_main_token.clone())
        {
            self.release_context(browser_id, &token);
        }
    }

    fn destroy_browser(&mut self, browser_id: c_int) {
        self.browsers.remove(&browser_id);
    }
}

impl RenderBrowserRegistry {
    pub(crate) fn register_listener(
        browser_id: c_int,
        token: String,
        id: String,
        callback: V8Value,
    ) {
        if let Ok(mut registry) = RENDER_BROWSERS.lock() {
            registry.add_listener(browser_id, token, id, callback);
        }
    }
}

static RENDER_BROWSERS: LazyLock<Mutex<RenderBrowserRegistry>> =
    LazyLock::new(|| Mutex::new(RenderBrowserRegistry::default()));

static NEXT_BIN_DOCUMENT_REVISION: AtomicU64 = AtomicU64::new(0);
pub const INIT_SCRIPT_KEY: &str = "init_script";
pub const INIT_SCRIPT_URL_KEY: &str = "init_script_url";
pub const BIN_IPC_SURFACE_GENERATION_KEY: &str = "bin_ipc_surface_generation";
pub const BIN_IPC_EPOCH_KEY: &str = "bin_ipc_epoch";

pub const PROCESS_MESSAGE_HOST_EMIT: &str = "host-emit";
pub const PROCESS_MESSAGE_JS_EMIT: &str = "js-emit";
pub const PROCESS_MESSAGE_HISTORY_SWIPE: &str = "history-swipe";
pub const PROCESS_MESSAGE_BIN_HOST_EMIT: &str = "bin-host-emit";
pub const PROCESS_MESSAGE_BIN_JS_EMIT: &str = "bin-js-emit";
pub const PROCESS_MESSAGE_BIN_DOCUMENT_CONTEXT: &str = "bin-document-context";
pub const PROCESS_MESSAGE_BIN_IPC_EPOCH: &str = "bin-ipc-epoch";
pub const PROCESS_MESSAGE_SNAPSHOT: &str = "vmux-snapshot";
pub const PROCESS_MESSAGE_SNAPSHOT_RESULT: &str = "vmux-snapshot-result";

const BIN_DOCUMENT_IDENTITY_KEY: &str = "__vmuxBinDocumentIdentity";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BinDocumentIdentity {
    pub(crate) surface_generation: u64,
    pub(crate) navigation_revision: u64,
}

impl BinDocumentIdentity {
    fn next(surface_generation: u64) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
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
        Self {
            surface_generation,
            navigation_revision,
        }
    }

    fn bind(browser: &mut Browser, frame: &mut Frame, context: &mut V8Context) {
        if frame.is_main() == 0 || !crate::util::has_embedded_scheme(&frame.url().into_string()) {
            return;
        }
        let browser_id = browser.identifier();
        let Some(surface_generation) = RENDER_BROWSERS
            .lock()
            .ok()
            .and_then(|registry| registry.surface_generation(browser_id))
        else {
            return;
        };
        let identity = Self::next(surface_generation);
        if !identity.install(context) {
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
        let token = identity.token();
        arguments.set_string(0, Some(&token.as_str().into()));
        frame.send_process_message(
            ProcessId::from(cef_dll_sys::cef_process_id_t::PID_BROWSER),
            Some(&mut process),
        );
    }

    fn install(self, context: &mut V8Context) -> bool {
        if context.enter() == 0 {
            return false;
        }
        let installed = context.global().is_some_and(|global| {
            let token = self.token();
            let mut identity = v8_value_create_string(Some(&token.as_str().into()));
            let attributes = sys::cef_v8_propertyattribute_t(
                [
                    sys::cef_v8_propertyattribute_t::V8_PROPERTY_ATTRIBUTE_READONLY,
                    sys::cef_v8_propertyattribute_t::V8_PROPERTY_ATTRIBUTE_DONTENUM,
                    sys::cef_v8_propertyattribute_t::V8_PROPERTY_ATTRIBUTE_DONTDELETE,
                ]
                .into_iter()
                .fold(0, |value, attribute| value | attribute.0),
            )
            .into();
            global.set_value_bykey(
                Some(&BIN_DOCUMENT_IDENTITY_KEY.into()),
                identity.as_mut(),
                attributes,
            ) != 0
        });
        context.exit();
        installed
    }

    pub(crate) fn current_token(context: &V8Context) -> Option<String> {
        let global = context.global()?;
        let identity = global.value_bykey(Some(&BIN_DOCUMENT_IDENTITY_KEY.into()))?;
        if !identity.is_string().is_positive() {
            return None;
        }
        let token = identity.string_value().into_string();
        Self::from_token(&token)?;
        Some(token)
    }

    fn token(self) -> String {
        format!(
            "{:016x}{:016x}",
            self.surface_generation, self.navigation_revision
        )
    }

    fn from_token(token: &str) -> Option<Self> {
        if token.len() != 32 || !token.is_ascii() {
            return None;
        }
        let surface_generation = u64::from_str_radix(&token[..16], 16).ok()?;
        let navigation_revision = u64::from_str_radix(&token[16..], 16).ok()?;
        (surface_generation != 0 && navigation_revision != 0).then_some(Self {
            surface_generation,
            navigation_revision,
        })
    }
}

pub(crate) fn current_bin_ipc_epoch(context: &V8Context) -> Option<u64> {
    let browser = context.browser()?;
    RENDER_BROWSERS
        .lock()
        .ok()
        .and_then(|registry| registry.ipc_epoch(browser.identifier()))
}

pub struct RenderProcessHandlerBuilder {
    object: *mut RcImpl<sys::_cef_render_process_handler_t, Self>,
}

impl RenderProcessHandlerBuilder {
    pub fn build() -> RenderProcessHandlerBuilder {
        RenderProcessHandlerBuilder {
            object: core::ptr::null_mut(),
        }
    }

    fn load_embedded_config_from_command_line() -> Option<crate::util::CefEmbeddedPageConfig> {
        let cmd_line = command_line_get_global()?;
        if cmd_line.has_switch(Some(&crate::util::EMBEDDED_CONFIG_SWITCH.into())) == 0 {
            return None;
        }
        let json = cmd_line
            .switch_value(Some(&crate::util::EMBEDDED_CONFIG_SWITCH.into()))
            .into_string();
        if json.is_empty() {
            return None;
        }
        serde_json::from_str::<crate::util::CefEmbeddedPageConfig>(&json).ok()
    }
}

impl WrapRenderProcessHandler for RenderProcessHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_render_process_handler_t, Self>) {
        self.object = object;
    }
}

impl Rc for RenderProcessHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            std::mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for RenderProcessHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self { object }
    }
}

impl ImplRenderProcessHandler for RenderProcessHandlerBuilder {
    fn on_web_kit_initialized(&self) {
        if let Some(config) = Self::load_embedded_config_from_command_line() {
            let config: crate::util::CefEmbeddedPageConfig = config;
            crate::util::try_set_cef_embedded_page_config(config);
        }
    }

    fn on_browser_created(
        &self,
        browser: Option<&mut Browser>,
        extra: Option<&mut DictionaryValue>,
    ) {
        if let (Some(browser), Some(extra)) = (browser, extra) {
            let id = browser.identifier();
            let surface_generation = extra
                .string(Some(&BIN_IPC_SURFACE_GENERATION_KEY.into()))
                .into_string()
                .parse::<u64>()
                .ok();
            let ipc_epoch = extra
                .string(Some(&BIN_IPC_EPOCH_KEY.into()))
                .into_string()
                .parse::<u64>()
                .ok();
            let script = extra.string(Some(&INIT_SCRIPT_KEY.into())).into_string();
            let init_script = (!script.is_empty()).then(|| InitScript {
                source: script,
                url: extra
                    .string(Some(&INIT_SCRIPT_URL_KEY.into()))
                    .into_string(),
            });
            if let Ok(mut registry) = RENDER_BROWSERS.lock() {
                registry.register_browser(id, surface_generation, ipc_epoch, init_script);
            }
        }
    }

    fn on_context_created(
        &self,
        browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        context: Option<&mut V8Context>,
    ) {
        if let Some(context) = context
            && let Some(frame) = frame
            && let Some(browser) = browser
        {
            bind_cef_api(context);
            eval_extensions_from_command_line(context);
            BinDocumentIdentity::bind(browser, frame, context);
            inject_initialize_scripts(browser, context, frame);
        }
    }

    fn on_context_released(
        &self,
        browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        context: Option<&mut V8Context>,
    ) {
        let Some(browser) = browser else {
            return;
        };
        let Some(frame) = frame else {
            return;
        };
        if frame.is_main() == 0 {
            return;
        }
        let token = context.and_then(|context| {
            if context.enter() == 0 {
                return None;
            }
            let token = BinDocumentIdentity::current_token(context);
            context.exit();
            token
        });
        if let Ok(mut registry) = RENDER_BROWSERS.lock() {
            if let Some(token) = token {
                registry.release_context(browser.identifier(), &token);
            } else {
                registry.release_active_context(browser.identifier());
            }
        }
    }

    fn on_browser_destroyed(&self, browser: Option<&mut Browser>) {
        if let Some(browser) = browser
            && let Ok(mut registry) = RENDER_BROWSERS.lock()
        {
            registry.destroy_browser(browser.identifier());
        }
    }

    fn on_process_message_received(
        &self,
        _browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        _: ProcessId,
        message: Option<&mut ProcessMessage>,
    ) -> c_int {
        let name = message.as_ref().map(|m| m.name().into_string());
        if name.as_deref() == Some(PROCESS_MESSAGE_SNAPSHOT) {
            if let (Some(message), Some(frame)) = (message, frame) {
                let request_id = message
                    .argument_list()
                    .map(|args| args.string(0).into_string())
                    .unwrap_or_default();
                crate::dom_snapshot::request_dom_snapshot(&*frame, &request_id);
            }
            return 1;
        }
        if name.as_deref() == Some(PROCESS_MESSAGE_BIN_IPC_EPOCH) {
            if let (Some(browser), Some(message)) = (_browser, message)
                && let Some(arguments) = message.argument_list()
                && let Ok(epoch) = arguments.string(0).into_string().parse::<u64>()
                && let Ok(mut registry) = RENDER_BROWSERS.lock()
            {
                registry.set_ipc_epoch(browser.identifier(), epoch);
            }
            return 1;
        }
        if let Some(browser) = _browser
            && let Some(message) = message
            && let Some(frame) = frame
            && crate::util::has_embedded_scheme(&frame.url().into_string())
        {
            let browser_id = browser.identifier();
            match message.name().into_string().as_str() {
                PROCESS_MESSAGE_HOST_EMIT => {
                    if let Some(ctx) = frame.v8_context() {
                        handle_listen_message(message, browser_id, ctx);
                    }
                }
                PROCESS_MESSAGE_BIN_HOST_EMIT => {
                    if let Some(ctx) = frame.v8_context() {
                        handle_bin_listen_message(message, browser_id, ctx);
                    }
                }
                _ => {}
            }
        };
        1
    }

    #[inline]
    fn get_raw(&self) -> *mut sys::_cef_render_process_handler_t {
        self.object.cast()
    }
}

fn inject_initialize_scripts(browser: &mut Browser, context: &mut V8Context, frame: &mut Frame) {
    let id = browser.identifier();
    let frame_url = frame.url().into_string();
    let script = RENDER_BROWSERS
        .lock()
        .ok()
        .and_then(|registry| registry.init_script_for(id, &frame_url, frame.is_main() != 0))
        .map(|source| CefString::from(source.as_str()));
    if let Some(script) = script {
        context.enter();
        let mut retval: Option<V8Value> = None;
        let mut exception: Option<cef::V8Exception> = None;
        let result = context.eval(
            Some(&script),
            Some(&(&frame.url()).into()),
            0,
            Some(&mut retval),
            Some(&mut exception),
        );
        if result == 0 {
            if let Some(ex) = exception {
                eprintln!(
                    "bevy_cef: eval failed - message: {}, line: {}, column: {}",
                    ex.message().into_string(),
                    ex.line_number(),
                    ex.start_column(),
                );
            } else {
                eprintln!("bevy_cef: eval failed with no exception details");
            }
        } else {
        }
        context.exit();
    }
}

fn should_inject_init_script(expected_url: &str, frame_url: &str, is_main: bool) -> bool {
    is_main && expected_url == frame_url
}

#[cfg(test)]
mod tests {
    use super::{MAX_CHANNELS_PER_BROWSER, RenderBrowserRegistry, should_inject_init_script};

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
}

fn handle_listen_message(message: &ProcessMessage, browser_id: c_int, mut ctx: V8Context) {
    let Some(argument_list) = message.argument_list() else {
        return;
    };
    let Some((token, epoch)) = parse_host_message_auth(&argument_list) else {
        return;
    };
    let id = argument_list.string(0).into_string();
    let payload = argument_list.string(1).into_string();

    let Ok(value) = serde_json::from_str::<serde_json::Value>(&payload) else {
        return;
    };

    // Host can emit before JS calls `cef.listen` (e.g. WASM boot). Do not call `ctx.enter()` or
    // allocate V8 objects when there is no listener — that triggered Blink "HandleScope" fatals.
    let callbacks = {
        let Ok(registry) = RENDER_BROWSERS.lock() else {
            return;
        };
        if registry.ipc_epoch(browser_id) != Some(epoch) {
            return;
        }
        registry.listeners(browser_id, &token, &id)
    };
    let Some(callbacks) = callbacks else {
        return;
    };

    if ctx.enter().is_positive() {
        if BinDocumentIdentity::current_token(&ctx).as_deref() == Some(token.as_str()) {
            for callback in callbacks {
                let mut obj = v8_value_create_object(
                    Some(&mut V8DefaultAccessorBuilder::build()),
                    Some(&mut V8DefaultInterceptorBuilder::build()),
                );
                if let Some(arg) = json_to_v8(value.clone()) {
                    let _ = callback.execute_function_with_context(
                        Some(&mut ctx),
                        obj.as_mut(),
                        Some(&[Some(arg)]),
                    );
                }
            }
        }
        ctx.exit();
    }
}

fn handle_bin_listen_message(message: &ProcessMessage, browser_id: c_int, mut ctx: V8Context) {
    let Some(argument_list) = message.argument_list() else {
        return;
    };
    let Some((token, epoch)) = parse_host_message_auth(&argument_list) else {
        return;
    };
    let id = argument_list.string(0).into_string();
    // CEF rejects zero-length BinaryValue, so empty payloads arrive without arg 1.
    // Treat absent binary as empty bytes.
    let mut buffer = match argument_list.binary(1) {
        Some(binary) => {
            let len = binary.size();
            let mut buf = vec![0u8; len];
            binary.data(Some(&mut buf), 0);
            buf
        }
        None => Vec::new(),
    };
    let len = buffer.len();

    let callbacks = {
        let Ok(registry) = RENDER_BROWSERS.lock() else {
            return;
        };
        if registry.ipc_epoch(browser_id) != Some(epoch) {
            return;
        }
        registry.listeners(browser_id, &token, &id)
    };
    let Some(callbacks) = callbacks else {
        return;
    };

    if ctx.enter().is_positive() {
        if BinDocumentIdentity::current_token(&ctx).as_deref() == Some(token.as_str()) {
            for callback in callbacks {
                let array_buffer = v8_value_create_array_buffer_with_copy(buffer.as_mut_ptr(), len);
                let mut this = v8_value_create_object(
                    Some(&mut V8DefaultAccessorBuilder::build()),
                    Some(&mut V8DefaultInterceptorBuilder::build()),
                );
                let _ = callback.execute_function_with_context(
                    Some(&mut ctx),
                    this.as_mut(),
                    Some(&[array_buffer]),
                );
            }
        }
        ctx.exit();
    }
}

fn parse_host_message_auth(arguments: &cef::ListValue) -> Option<(String, u64)> {
    let token = arguments.string(2).into_string();
    BinDocumentIdentity::from_token(&token)?;
    let epoch = arguments.string(3).into_string().parse::<u64>().ok()?;
    Some((token, epoch))
}

fn bind_cef_api(context: &V8Context) {
    let Some(global) = context.global() else {
        return;
    };
    let Some(mut cef) = v8_value_create_object(None, None) else {
        return;
    };
    let mut handler = V8Handler::new(CefApiHandler::default());
    for (js_name, native_name) in [
        ("emit", "__cef_emit"),
        ("listen", "__cef_listen"),
        ("binEmit", "__cef_bin_emit"),
        ("binListen", "__cef_listen"),
        ("historySwipe", "__cef_history_swipe"),
    ] {
        let Some(mut function) =
            v8_value_create_function(Some(&CefString::from(native_name)), Some(&mut handler))
        else {
            return;
        };
        if cef.set_value_bykey(
            Some(&CefString::from(js_name)),
            Some(&mut function),
            V8Propertyattribute::default(),
        ) == 0
        {
            return;
        }
    }
    let _ = global.set_value_bykey(
        Some(&CefString::from("cef")),
        Some(&mut cef),
        V8Propertyattribute::default(),
    );
}

fn eval_extensions_from_command_line(context: &V8Context) {
    static EXTENSIONS: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| {
        let Some(cmd_line) = command_line_get_global() else {
            return BTreeMap::new();
        };
        if cmd_line.has_switch(Some(&EXTENSIONS_SWITCH.into())) == 0 {
            return BTreeMap::new();
        }
        let json = cmd_line
            .switch_value(Some(&EXTENSIONS_SWITCH.into()))
            .into_string();
        if json.is_empty() {
            return BTreeMap::new();
        }
        serde_json::from_str::<BTreeMap<String, String>>(&json).unwrap_or_default()
    });

    for (name, code) in EXTENSIONS.iter().filter(|(_, code)| !code.is_empty()) {
        let url = format!("cef://localhost/__extensions__/{name}.js");
        let mut retval: Option<V8Value> = None;
        let mut exception: Option<cef::V8Exception> = None;
        let _ = context.eval(
            Some(&CefString::from(code.as_str())),
            Some(&CefString::from(url.as_str())),
            0,
            Some(&mut retval),
            Some(&mut exception),
        );
    }
}

#[cfg(test)]
mod token_tests {
    use super::*;

    #[test]
    fn bin_document_identity_from_token_rejects_non_ascii_32_byte_string() {
        let non_ascii = format!("a{}a", "é".repeat(15));
        assert_eq!(non_ascii.len(), 32);
        assert_eq!(BinDocumentIdentity::from_token(&non_ascii), None);
    }
}
