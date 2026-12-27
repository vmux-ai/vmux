use crate::render_process::render_process_handler::PROCESS_MESSAGE_SNAPSHOT_RESULT;
use crate::v8::cef_string_into_string;
use cef::rc::{Rc, RcImpl};
use cef::{
    Domdocument, Domnode, Domvisitor, Frame, ImplDomdocument, ImplDomnode, ImplDomvisitor,
    ImplFrame, ImplListValue, ImplProcessMessage, ImplV8Context, ImplV8Value, ProcessId, V8Value,
    WrapDomvisitor, process_message_create, sys,
};
use cef_dll_sys::cef_process_id_t;
use std::mem;
use std::ptr;

const SNAPSHOT_ATTRS: &[&str] = &[
    "role",
    "aria-label",
    "aria-expanded",
    "aria-selected",
    "alt",
    "title",
    "placeholder",
    "type",
    "name",
    "href",
    "id",
    "tabindex",
    "disabled",
    "required",
    "checked",
];

const NAME_CAP: usize = 200;
const RAW_NODE_CAP: usize = 6000;
const MAX_WALK_DEPTH: usize = 2048;
const EMPTY_SNAPSHOT: &str = "{\"url\":\"\",\"title\":\"\",\"nodes\":[]}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SnapshotViewport {
    scroll_x: i32,
    scroll_y: i32,
    width: i32,
    height: i32,
    page_width: i32,
    page_height: i32,
}

pub fn request_dom_snapshot(frame: &Frame, request_id: &str) {
    let mut visitor = SnapshotVisitor::build(frame.clone(), request_id.to_string());
    frame.visit_dom(Some(&mut visitor));
}

fn v8_i32(object: &V8Value, key: &str) -> Option<i32> {
    let value = object.value_bykey(Some(&key.into()))?;
    if value.is_int() != 0 {
        Some(value.int_value())
    } else if value.is_double() != 0 {
        let number = value.double_value();
        number.is_finite().then_some(number.round() as i32)
    } else {
        None
    }
}

fn read_viewport(frame: &Frame) -> Option<SnapshotViewport> {
    let context = frame.v8_context()?;
    if context.enter() == 0 {
        return None;
    }
    let viewport = context.global().and_then(|global| {
        let width = v8_i32(&global, "innerWidth")?;
        let height = v8_i32(&global, "innerHeight")?;
        let scroll_x = v8_i32(&global, "scrollX")
            .or_else(|| v8_i32(&global, "pageXOffset"))
            .unwrap_or(0);
        let scroll_y = v8_i32(&global, "scrollY")
            .or_else(|| v8_i32(&global, "pageYOffset"))
            .unwrap_or(0);
        let doc_el = global
            .value_bykey(Some(&"document".into()))
            .and_then(|doc| doc.value_bykey(Some(&"documentElement".into())));
        let page_width = doc_el
            .as_ref()
            .and_then(|el| v8_i32(el, "scrollWidth"))
            .unwrap_or(width);
        let page_height = doc_el
            .as_ref()
            .and_then(|el| v8_i32(el, "scrollHeight"))
            .unwrap_or(height);
        Some(SnapshotViewport {
            scroll_x,
            scroll_y,
            width,
            height,
            page_width,
            page_height,
        })
    });
    context.exit();
    viewport
}

fn format_snapshot_json(
    url: String,
    title: String,
    nodes: Vec<serde_json::Value>,
    viewport: Option<SnapshotViewport>,
) -> String {
    let mut map = serde_json::Map::new();
    map.insert("url".to_string(), serde_json::Value::String(url));
    map.insert("title".to_string(), serde_json::Value::String(title));
    map.insert("nodes".to_string(), serde_json::Value::Array(nodes));
    if let Some(viewport) = viewport {
        map.insert(
            "viewport".to_string(),
            serde_json::json!({
                "scrollX": viewport.scroll_x,
                "scrollY": viewport.scroll_y,
                "width": viewport.width,
                "height": viewport.height,
                "pageWidth": viewport.page_width,
                "pageHeight": viewport.page_height,
            }),
        );
    }
    serde_json::to_string(&serde_json::Value::Object(map))
        .unwrap_or_else(|_| EMPTY_SNAPSHOT.to_string())
}

fn build_json(document: Option<&mut Domdocument>, viewport: Option<SnapshotViewport>) -> String {
    let Some(document) = document else {
        return EMPTY_SNAPSHOT.to_string();
    };
    let url = cef_string_into_string(document.base_url());
    let title = cef_string_into_string(document.title());
    let mut nodes: Vec<serde_json::Value> = Vec::new();
    if let Some(body) = document.body() {
        walk(&body, &mut nodes, 0);
    }
    format_snapshot_json(url, title, nodes, viewport)
}

fn walk(node: &Domnode, out: &mut Vec<serde_json::Value>, depth: usize) {
    if out.len() >= RAW_NODE_CAP || depth >= MAX_WALK_DEPTH {
        return;
    }
    if node.is_element() != 0 {
        out.push(node_json(node));
    }
    let mut child = node.first_child();
    while let Some(current) = child {
        if out.len() >= RAW_NODE_CAP {
            break;
        }
        walk(&current, out, depth + 1);
        child = current.next_sibling();
    }
}

fn node_json(node: &Domnode) -> serde_json::Value {
    let tag = cef_string_into_string(node.element_tag_name()).to_lowercase();
    let mut text = cef_string_into_string(node.element_inner_text());
    if text.chars().count() > NAME_CAP {
        text = text.chars().take(NAME_CAP).collect();
    }
    let mut attrs: Vec<(String, String)> = Vec::new();
    for key in SNAPSHOT_ATTRS {
        let cef_key: cef::CefString = (*key).into();
        if node.has_element_attribute(Some(&cef_key)) != 0 {
            let v = cef_string_into_string(node.element_attribute(Some(&cef_key)));
            attrs.push(((*key).to_string(), v));
        }
    }
    let is_password = tag == "input"
        && attrs
            .iter()
            .any(|(k, v)| k == "type" && v.eq_ignore_ascii_case("password"));
    let value = if is_password {
        String::new()
    } else {
        cef_string_into_string(node.value())
    };
    let bounds = node.element_bounds();
    serde_json::json!({
        "tag": tag,
        "text": text,
        "value": value,
        "attrs": attrs,
        "bounds": [bounds.x, bounds.y, bounds.width, bounds.height],
    })
}

fn send_result(frame: &Frame, request_id: &str, json: &str) {
    if let Some(mut message) = process_message_create(Some(&PROCESS_MESSAGE_SNAPSHOT_RESULT.into()))
        && let Some(args) = message.argument_list()
    {
        args.set_string(0, Some(&request_id.into()));
        args.set_string(1, Some(&json.into()));
        frame.send_process_message(
            ProcessId::from(cef_process_id_t::PID_BROWSER),
            Some(&mut message),
        );
    }
}

struct SnapshotVisitor {
    object: *mut RcImpl<sys::_cef_domvisitor_t, Self>,
    frame: Frame,
    request_id: String,
}

impl SnapshotVisitor {
    fn build(frame: Frame, request_id: String) -> Domvisitor {
        Domvisitor::new(Self {
            object: ptr::null_mut(),
            frame,
            request_id,
        })
    }
}

impl Rc for SnapshotVisitor {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for SnapshotVisitor {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            frame: self.frame.clone(),
            request_id: self.request_id.clone(),
        }
    }
}

impl WrapDomvisitor for SnapshotVisitor {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_domvisitor_t, Self>) {
        self.object = object;
    }
}

impl ImplDomvisitor for SnapshotVisitor {
    fn visit(&self, document: Option<&mut Domdocument>) {
        let viewport = read_viewport(&self.frame);
        let json = build_json(document, viewport);
        send_result(&self.frame, &self.request_id, &json);
    }

    fn get_raw(&self) -> *mut sys::_cef_domvisitor_t {
        self.object.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_snapshot_json_includes_viewport_metrics_with_expected_keys() {
        let json = format_snapshot_json(
            "https://example.com".to_string(),
            "Example".to_string(),
            Vec::new(),
            Some(SnapshotViewport {
                scroll_x: 12,
                scroll_y: 340,
                width: 1280,
                height: 720,
                page_width: 1280,
                page_height: 4096,
            }),
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["viewport"]["scrollX"], 12);
        assert_eq!(parsed["viewport"]["scrollY"], 340);
        assert_eq!(parsed["viewport"]["width"], 1280);
        assert_eq!(parsed["viewport"]["height"], 720);
        assert_eq!(parsed["viewport"]["pageWidth"], 1280);
        assert_eq!(parsed["viewport"]["pageHeight"], 4096);
    }
}
