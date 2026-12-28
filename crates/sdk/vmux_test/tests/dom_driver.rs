use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::{Component, IntoScheduleConfigs, Query};
use vmux_test::{
    App as TestApp, DomAttr, DomAttrAssertion, DomClick, DomClickRequest, DomCount, DomError,
    DomExistsAssertion, DomInteractionLog, DomMissingAssertion, DomPressKey, DomPressKeyRequest,
    DomSelection, DomSnapshot, DomText, DomTextAssertion, DomTypeText, DomTypeTextRequest, DomWait,
    TestDomDriverPlugin,
};

#[derive(Component, Default)]
struct LoginFormState {
    email: String,
    submitted: bool,
    countdown: usize,
    ready_banner: bool,
    last_key: Option<String>,
}

struct LoginPagePlugin;

impl Plugin for LoginPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (update_login_form, render_login_dom).chain());
    }
}

fn update_login_form(
    mut clicks: MessageReader<DomClickRequest>,
    mut inputs: MessageReader<DomTypeTextRequest>,
    mut keys: MessageReader<DomPressKeyRequest>,
    mut forms: Query<&mut LoginFormState>,
) {
    for input in inputs.read() {
        if input.selector == "input[name=email]"
            && let Ok(mut form) = forms.get_mut(input.page)
        {
            form.email = input.text.clone();
        }
    }
    for click in clicks.read() {
        if click.selector == "#submit"
            && let Ok(mut form) = forms.get_mut(click.page)
        {
            form.submitted = true;
            form.countdown = 3;
        }
    }
    for key in keys.read() {
        if let Ok(mut form) = forms.get_mut(key.page) {
            form.last_key = Some(key.key.clone());
            if key.key == "Enter" && !form.email.is_empty() {
                form.submitted = true;
                form.countdown = 2;
            }
        }
    }
    for mut form in &mut forms {
        if form.submitted && form.countdown > 0 {
            form.countdown -= 1;
            if form.countdown == 0 {
                form.ready_banner = true;
            }
        }
    }
}

fn render_login_dom(mut pages: Query<(&LoginFormState, &mut DomSnapshot)>) {
    for (form, mut snapshot) in &mut pages {
        let state = if form.ready_banner {
            "ready"
        } else if form.submitted {
            "pending"
        } else {
            "idle"
        };
        let status_block = if form.ready_banner {
            format!(
                "<div class=\"toast success\" data-kind=\"ok\">Welcome, {}</div>",
                form.email
            )
        } else if form.submitted {
            "<span class=\"spinner\" data-loading>Loading</span>".to_string()
        } else {
            String::new()
        };
        let key_attr = form.last_key.as_deref().unwrap_or("none");
        let next_html = format!(
            "<main id=\"app\" data-last-key=\"{key_attr}\"><input name=\"email\" value=\"{}\" /><button id=\"submit\" class=\"btn primary\" data-state=\"{state}\">Sign in</button>{status_block}</main>",
            form.email
        );
        if snapshot.html != next_html {
            snapshot.html = next_html;
        }
    }
}

#[test]
fn html_parser_and_css_selectors_match_id_class_tag_attrs_and_combinators() {
    let html = r#"
        <!DOCTYPE html>
        <!-- header comment -->
        <div id="root" class="shell dark" data-theme="light">
            <ul class="items">
                <li class="row active" data-id="1">First &amp; <b>Bold</b></li>
                <li class="row" data-id="2" disabled>Second &lt;item&gt;</li>
            </ul>
            <form id="editor">
                <input type="text" name="title" value='Hello &quot;Vmux&quot;'>
                <button id="save" class="btn primary" data-role=submit>Save &apos;Now&apos;</button>
            </form>
        </div>
    "#;
    let snapshot = DomSnapshot::from(html);

    assert_eq!(DomCount::try_from((&snapshot, "li")).unwrap().0, 2);
    assert_eq!(
        DomCount::try_from((&snapshot, "ul.items > li.row"))
            .unwrap()
            .0,
        2
    );
    assert_eq!(
        DomCount::try_from((&snapshot, "div#root li.active"))
            .unwrap()
            .0,
        1
    );
    assert_eq!(DomCount::try_from((&snapshot, "#root > li")).unwrap().0, 0);
    assert_eq!(
        DomCount::try_from((&snapshot, "#save, [disabled]"))
            .unwrap()
            .0,
        2
    );
    assert_eq!(
        DomText::try_from((&snapshot, "li[data-id=\"1\"]"))
            .unwrap()
            .0,
        "First & Bold"
    );
    assert_eq!(
        DomText::try_from((&snapshot, "li[disabled]")).unwrap().0,
        "Second <item>"
    );
    assert_eq!(
        DomText::try_from((&snapshot, "button#save.btn.primary[data-role=submit]"))
            .unwrap()
            .0,
        "Save 'Now'"
    );
    assert_eq!(
        DomAttr::try_from((&snapshot, "input[name=title]", "value"))
            .unwrap()
            .0
            .as_deref(),
        Some("Hello \"Vmux\"")
    );
    assert_eq!(
        DomAttr::try_from((&snapshot, "[data-theme='light']", "data-theme"))
            .unwrap()
            .0
            .as_deref(),
        Some("light")
    );
    assert_eq!(
        DomSelection::try_from((&snapshot, "*"))
            .unwrap()
            .nodes
            .len(),
        8
    );

    for invalid in [
        "",
        "   ",
        "#",
        ".",
        "[unclosed",
        "> div",
        "div >",
        "div > > span",
    ] {
        let error = DomSelection::try_from((&snapshot, invalid)).unwrap_err();
        assert!(
            matches!(error, DomError::InvalidSelector { .. }),
            "expected InvalidSelector for `{invalid}`, got {error:?}"
        );
    }
}

#[test]
fn dom_driver_drives_type_click_key_assertions_and_wait_until_deterministically() {
    let mut harness = TestApp::new(1_000)
        .with_plugin(TestDomDriverPlugin)
        .with_plugin(TestDomDriverPlugin)
        .with_plugin(LoginPagePlugin);

    let page = harness
        .world_mut()
        .spawn((LoginFormState::default(), DomSnapshot::default()))
        .id();
    harness.update();

    DomExistsAssertion::try_from((&*harness, page, "#submit")).unwrap();
    DomMissingAssertion::try_from((&*harness, page, ".toast")).unwrap();
    DomAttrAssertion::try_from((&*harness, page, "#submit", "data-state", "idle")).unwrap();
    DomTextAssertion::try_from((&*harness, page, "#submit", "Sign in")).unwrap();

    DomTypeText::try_from((&mut *harness, page, "input[name=email]", "ada@vmux.ai")).unwrap();
    DomAttrAssertion::try_from((&*harness, page, "input[name=email]", "value", "ada@vmux.ai"))
        .unwrap();

    DomClick::try_from((&mut *harness, page, "#submit")).unwrap();
    DomExistsAssertion::try_from((&*harness, page, ".spinner[data-loading]")).unwrap();
    DomAttrAssertion::try_from((&*harness, page, "#submit", "data-state", "pending")).unwrap();

    let wait = DomWait::try_from((&mut *harness, page, 5usize, |snapshot: &DomSnapshot| {
        DomExistsAssertion::try_from((snapshot, ".toast[data-kind=ok]")).is_ok()
    }))
    .unwrap();
    assert_eq!(wait.ticks, 2);

    DomMissingAssertion::try_from((&*harness, page, ".spinner")).unwrap();
    DomTextAssertion::try_from((&*harness, page, ".toast.success", "Welcome, ada@vmux.ai"))
        .unwrap();
    DomAttrAssertion::try_from((&*harness, page, "#submit", "data-state", "ready")).unwrap();

    let immediate = DomWait::try_from((&mut *harness, page, 5usize, |snapshot: &DomSnapshot| {
        DomExistsAssertion::try_from((snapshot, ".toast.success")).is_ok()
    }))
    .unwrap();
    assert_eq!(immediate.ticks, 0);

    DomPressKey::try_from((&mut *harness, page, "Escape")).unwrap();
    DomAttrAssertion::try_from((&*harness, page, "#app", "data-last-key", "Escape")).unwrap();

    let log = harness
        .world()
        .get::<DomInteractionLog>(page)
        .expect("DomInteractionLog required by DomSnapshot");
    assert_eq!(log.clicks, vec!["#submit".to_string()]);
    assert_eq!(
        log.typed,
        vec![("input[name=email]".to_string(), "ada@vmux.ai".to_string())]
    );
    assert_eq!(log.keys, vec!["Escape".to_string()]);
    assert_eq!(log.focused_selector.as_deref(), Some("#submit"));
}

#[test]
fn dom_driver_reports_clear_errors_for_missing_mismatch_and_timeout() {
    let mut harness = TestApp::new(2_000).with_plugin(TestDomDriverPlugin);
    let bare = harness.world_mut().spawn_empty().id();
    assert_eq!(
        DomClick::try_from((&mut *harness, bare, "#go")).unwrap_err(),
        DomError::MissingSnapshot { page: bare }
    );
    assert_eq!(
        DomWait::try_from((&mut *harness, bare, 2usize, |_: &DomSnapshot| true)).unwrap_err(),
        DomError::MissingSnapshot { page: bare }
    );

    let page = harness
        .world_mut()
        .spawn(DomSnapshot::from(
            "<button id=\"go\" data-mode=\"fast\">Launch</button>",
        ))
        .id();

    assert_eq!(
        DomClick::try_from((&mut *harness, page, "#missing")).unwrap_err(),
        DomError::ElementNotFound {
            selector: "#missing".to_string()
        }
    );
    assert_eq!(
        DomMissingAssertion::try_from((&*harness, page, "#go")).unwrap_err(),
        DomError::UnexpectedElementFound {
            selector: "#go".to_string(),
            count: 1
        }
    );
    assert_eq!(
        DomTextAssertion::try_from((&*harness, page, "#go", "Stop")).unwrap_err(),
        DomError::TextMismatch {
            selector: "#go".to_string(),
            expected: "Stop".to_string(),
            actual: "Launch".to_string()
        }
    );
    assert_eq!(
        DomAttrAssertion::try_from((&*harness, page, "#go", "data-missing", "1")).unwrap_err(),
        DomError::AttrMissing {
            selector: "#go".to_string(),
            attr: "data-missing".to_string()
        }
    );
    assert_eq!(
        DomAttrAssertion::try_from((&*harness, page, "#go", "data-mode", "slow")).unwrap_err(),
        DomError::AttrMismatch {
            selector: "#go".to_string(),
            attr: "data-mode".to_string(),
            expected: "slow".to_string(),
            actual: "fast".to_string()
        }
    );
    assert_eq!(
        DomWait::try_from((&mut *harness, page, 3usize, |_: &DomSnapshot| false)).unwrap_err(),
        DomError::WaitTimedOut { page, max_ticks: 3 }
    );
}
