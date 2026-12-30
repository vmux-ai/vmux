use std::fmt::{self, Display, Formatter};

use dioxus_interpreter_js::NATIVE_JS;
use dioxus_interpreter_js::unified_bindings::SLEDGEHAMMER_JS;
#[cfg(native_webview)]
use wry::http::{
    Response,
    header::{CACHE_CONTROL, CONTENT_TYPE},
};

#[cfg(native_webview)]
use crate::platform::CROSS_HOST_CSP;

pub struct InterpreterShell {
    pub root_id: &'static str,
    pub base_uri: String,
    pub head: String,
    pub html_attributes: String,
    pub body_class: String,
    pub root_class: String,
    pub(crate) initial_frame: String,
    pub(crate) script_nonce: Option<String>,
}

impl From<(&'static str, String)> for InterpreterShell {
    fn from((root_id, base_uri): (&'static str, String)) -> Self {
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
}

impl From<(&'static str, &str)> for InterpreterShell {
    fn from((root_id, base_uri): (&'static str, &str)) -> Self {
        Self::from((root_id, base_uri.to_string()))
    }
}

impl Display for InterpreterShell {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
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

        write!(
            f,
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

#[cfg(native_webview)]
impl From<InterpreterShell> for Response<Vec<u8>> {
    fn from(mut shell: InterpreterShell) -> Self {
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let cross_host_csp = CROSS_HOST_CSP;
        let csp = format!(
            "default-src 'self' vmux: git:{cross_host_csp} data: blob:; script-src 'self' 'nonce-{nonce}'; style-src 'self' 'unsafe-inline'; img-src 'self' vmux: git: file:{cross_host_csp} data: blob:; media-src 'self' vmux: git: file: data: blob:; font-src 'self' vmux: data:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'"
        );
        shell.script_nonce = Some(nonce);
        Response::builder()
            .header(CONTENT_TYPE, "text/html")
            .header(CACHE_CONTROL, "no-store")
            .header("content-security-policy", csp)
            .header("x-content-type-options", "nosniff")
            .body(shell.to_string().into_bytes())
            .unwrap_or_else(|_| Self::new(Vec::new()))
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
            let shell = InterpreterShell::from(("main", document));
            assert_eq!(format!("{}/__events", shell.base_uri), endpoint);
        }
    }

    #[test]
    fn the_events_path_the_interpreter_builds_has_one_slash() {
        let shell = InterpreterShell::from(("main", "vmux://layout/")).to_string();

        assert!(
            shell.contains(r#"new NativeInterpreter("vmux://layout", false)"#),
            "native.js appends /__events to the base uri, so a trailing slash asks for //__events"
        );
    }

    #[test]
    fn the_shell_never_waits_on_an_edit_socket() {
        let shell = InterpreterShell::from(("main", "vmux://layout")).to_string();

        assert!(
            !shell.contains("interpreter.waitForRequest"),
            "the page fetches its own edits; calling it would retry against a port nothing binds"
        );
    }

    #[test]
    fn the_root_the_interpreter_is_given_is_the_one_the_document_holds() {
        let shell = InterpreterShell::from(("vmux-root", "vmux://layout")).to_string();

        assert!(shell.contains(r#"<div id="vmux-root""#));
        assert!(shell.contains(r#"getElementById("vmux-root")"#));
    }

    #[test]
    fn the_page_keeps_the_document_layout_it_was_written_against() {
        let mut shell = InterpreterShell::from(("main", "vmux://layout"));
        shell.head = r#"<base href="/"><link rel="stylesheet" href="./assets/index.css">"#.into();
        shell.html_attributes = r#"class="h-full""#.into();
        shell.body_class = "flex h-full".into();
        shell.root_class = "flex flex-1".into();
        let shell = shell.to_string();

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
        let mut shell = InterpreterShell::from(("main", "vmux://layout"));
        shell.script_nonce = Some("abc123nonce".to_string());
        let html = shell.to_string();

        assert!(html.contains(r#"<script type="module" nonce="abc123nonce">"#));
        assert!(html.contains(r#"window.vmuxWry.start("abc123nonce");"#));
    }

    #[cfg(native_webview)]
    #[test]
    fn into_response_emits_matching_nonce_in_csp_and_start_call_without_unsafe_eval() {
        let response: Response<Vec<u8>> = InterpreterShell::from(("main", "vmux://layout")).into();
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
