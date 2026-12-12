use dioxus_interpreter_js::NATIVE_JS;
use dioxus_interpreter_js::unified_bindings::SLEDGEHAMMER_JS;

pub struct InterpreterShell {
    root_id: &'static str,
    base_uri: String,
    head: String,
    html_attributes: String,
    body_class: String,
    root_class: String,
    initial_frame: String,
    script_nonce: Option<String>,
}

impl InterpreterShell {
    pub fn new(root_id: &'static str, base_uri: impl Into<String>) -> Self {
        let base_uri = base_uri.into();
        let base_uri = match base_uri.split_once("://") {
            Some((scheme, remainder)) => {
                let authority = remainder.split(['/', '?', '#']).next().unwrap_or_default();
                format!("{scheme}://{authority}")
            }
            None => base_uri.trim_end_matches('/').to_string(),
        };
        Self {
            root_id,
            base_uri,
            head: String::new(),
            html_attributes: String::new(),
            body_class: String::new(),
            root_class: String::new(),
            initial_frame: String::new(),
            script_nonce: None,
        }
    }

    pub fn with_head(mut self, head: impl Into<String>) -> Self {
        self.head = head.into();
        self
    }

    pub fn with_html_attributes(mut self, attributes: impl Into<String>) -> Self {
        self.html_attributes = attributes.into();
        self
    }

    pub fn with_body_class(mut self, class: impl Into<String>) -> Self {
        self.body_class = class.into();
        self
    }

    pub fn with_root_class(mut self, class: impl Into<String>) -> Self {
        self.root_class = class.into();
        self
    }

    #[cfg(native_webview)]
    pub(crate) fn with_initial_frame(mut self, frame: impl Into<String>) -> Self {
        self.initial_frame = frame.into();
        self
    }

    #[cfg(native_webview)]
    pub(crate) fn into_response(mut self) -> wry::http::Response<Vec<u8>> {
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        #[cfg(target_os = "windows")]
        let csp = format!(
            "default-src 'self' vmux: git: http://vmux.favicon http://vmux.map data: blob:; script-src 'self' 'nonce-{nonce}'; style-src 'self' 'unsafe-inline'; img-src 'self' vmux: git: file: http://vmux.favicon http://vmux.map data: blob:; media-src 'self' vmux: git: file: data: blob:; font-src 'self' vmux: data:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'"
        );
        #[cfg(not(target_os = "windows"))]
        let csp = format!(
            "default-src 'self' vmux: git: data: blob:; script-src 'self' 'nonce-{nonce}'; style-src 'self' 'unsafe-inline'; img-src 'self' vmux: git: file: data: blob:; media-src 'self' vmux: git: file: data: blob:; font-src 'self' vmux: data:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'"
        );
        self.script_nonce = Some(nonce);
        wry::http::Response::builder()
            .header(wry::http::header::CONTENT_TYPE, "text/html")
            .header(wry::http::header::CACHE_CONTROL, "no-store")
            .header("content-security-policy", csp)
            .header("x-content-type-options", "nosniff")
            .body(self.html().into_bytes())
            .unwrap_or_else(|_| wry::http::Response::new(Vec::new()))
    }

    pub fn html(&self) -> String {
        let Self {
            root_id,
            base_uri,
            head,
            html_attributes,
            body_class,
            root_class,
            initial_frame,
            script_nonce,
        } = self;
        let (nonce_attr, start_nonce_arg) = match script_nonce.as_deref().filter(|n| !n.is_empty())
        {
            Some(n) => (format!(" nonce=\"{n}\""), format!("\"{n}\"")),
            None => (String::new(), String::new()),
        };

        format!(
            r#"<!DOCTYPE html>
<html {html_attributes}>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<script{nonce_attr}>document.documentElement.dataset.theme||=matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light';document.documentElement.style.colorScheme=document.documentElement.dataset.theme;</script>
{head}
</head>
<body class="{body_class}">
<div id="{root_id}" class="{root_class}"></div>
<script type="module"{nonce_attr}>
{SLEDGEHAMMER_JS}
{NATIVE_JS}
{initial_frame}
window.vmuxCreateInterpreter = () => new NativeInterpreter("{base_uri}", false);
window.interpreter = window.vmuxCreateInterpreter();
const vmuxRoot = window.document.getElementById("{root_id}");
if (vmuxRoot != null) {{
  window.interpreter.initialize(vmuxRoot);
  window.vmuxWry.start({start_nonce_arg});
}}
</script>
</body>
</html>"#
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_documents_send_events_to_the_origin_endpoint() {
        for (document, endpoint) in [
            (
                "vmux://vm/docker/containers/groups/cloud/info",
                "vmux://vm/__events",
            ),
            ("vmux://docker/containers", "vmux://docker/__events"),
            (
                "vmux://docker/containers/?view=logs#top",
                "vmux://docker/__events",
            ),
            ("git://git/commit/abc", "git://git/__events"),
            (
                "http://localhost:8787/page",
                "http://localhost:8787/__events",
            ),
        ] {
            let shell = InterpreterShell::new("main", document);
            assert_eq!(format!("{}/__events", shell.base_uri), endpoint);
        }
    }

    #[test]
    fn the_events_path_the_interpreter_builds_has_one_slash() {
        let shell = InterpreterShell::new("main", "vmux://layout/").html();

        assert!(
            shell.contains(r#"new NativeInterpreter("vmux://layout", false)"#),
            "native.js appends /__events to the base uri, so a trailing slash asks for //__events"
        );
    }

    #[test]
    fn the_shell_never_waits_on_an_edit_socket() {
        let shell = InterpreterShell::new("main", "vmux://layout").html();

        assert!(
            !shell.contains("interpreter.waitForRequest"),
            "the page fetches its own edits; calling it would retry against a port nothing binds"
        );
    }

    #[test]
    fn the_root_the_interpreter_is_given_is_the_one_the_document_holds() {
        let shell = InterpreterShell::new("vmux-root", "vmux://layout").html();

        assert!(shell.contains(r#"<div id="vmux-root""#));
        assert!(shell.contains(r#"getElementById("vmux-root")"#));
    }

    #[test]
    fn the_page_keeps_the_document_layout_it_was_written_against() {
        let shell = InterpreterShell::new("main", "vmux://layout")
            .with_head(r#"<base href="/"><link rel="stylesheet" href="./assets/index.css">"#)
            .with_html_attributes(r#"class="h-full""#)
            .with_body_class("flex h-full")
            .with_root_class("flex flex-1")
            .html();

        assert!(shell.contains(r#"<base href="/">"#));
        assert!(shell.contains("./assets/index.css"));
        assert!(shell.contains(r#"<html class="h-full">"#));
        assert!(shell.contains("document.documentElement.dataset.theme||=matchMedia"));
        assert!(shell.contains(r#"<body class="flex h-full">"#));
        assert!(
            shell.contains(r#"<div id="main" class="flex flex-1"></div>"#),
            "the root carries the page's own layout classes, or nothing it renders has a size"
        );
    }

    #[test]
    fn script_nonce_is_passed_to_wry_start_for_csp_safe_run_script() {
        let mut shell = InterpreterShell::new("main", "vmux://layout");
        shell.script_nonce = Some("abc123nonce".to_string());
        let html = shell.html();

        assert!(html.contains(r#"<script type="module" nonce="abc123nonce">"#));
        assert!(html.contains(r#"window.vmuxWry.start("abc123nonce");"#));
    }

    #[cfg(native_webview)]
    #[test]
    fn into_response_emits_matching_nonce_in_csp_and_start_call_without_unsafe_eval() {
        let response = InterpreterShell::new("main", "vmux://layout").into_response();
        let csp = response
            .headers()
            .get("content-security-policy")
            .expect("CSP header present")
            .to_str()
            .unwrap();
        assert!(!csp.contains("unsafe-eval"));
        let nonce = csp
            .split("'nonce-")
            .nth(1)
            .and_then(|rest| rest.split('\'').next())
            .expect("nonce in CSP");
        let html = String::from_utf8(response.body().clone()).unwrap();
        assert!(html.contains(&format!("window.vmuxWry.start(\"{nonce}\");")));
    }
}
