use cef_dll_sys::cef_process_id_t;
use std::cell::RefCell;
use std::mem;
use std::rc::Rc;
use std::str;
use std::time::{SystemTime, UNIX_EPOCH};

use bevy_ecs::prelude::{Component, Entity};
use cef::{
    Browser, Frame, ImplBinaryValue, ImplFrame, ImplListValue, ImplProcessMessage, ListValue,
    ProcessId, process_message_create,
};
use vmux_ecs::channel::ChannelSender;

use super::HandledClientMessage;
use crate::render_process::render_process_handler::PROCESS_MESSAGE_BIN_IPC_EPOCH;
use crate::v8::cef_string_into_string;

const BIN_IPC_ENVELOPE_MAGIC: &[u8] = b"vmux-bin-ipc-v1\0";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BinIpcEventRaw {
    pub webview: Entity,
    pub page_url: String,
    pub surface_generation: Option<u64>,
    pub navigation_revision: Option<u64>,
    pub ipc_epoch: Option<u64>,
    pub id: String,
    pub payload: Vec<u8>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BinIpcNavigationRevision(pub u64);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BinIpcSurfaceGeneration(pub u64);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BinIpcBlocked;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BinIpcEpoch(pub u64);

#[derive(Clone, Debug)]
struct PendingDocument {
    token: String,
    navigation_revision: u64,
    page_url: String,
}

#[derive(Debug)]
struct BinIpcState {
    surface_generation: u64,
    navigation_epoch: u64,
    navigation_revision: u64,
    minimum_navigation_revision: u64,
    page_url: String,
    document_token: String,
    pending_document: Option<PendingDocument>,
    blocked: bool,
    ipc_epoch: u64,
}

#[derive(Clone, Debug)]
pub struct BinIpcContext {
    state: Rc<RefCell<BinIpcState>>,
}

impl From<(u64, &str, bool)> for BinIpcContext {
    fn from((surface_generation, page_url, initially_blocked): (u64, &str, bool)) -> Self {
        Self {
            state: Rc::new(RefCell::new(BinIpcState {
                surface_generation,
                navigation_epoch: 1,
                navigation_revision: 0,
                minimum_navigation_revision: 1,
                page_url: page_url.to_string(),
                document_token: String::new(),
                pending_document: None,
                blocked: initially_blocked,
                ipc_epoch: 1,
            })),
        }
    }
}

pub(crate) struct BinIpcLoadingIdentity(pub(crate) u64, pub(crate) u64);

impl From<&BinIpcContext> for BinIpcLoadingIdentity {
    fn from(context: &BinIpcContext) -> Self {
        let state = context.state.borrow();
        Self(state.surface_generation, state.navigation_epoch)
    }
}

pub(crate) enum BinIpcReset {
    Reload,
    History,
}

pub(crate) enum BinIpcNav {
    Navigate,
    Commit,
}

pub(crate) struct BinIpcRevision(pub(crate) u64);

impl From<(&BinIpcContext, BinIpcReset)> for BinIpcRevision {
    fn from((context, reset): (&BinIpcContext, BinIpcReset)) -> Self {
        let mut state = context.state.borrow_mut();
        if matches!(reset, BinIpcReset::History) {
            state.page_url.clear();
        }
        Self(invalidate_state(&mut state))
    }
}

impl From<(&BinIpcContext, BinIpcNav, &str)> for BinIpcRevision {
    fn from((context, nav, page_url): (&BinIpcContext, BinIpcNav, &str)) -> Self {
        let mut state = context.state.borrow_mut();
        let revision = match nav {
            BinIpcNav::Navigate => {
                state.page_url.clear();
                state.page_url.push_str(page_url);
                invalidate_state(&mut state)
            }
            BinIpcNav::Commit => commit_context(&mut state, page_url),
        };
        Self(revision)
    }
}

impl From<&BinIpcContext> for (u64, u64, u64) {
    fn from(context: &BinIpcContext) -> Self {
        let state = context.state.borrow();
        (
            state.surface_generation,
            state.navigation_revision,
            state.ipc_epoch,
        )
    }
}

pub(crate) struct BinIpcAuthorityToken(pub(crate) Option<String>);

impl From<(&BinIpcContext, u64, u64, u64)> for BinIpcAuthorityToken {
    fn from(
        (context, surface_generation, navigation_revision, ipc_epoch): (
            &BinIpcContext,
            u64,
            u64,
            u64,
        ),
    ) -> Self {
        let state = context.state.borrow();
        if state.blocked
            || state.surface_generation != surface_generation
            || state.navigation_revision != navigation_revision
            || state.ipc_epoch != ipc_epoch
        {
            return Self(None);
        }
        let Some((_, token_generation, token_revision)) =
            document_identity_token(&state.document_token)
        else {
            return Self(None);
        };
        Self(
            (token_generation == surface_generation && token_revision == navigation_revision)
                .then(|| state.document_token.clone()),
        )
    }
}

impl From<&BinIpcContext> for Option<(String, u64)> {
    fn from(context: &BinIpcContext) -> Self {
        let (generation, revision, epoch) = <(u64, u64, u64)>::from(context);
        BinIpcAuthorityToken::from((context, generation, revision, epoch))
            .0
            .map(|token| (token, epoch))
    }
}

pub(crate) struct BinIpcBlockUpdate;

impl From<(&BinIpcContext, bool)> for BinIpcBlockUpdate {
    fn from((context, blocked): (&BinIpcContext, bool)) -> Self {
        let mut state = context.state.borrow_mut();
        if state.blocked != blocked {
            state.blocked = blocked;
            state.ipc_epoch = state.ipc_epoch.wrapping_add(1);
        }
        Self
    }
}

fn commit_context(state: &mut BinIpcState, page_url: &str) -> u64 {
    if state
        .pending_document
        .as_ref()
        .is_some_and(|pending| pending.page_url == page_url)
        && let Some(pending) = state.pending_document.take()
    {
        state.page_url.clear();
        state.page_url.push_str(page_url);
        if accept_document_state(state, pending) {
            return state.navigation_revision;
        }
    }
    if state.page_url.is_empty() {
        state.page_url.push_str(page_url);
        return state.navigation_revision;
    }
    if state.page_url == page_url {
        state.navigation_revision
    } else {
        state.page_url.clear();
        state.page_url.push_str(page_url);
        invalidate_state(state)
    }
}

fn invalidate_state(state: &mut BinIpcState) -> u64 {
    state.navigation_epoch = state.navigation_epoch.wrapping_add(1);
    state.document_token.clear();
    state.pending_document = None;
    let current = mem::take(&mut state.navigation_revision);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    state.minimum_navigation_revision = state
        .minimum_navigation_revision
        .max(now.max(current.wrapping_add(1).max(1)));
    0
}

fn bind_document_state(
    state: &mut BinIpcState,
    token: String,
    surface_generation: u64,
    navigation_revision: u64,
    page_url: &str,
) -> bool {
    if surface_generation != state.surface_generation
        || navigation_revision == 0
        || navigation_revision < state.minimum_navigation_revision
    {
        return false;
    }
    let pending = PendingDocument {
        token,
        navigation_revision,
        page_url: page_url.to_string(),
    };
    if !(state.page_url.is_empty() || state.page_url == page_url) {
        state.pending_document = Some(pending);
        return false;
    }
    accept_document_state(state, pending)
}

fn accept_document_state(state: &mut BinIpcState, pending: PendingDocument) -> bool {
    if state.navigation_revision > pending.navigation_revision {
        return false;
    }
    state.navigation_revision = pending.navigation_revision;
    state.minimum_navigation_revision = state
        .minimum_navigation_revision
        .max(pending.navigation_revision);
    state.page_url = pending.page_url;
    state.document_token = pending.token;
    state.pending_document = None;
    true
}

fn matches_token_state(state: &BinIpcState, token: &str) -> bool {
    state.navigation_revision != 0 && state.document_token == token
}

fn decode_bin_ipc_envelope(bytes: &[u8]) -> Option<(String, Vec<u8>)> {
    let id_len_start = BIN_IPC_ENVELOPE_MAGIC.len();
    let id_start = id_len_start + 4;
    if bytes.len() < id_start || !bytes.starts_with(BIN_IPC_ENVELOPE_MAGIC) {
        return None;
    }
    let id_len = u32::from_le_bytes(bytes[id_len_start..id_start].try_into().ok()?) as usize;
    let payload_start = id_start.checked_add(id_len)?;
    if bytes.len() < payload_start {
        return None;
    }
    let id = str::from_utf8(&bytes[id_start..payload_start])
        .ok()?
        .to_string();
    Some((id, bytes[payload_start..].to_vec()))
}

pub struct BinDocumentContextHandler {
    context: BinIpcContext,
}

impl From<BinIpcContext> for BinDocumentContextHandler {
    fn from(context: BinIpcContext) -> Self {
        Self { context }
    }
}

impl
    From<(
        &BinDocumentContextHandler,
        &mut Browser,
        &mut Frame,
        Option<ListValue>,
    )> for HandledClientMessage
{
    fn from(
        (handler, _browser, frame, args): (
            &BinDocumentContextHandler,
            &mut Browser,
            &mut Frame,
            Option<ListValue>,
        ),
    ) -> Self {
        if frame.is_main() == 0 {
            return Self;
        }
        let Some(args) = args else {
            return Self;
        };
        let Some((token, surface_generation, navigation_revision)) = document_identity(&args, 0)
        else {
            return Self;
        };
        let page_url = cef_string_into_string(frame.url());
        bind_document_state(
            &mut handler.context.state.borrow_mut(),
            token,
            surface_generation,
            navigation_revision,
            &page_url,
        );
        if let Some(mut process) =
            process_message_create(Some(&PROCESS_MESSAGE_BIN_IPC_EPOCH.into()))
            && let Some(arguments) = process.argument_list()
        {
            let epoch = <(u64, u64, u64)>::from(&handler.context).2.to_string();
            arguments.set_string(0, Some(&epoch.as_str().into()));
            frame.send_process_message(
                ProcessId::from(cef_process_id_t::PID_RENDERER),
                Some(&mut process),
            );
        }
        Self
    }
}

pub struct BinEmitEventHandler {
    webview: Entity,
    sender: ChannelSender<BinIpcEventRaw>,
    context: BinIpcContext,
}

impl From<(Entity, ChannelSender<BinIpcEventRaw>, BinIpcContext)> for BinEmitEventHandler {
    fn from(
        (webview, sender, context): (Entity, ChannelSender<BinIpcEventRaw>, BinIpcContext),
    ) -> Self {
        Self {
            sender,
            webview,
            context,
        }
    }
}

impl
    From<(
        &BinEmitEventHandler,
        &mut Browser,
        &mut Frame,
        Option<ListValue>,
    )> for HandledClientMessage
{
    fn from(
        (handler, _browser, frame, args): (
            &BinEmitEventHandler,
            &mut Browser,
            &mut Frame,
            Option<ListValue>,
        ),
    ) -> Self {
        if frame.is_main() == 0 {
            return Self;
        }
        let Some(args) = args else {
            return Self;
        };
        let page_url = cef_string_into_string(frame.url());
        let token = cef_string_into_string(args.string(2));
        let Ok(ipc_epoch) = cef_string_into_string(args.string(3)).parse::<u64>() else {
            return Self;
        };
        let (surface_generation, navigation_revision) = {
            let state = handler.context.state.borrow();
            if state.page_url != page_url
                || !matches_token_state(&state, &token)
                || state.ipc_epoch != ipc_epoch
            {
                return Self;
            }
            (state.surface_generation, state.navigation_revision)
        };
        let id = cef_string_into_string(args.string(0));
        let payload_index = if id.is_empty() { 0 } else { 1 };
        let payload = match args.binary(payload_index) {
            Some(binary) => {
                let len = binary.size();
                let mut buf = vec![0u8; len];
                binary.data(Some(&mut buf), 0);
                buf
            }
            None => Vec::new(),
        };
        let (id, payload) = if id.is_empty() {
            decode_bin_ipc_envelope(&payload).unwrap_or((id, payload))
        } else {
            (id, payload)
        };
        let _ = handler.sender.send(BinIpcEventRaw {
            webview: handler.webview,
            page_url,
            surface_generation: Some(surface_generation),
            navigation_revision: Some(navigation_revision),
            ipc_epoch: Some(ipc_epoch),
            id,
            payload,
        });
        Self
    }
}

fn document_identity(args: &ListValue, index: usize) -> Option<(String, u64, u64)> {
    let token = cef_string_into_string(args.string(index));
    document_identity_token(&token)
}

fn document_identity_token(token: &str) -> Option<(String, u64, u64)> {
    if token.len() != 32 || !token.is_ascii() {
        return None;
    }
    let (gen_hex, rev_hex) = token.split_at_checked(16)?;
    let surface_generation = u64::from_str_radix(gen_hex, 16).ok()?;
    let navigation_revision = u64::from_str_radix(rev_hex, 16).ok()?;
    (surface_generation != 0 && navigation_revision != 0).then_some((
        token.to_string(),
        surface_generation,
        navigation_revision,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(surface_generation: u64, navigation_revision: u64) -> String {
        format!("{surface_generation:016x}{navigation_revision:016x}")
    }

    fn bind_doc(ctx: &BinIpcContext, tok: String, sg: u64, rev: u64, url: &str) -> bool {
        bind_document_state(&mut ctx.state.borrow_mut(), tok, sg, rev, url)
    }

    fn matches_tok(ctx: &BinIpcContext, tok: &str) -> bool {
        matches_token_state(&ctx.state.borrow(), tok)
    }

    fn min_rev(ctx: &BinIpcContext) -> u64 {
        ctx.state.borrow().minimum_navigation_revision
    }

    fn encode_test_envelope(id: &str, payload: &[u8]) -> Vec<u8> {
        let mut encoded = Vec::new();
        encoded.extend_from_slice(BIN_IPC_ENVELOPE_MAGIC);
        encoded.extend_from_slice(&(id.len() as u32).to_le_bytes());
        encoded.extend_from_slice(id.as_bytes());
        encoded.extend_from_slice(payload);
        encoded
    }

    #[test]
    fn decode_bin_ipc_envelope_extracts_id_and_payload() {
        let encoded = encode_test_envelope("event-id", &[1, 2, 3]);
        let (id, payload) = decode_bin_ipc_envelope(&encoded).expect("envelope");
        assert_eq!(id, "event-id");
        assert_eq!(payload, vec![1, 2, 3]);
    }

    #[test]
    fn decode_bin_ipc_envelope_ignores_legacy_payload() {
        assert!(decode_bin_ipc_envelope(&[1, 2, 3]).is_none());
    }

    #[test]
    fn document_identity_token_rejects_non_ascii_32_byte_string_without_panicking() {
        let non_ascii = format!("a{}a", "é".repeat(15));
        assert_eq!(non_ascii.len(), 32);
        assert_eq!(document_identity_token(&non_ascii), None);
    }

    #[test]
    fn bin_ipc_event_raw_construction() {
        let webview = Entity::PLACEHOLDER;
        let payload = vec![1, 2, 3, 4];
        let raw = BinIpcEventRaw {
            webview,
            page_url: "vmux://history/".to_string(),
            surface_generation: None,
            navigation_revision: None,
            ipc_epoch: None,
            id: "test-id".to_string(),
            payload: payload.clone(),
        };
        assert_eq!(raw.webview, webview);
        assert_eq!(raw.page_url, "vmux://history/");
        assert_eq!(raw.id, "test-id");
        assert_eq!(raw.payload, payload);
    }

    fn nav_rev(ctx: &BinIpcContext) -> u64 {
        <(u64, u64, u64)>::from(ctx).1
    }

    fn accepts_url(ctx: &BinIpcContext, url: &str) -> bool {
        ctx.state.borrow().page_url == url
    }

    #[test]
    fn context_advances_navigation_without_changing_surface_generation() {
        let context = BinIpcContext::from((4, "vmux://projects/", false));
        assert_eq!(BinIpcLoadingIdentity::from(&context).0, 4);
        assert_eq!(BinIpcLoadingIdentity::from(&context).1, 1);
        assert_eq!(nav_rev(&context), 0);
        assert!(accepts_url(&context, "vmux://projects/"));
        assert!(bind_doc(&context, token(4, 7), 4, 7, "vmux://projects/"));
        assert_eq!(nav_rev(&context), 7);
        assert_eq!(
            BinIpcRevision::from((&context, BinIpcNav::Navigate, "vmux://sessions/")).0,
            0
        );
        assert_eq!(BinIpcLoadingIdentity::from(&context).1, 2);
        assert_eq!(nav_rev(&context), 0);
        assert!(!bind_doc(&context, token(4, 7), 4, 7, "vmux://projects/"));
        let sessions_revision = min_rev(&context);
        let sessions_token = token(4, sessions_revision);
        assert!(bind_doc(
            &context,
            sessions_token.clone(),
            4,
            sessions_revision,
            "vmux://sessions/"
        ));
        assert_eq!(BinIpcRevision::from((&context, BinIpcReset::Reload)).0, 0);
        assert!(!accepts_url(&context, "vmux://projects/"));
        assert!(accepts_url(&context, "vmux://sessions/"));
        assert_eq!(
            BinIpcRevision::from((&context, BinIpcNav::Commit, "vmux://sessions/")).0,
            0
        );
        assert_eq!(
            BinIpcRevision::from((&context, BinIpcNav::Commit, "vmux://tools/")).0,
            0
        );
        let tools_revision = min_rev(&context);
        assert!(!bind_doc(
            &context,
            token(3, tools_revision),
            3,
            tools_revision,
            "vmux://tools/"
        ));
        let tools_token = token(4, tools_revision);
        assert!(bind_doc(
            &context,
            tools_token.clone(),
            4,
            tools_revision,
            "vmux://tools/"
        ));
        assert!(matches_tok(&context, &tools_token));
        assert!(!matches_tok(&context, &sessions_token));
        assert!(!matches_tok(&context, &token(4, 0)));
    }

    #[test]
    fn superseded_document_cannot_bind_after_a_newer_navigation() {
        let context = BinIpcContext::from((4, "vmux://a/", false));
        assert!(bind_doc(&context, token(4, 7), 4, 7, "vmux://a/"));
        let _ = BinIpcRevision::from((&context, BinIpcNav::Navigate, "vmux://b/"));
        let _ = BinIpcRevision::from((&context, BinIpcNav::Navigate, "vmux://c/"));
        let revision = min_rev(&context);
        assert!(!bind_doc(
            &context,
            token(4, revision),
            4,
            revision,
            "vmux://b/"
        ));
        assert!(bind_doc(
            &context,
            token(4, revision),
            4,
            revision,
            "vmux://c/"
        ));
    }

    #[test]
    fn document_that_binds_before_self_navigation_commit_is_accepted_on_commit() {
        let context = BinIpcContext::from((4, "vmux://a/", false));
        assert!(bind_doc(&context, token(4, 7), 4, 7, "vmux://a/"));
        let next = 8;
        let next_token = token(4, next);
        assert!(!bind_doc(
            &context,
            next_token.clone(),
            4,
            next,
            "vmux://b/"
        ));
        assert_eq!(
            BinIpcRevision::from((&context, BinIpcNav::Commit, "vmux://b/")).0,
            next
        );
        assert!(matches_tok(&context, &next_token));
    }

    #[test]
    fn blocked_context_keeps_an_event_epoch_for_page_ready() {
        let context = BinIpcContext::from((4, "vmux://a/", false));
        let before = <(u64, u64, u64)>::from(&context).2;
        let _ = BinIpcBlockUpdate::from((&context, true));
        assert!(<(u64, u64, u64)>::from(&context).2 > before);
    }

    #[test]
    fn initially_blocked_context_does_not_invalidate_its_first_document() {
        let context = BinIpcContext::from((4, "vmux://a/", true));
        let initial = <(u64, u64, u64)>::from(&context).2;
        let _ = BinIpcBlockUpdate::from((&context, true));
        assert_eq!(<(u64, u64, u64)>::from(&context).2, initial);
        let _ = BinIpcBlockUpdate::from((&context, false));
        assert!(<(u64, u64, u64)>::from(&context).2 > initial);
    }

    #[test]
    fn an_event_keeps_the_epoch_from_when_the_renderer_created_it() {
        let context = BinIpcContext::from((4, "vmux://a/", false));
        let generated = <(u64, u64, u64)>::from(&context).2;
        let _ = BinIpcBlockUpdate::from((&context, true));
        let _ = BinIpcBlockUpdate::from((&context, false));
        let current = <(u64, u64, u64)>::from(&context).2;
        assert_ne!(current, generated);
        assert_eq!(current, <(u64, u64, u64)>::from(&context).2);
    }

    #[test]
    fn host_authority_is_bound_to_the_current_document_and_epoch() {
        let context = BinIpcContext::from((4, "vmux://a/", false));
        let document = token(4, 7);
        assert!(bind_doc(&context, document.clone(), 4, 7, "vmux://a/"));
        let epoch = <(u64, u64, u64)>::from(&context).2;
        assert_eq!(
            BinIpcAuthorityToken::from((&context, 4, 7, epoch)).0,
            Some(document)
        );
        assert!(
            BinIpcAuthorityToken::from((&context, 4, 6, epoch))
                .0
                .is_none()
        );
        let _ = BinIpcBlockUpdate::from((&context, true));
        assert!(
            BinIpcAuthorityToken::from((&context, 4, 7, epoch))
                .0
                .is_none()
        );
    }
}
