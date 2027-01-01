use bevy_app::{App, Plugin};
use dioxus::prelude::Element;
use dioxus::prelude::*;
use vmux_account::feature_flags::state::*;
use vmux_api::address::{AddressOption, PageAddress};
#[cfg(not(target_os = "ios"))]
use vmux_ecs::page::{HostedPage, PageManifestPlugin};
use vmux_ecs::time::{CivilDateTime, EpochSecs, Utc, UtcDateTimeLabel};
use vmux_flag::flag::{Configuration, LegacyBoolean};
use vmux_ui::components::manager::{
    ManagerButton, ManagerButtonVariant, ManagerDetailField, ManagerDetails, ManagerEmpty,
    ManagerList, ManagerPage, ManagerRow, ManagerSearch, ManagerSearchRow, ManagerSelect,
    ManagerSelectItem, ManagerSidebarItem, ManagerSkeleton, WorkspaceLayout,
};
use vmux_ui::components::page_address::{PageBreadcrumbs, PageToolbar, ToolbarControl};
use vmux_ui::components::switch::{Switch, SwitchThumb};
use vmux_ui::components::textarea::Textarea;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "features",
    component = Page,
    states = [
        vmux_ui::theme::ThemeUiState,
        vmux_api::address::PageAddressUiState,
        vmux_account::feature_flags::state::FeaturesUiState
    ],
    subtree
)]
pub(crate) struct FeaturesPage;

pub(crate) struct FeaturesPagePlugin;

impl Plugin for FeaturesPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturesPage::plugin());
        #[cfg(not(target_os = "ios"))]
        app.add_plugins(PageManifestPlugin::new(FeaturesPage::manifest()).hosted(
            HostedPage::subtree(FeaturesPage::url(), FeaturesPage::page().title),
        ));
    }
}

#[component]
fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<FeaturesUiState>().state;
    let state = state();
    rsx! {
        document::Title { {translate("features-title")} }
        ManagerPage {
            PageBreadcrumbs { state:PageAddress {
                current:AddressOption { label_key:"features-title".into(),icon:Some(vmux_api::BuiltinIcon::Settings),..Default::default() },
                ..Default::default()
            } }
            WorkspaceLayout {
                search:rsx! { ManagerSearchRow {
                    ManagerSearch { value:state.query.clone(),placeholder:translate("features-search"),
                        onsearch:move |query| { let _=send(&FeaturesFilterRequest {query}); } }
                } },
                sidebar:rsx! { FeaturesSidebar { state:state.clone() } },
                toolbar:rsx! { FeaturesToolbar { state:state.clone() } },
                FeaturesBody { state }
            }
        }
    }
}

#[component]
fn FeaturesSidebar(state: FeaturesUiState) -> Element {
    let key = state.selected.clone();
    let changes = state.flags.iter().filter(|flag| flag.changed).count();
    rsx! {
        ManagerSidebarItem { label:translate("features-all"),count:state.flags.len(),selected:state.tab=="overview" && state.selected.is_empty(),
            onclick:move |_| { let _=send(&FeatureSelectRequest {key:String::new(),tab:"overview".into()}); } }
        ManagerSidebarItem { label:translate("features-changes"),count:changes,selected:state.tab=="changes",
            onclick:move |_| { let _=send(&FeatureSelectRequest {key:key.clone(),tab:"changes".into()}); } }
        ManagerSidebarItem { label:translate("features-history"),count:state.history.len(),selected:state.tab=="history",
            onclick:move |_| { let _=send(&FeatureSelectRequest {key:String::new(),tab:"history".into()}); } }
        ManagerSidebarItem { label:translate("features-assignments"),count:state.assignments.len(),selected:state.tab=="assignments",
            onclick:move |_| { let _=send(&FeatureSelectRequest {key:String::new(),tab:"assignments".into()}); } }
    }
}

#[component]
fn FeaturesToolbar(state: FeaturesUiState) -> Element {
    let items = state
        .environments
        .iter()
        .map(|environment| ManagerSelectItem {
            value: environment.clone(),
            label: environment.clone(),
        })
        .collect();
    let revision_text = state.revision.to_string();
    let revision = translate_with(
        "features-revision",
        &[("revision", TranslationValue::String(&revision_text))],
    );
    rsx! {
        div { class:"flex min-w-0 items-center gap-3",
            ManagerSelect { items,value:Some(state.environment.clone()),placeholder:translate("features-environment"),disabled:state.busy,
                onselect:move |environment| { let _=send(&FeaturesOpenRequest {environment}); } }
            span { class:"text-xs text-muted-foreground", "{revision}" }
            if state.loaded && !state.can_edit { span { class:"text-xs text-muted-foreground", {translate("features-read-only")} } }
            PageToolbar { controls:vec![ToolbarControl { disabled: state.busy, ..ToolbarControl::from((translate("common-refresh"),move |_| { let _=send(&FeaturesOpenRequest::default()); })) }] }
        }
    }
}

#[component]
fn FeaturesBody(state: FeaturesUiState) -> Element {
    let mut visible = Vec::new();
    let query = state.query.to_lowercase();
    for flag in &state.flags {
        if flag.key.to_lowercase().contains(&query) {
            visible.push(flag.clone());
        }
    }
    let selected = state
        .flags
        .iter()
        .find(|flag| flag.key == state.selected)
        .cloned();
    let inspection_only: Vec<_> = state
        .inspection
        .iter()
        .filter(|row| {
            row.key.to_lowercase().contains(&query)
                && !state.flags.iter().any(|flag| flag.key == row.key)
        })
        .cloned()
        .collect();
    let selected_inspection = state
        .inspection
        .iter()
        .find(|row| row.key == state.selected)
        .cloned();
    rsx! {
        div { class:"flex min-h-0 flex-1 flex-col",
            if !state.error.is_empty() {
                div { class:"px-5 py-3 text-xs text-destructive", role:"alert",
                    if state.error.starts_with("features-") { {translate(&state.error)} } else { "{state.error}" }
                }
            }
            if !state.override_error.is_empty() {
                div { class:"px-5 py-3 text-xs text-destructive", role:"alert", {translate(&state.override_error)} }
            }
            if !state.loaded {
                ManagerList { ManagerSkeleton {} }
            } else if state.tab=="changes" {
                FeaturesReview { state:state.clone() }
            } else if state.tab=="history" {
                FeaturesHistory { state:state.clone() }
            } else if state.tab=="assignments" {
                FeaturesAssignments { state:state.clone() }
            } else if visible.is_empty() && inspection_only.is_empty() {
                ManagerEmpty { title:translate("common-no-results"),detail:translate("features-empty") }
            } else {
                div { class:"flex min-h-0 flex-1",
                    div { class:"min-w-0 flex-1 overflow-y-auto",
                        ManagerList {
                            for flag in visible {
                                FeatureRow { key:"{flag.key}",selected:flag.key==state.selected,flag }
                            }
                            for row in inspection_only {
                                InspectionListRow { key:"{row.key}:{row.scope}", selected:row.key==state.selected, row }
                            }
                        }
                    }
                    if let Some(flag)=selected { FeatureDetails { key:"{flag.key}", flag, state:state.clone() } }
                    else if let Some(row)=selected_inspection {
                        ManagerDetails { title:row.key.clone(),subtitle:translate("features-overview"),show_icon:false,icon:rsx! {},actions:rsx! {},
                            onclose:move |_| { let _=send(&FeatureSelectRequest {key:String::new(),tab:"overview".into()}); },
                            div { class:"flex flex-col gap-5 px-4 pb-5 text-xs", InspectionFields { key:"{row.key}:{row.scope}:{row.local_override}:{row.default}", row, environment:state.environment.clone(), can_override:state.can_override } }
                        }
                    }
                }
                if !state.draft_id.is_empty() { FeaturesActions { state:state.clone() } }
            }
        }
    }
}

#[component]
fn FeatureRow(flag: FlagRow, selected: bool) -> Element {
    let key = flag.key.clone();
    rsx! {
        ManagerRow { title:flag.key.clone(),subtitle:flag.value_type.clone(),show_icon:false,icon:rsx! {},selected,
            meta:rsx! { div { class:"flex items-center gap-2 text-xs text-muted-foreground",
                ConfigurationValue { value:flag.published_configuration.clone() }
                if flag.changed { span { {translate("features-draft")} } }
            } },
            actions:rsx! {},
            onselect:move |_| { let _=send(&FeatureSelectRequest {key:key.clone(),tab:"overview".into()}); }
        }
    }
}

#[component]
fn FeatureDetails(flag: FlagRow, state: FeaturesUiState) -> Element {
    let key = flag.key.clone();
    let inspections: Vec<_> = state
        .inspection
        .iter()
        .filter(|row| row.key == flag.key)
        .cloned()
        .collect();
    rsx! {
        ManagerDetails { title:flag.key.clone(),subtitle:translate("features-overview"),show_icon:false,icon:rsx! {},actions:rsx! {},
            onclose:move |_| { let _=send(&FeatureSelectRequest {key:String::new(),tab:"overview".into()}); },
            div { class:"flex flex-col gap-5 px-4 pb-5 text-xs",
                FeatureField { label:translate("features-published"), ConfigurationValue {value:flag.published_configuration.clone()} }
                FeatureField { label:translate("features-default"),
                    if !flag.default_value.is_empty() { code { "{flag.default_value}" } } else {{translate("features-not-declared")}}
                }
                FeatureField { label:translate("features-source"), {translate(if flag.source=="default" {"features-default"} else {"features-published"})} }
                FeatureField { label:translate("features-draft"),
                    div { class:"flex items-center gap-3",
                        if flag.value_type=="Boolean" { Switch { checked:flag.proposed,disabled:state.busy || !state.can_edit,
                            on_checked_change:move |enabled| { let _=send(&DraftEditRequest {key:key.clone(),enabled}); }, SwitchThumb {  } }
                        FeatureValue {value:Some(flag.proposed)} }
                    }
                }
                ConfigurationEditor { key:"{flag.key}:{flag.configuration}", flag:flag.clone(), allowed:state.can_edit && !state.busy }
                p { class:"text-muted-foreground", {translate("features-draft-help")} }
                for row in inspections {
                    InspectionFields { key:"{row.key}:{row.scope}:{row.local_override}:{row.default}", row, environment:state.environment.clone(), can_override:state.can_override }
                }
            }
        }
    }
}

#[component]
fn InspectionListRow(row: InspectionRow, selected: bool) -> Element {
    let key = row.key.clone();
    rsx! {
        ManagerRow { title:row.key.clone(),subtitle:row.value_type.clone(),show_icon:false,icon:rsx! {},selected,
            meta:rsx! { code { class:"max-w-48 truncate text-xs text-muted-foreground", "{row.effective}" } },
            actions:rsx! {}, onselect:move |_| { let _=send(&FeatureSelectRequest {key:key.clone(),tab:"overview".into()}); }
        }
    }
}

#[component]
fn FeaturesAssignments(state: FeaturesUiState) -> Element {
    rsx! {
        ManagerList {
            for row in state.assignments {
                AssignmentListRow { key:"{row.key}:{row.generation}",row,environment:state.environment.clone(),allowed:state.can_override && !state.busy }
            }
        }
    }
}

#[component]
fn AssignmentListRow(row: AssignmentRow, environment: String, allowed: bool) -> Element {
    rsx! {
        ManagerRow {
            title:row.key.clone(),subtitle:row.generation.clone(),show_icon:false,icon:rsx! {},
            reveal_actions_on_hover:true,
            meta:rsx! { span { "{row.subjects}" } if row.active { span { {translate("features-assignment-active")} } } },
            actions:rsx! { ManagerButton { disabled:row.active || !allowed,
                onclick:move |_| { let _=send(&FeatureAssignmentRetireRequest {key:row.key.clone(),environment:environment.clone(),generation:row.generation.clone()}); },
                {translate("features-assignment-retire")}
            } }
        }
    }
}

#[component]
fn InspectionFields(row: InspectionRow, environment: String, can_override: bool) -> Element {
    let value = row.override_input.unwrap_or_else(|| {
        if row.local_override.is_empty() {
            row.default.clone()
        } else {
            row.local_override.clone()
        }
    });
    let input_key = row.key.clone();
    let input_scope = row.scope.clone();
    let apply_key = row.key.clone();
    let apply_environment = environment.clone();
    let apply_scope = row.scope.clone();
    let apply_value = value.clone();
    let clear_key = row.key.clone();
    let clear_scope = row.scope.clone();
    let generation = row.context_generation;
    rsx! {
        FeatureField { label:translate("features-effective"), code { "{row.effective}" } }
        FeatureField { label:translate("features-default"), code { "{row.default}" } }
        FeatureField { label:translate("features-type"), "{row.value_type}" }
        FeatureField { label:translate("features-class"), "{row.class}" }
        FeatureField { label:translate("features-source"), "{row.source}" }
        FeatureField { label:translate("features-reason"), "{row.reason}" }
        FeatureField { label:translate("features-variant"), "{row.variant}" }
        FeatureField { label:translate("features-owner"), "{row.owner}" }
        FeatureField { label:translate("features-expiry"), "{row.expiry}" }
        FeatureField { label:translate("features-lifecycle"), "{row.lifecycle}" }
        FeatureField { label:translate("features-context"),
            code { "{row.scope_kind}: {row.scope}" }
            for attribute in row.context {
                div { "{attribute.attribute}: ", code { "{attribute.value}" } }
            }
        }
        FeatureField { label:translate("features-snapshot"),
            code { "{row.snapshot_revision} / {row.valid_until}" }
        }
        FeatureField { label:translate("features-age"), "{row.snapshot_age}" }
        FeatureField { label:translate("features-retained"), code { "{row.retained_revision}" } }
        if can_override && !row.scope.is_empty() {
            FeatureField { label:translate("features-override"),
                Textarea { class:"font-mono text-xs", aria_label:translate("features-override"), value:"{value}",
                    oninput:move |event: FormEvent| {
                        let _=send(&FeatureOverrideInputRequest {key:input_key.clone(),scope:input_scope.clone(),value:event.value()});
                    } }
                div { class:"flex gap-2",
                    ManagerButton { onclick:move |_| {
                        let _=send(&FeatureOverrideRequest {key:apply_key.clone(),environment:apply_environment.clone(),scope:apply_scope.clone(),context_generation:generation,value:apply_value.clone()});
                    }, {translate("features-override-apply")} }
                    ManagerButton { onclick:move |_| {
                        let _=send(&FeatureOverrideClearRequest {key:clear_key.clone(),environment:environment.clone(),scope:clear_scope.clone(),context_generation:generation});
                    }, {translate("features-override-clear")} }
                }
            }
        }
    }
}

#[component]
fn FeatureField(label: String, children: Element) -> Element {
    rsx! { ManagerDetailField { label, {children} } }
}

#[component]
fn FeatureValue(value: Option<bool>) -> Element {
    rsx! { span { {translate(match value {Some(true)=>"features-on",Some(false)=>"features-off",None=>"features-not-published"})} } }
}

#[component]
fn ConfigurationValue(value: Option<String>) -> Element {
    let boolean = value
        .as_ref()
        .and_then(|value| serde_json::from_str::<Configuration>(value).ok())
        .and_then(|configuration| LegacyBoolean::try_from(&configuration).ok())
        .map(|boolean| boolean.0);
    rsx! {
        if let Some(boolean)=boolean { FeatureValue { value:Some(boolean) } }
        else if let Some(value)=value { code { class:"whitespace-pre-wrap break-words", "{value}" } }
        else { span { {translate("features-not-published")} } }
    }
}

#[component]
fn ConfigurationEditor(flag: FlagRow, allowed: bool) -> Element {
    let configuration = flag.configuration_input.unwrap_or(flag.configuration);
    let stage_configuration = configuration.clone();
    let input_key = flag.key.clone();
    let stage_key = flag.key;
    rsx! {
        FeatureField { label:translate("features-configuration"),
            Textarea { class:"min-h-40 font-mono text-xs", aria_label:translate("features-configuration"), value:"{configuration}", disabled:!allowed,
                oninput:move |event: FormEvent| {
                    let _=send(&DraftConfigurationInputRequest {key:input_key.clone(),configuration:event.value()});
                } }
            p { class:"text-muted-foreground", {translate("features-configuration-help")} }
            ManagerButton { disabled:!allowed,onclick:move |_| { let _=send(&DraftConfigurationEditRequest {key:stage_key.clone(),configuration:stage_configuration.clone()}); },
                {translate("features-configuration-stage")}
            }
        }
    }
}

#[component]
fn FeaturesReview(state: FeaturesUiState) -> Element {
    let changes: Vec<_> = state
        .flags
        .iter()
        .filter(|flag| flag.changed)
        .cloned()
        .collect();
    let revision_text = state.base_revision.to_string();
    let summary = translate_with(
        "features-review-summary",
        &[
            ("environment", TranslationValue::String(&state.environment)),
            ("revision", TranslationValue::String(&revision_text)),
        ],
    );
    rsx! {
        div { class:"flex min-h-0 flex-1 flex-col",
            div { class:"px-5 py-4",
                h2 {class:"text-sm font-semibold",{translate("features-review")}}
                p {class:"mt-2 text-xs text-muted-foreground","{summary}"}
                if state.reviewed { p {class:"mt-2 text-xs text-success",{translate("features-reviewed")}} }
                if state.unsaved {p {class:"mt-2 text-xs text-muted-foreground",{translate("features-unsaved")}}}
            }
            if changes.is_empty() {
                ManagerEmpty {title:translate("features-no-changes"),detail:translate("features-draft-help")}
            } else {
                div {class:"min-h-0 flex-1 overflow-y-auto",
                    ManagerList {
                        for flag in changes {
                            ManagerRow {key:"{flag.key}",title:flag.key,subtitle:String::new(),show_icon:false,icon:rsx! {},actions:rsx! {},
                                meta:rsx! {div {class:"flex items-center gap-3 text-xs",ConfigurationValue {value:flag.published_configuration} span {"→"} ConfigurationValue {value:Some(flag.configuration)}}} }
                        }
                    }
                }
            }
            if !state.draft_id.is_empty() { FeaturesActions {state} }
        }
    }
}

#[component]
fn FeaturesActions(state: FeaturesUiState) -> Element {
    let draft = state.draft_id.clone();
    let review_draft = draft.clone();
    let publish_draft = draft.clone();
    let expected = state.draft_revision;
    let base = state.base_revision;
    let in_review = state.tab == "changes";
    let review_key = state.selected.clone();
    rsx! {
        div {class:"flex items-center justify-end gap-2 px-5 py-4",
            ManagerButton {variant:ManagerButtonVariant::Ghost,disabled:state.busy || !state.can_edit,
                onclick:move |_| {let _=send(&DraftDiscardRequest {draft_id:draft.clone(),expected_revision:expected});}, {translate("features-discard")} }
            ManagerButton {variant:ManagerButtonVariant::Secondary,disabled:state.busy || !state.can_edit || !state.unsaved,
                onclick:move |_| {let _=send(&DraftSaveRequest {expected_revision:expected});}, {translate("common-save")} }
            ManagerButton {variant:ManagerButtonVariant::Secondary,disabled:state.busy || (in_review && (!state.can_review || state.unsaved || expected==0 || state.reviewed)),
                onclick:move |_| {
                    if in_review {let _=send(&DraftReviewRequest {draft_id:review_draft.clone(),expected_revision:expected,base_revision:base});}
                    else {let _=send(&FeatureSelectRequest {key:review_key.clone(),tab:"changes".into()});}
                }, {translate(if in_review {"features-mark-reviewed"} else {"features-review"})} }
            ManagerButton {disabled:state.busy || !state.can_publish || state.unsaved || !state.reviewed || !in_review || state.base_revision!=state.revision || expected==0,
                onclick:move |_| {let _=send(&DraftPublishRequest {draft_id:publish_draft.clone(),expected_revision:expected,base_revision:base});}, {translate("features-publish")} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{NoOpMutations, ScopeId};
    use vmux_api::BinEvent;
    use vmux_api::page::{UiPermissionCheck, UiPermissionQuery};
    use vmux_ui::i18n::{CurrentLocale, Locale};

    struct Fixture {
        previous: Locale,
    }

    impl Fixture {
        fn new() -> Self {
            let previous = Locale::from(CurrentLocale);
            let _ = CurrentLocale::from(&Locale::from("en-US"));
            Self { previous }
        }

        fn actions(&self, state: FeaturesUiState) -> String {
            let mut dom =
                VirtualDom::new_with_props(FeaturesActions, FeaturesActionsProps { state });
            dom.rebuild_in_place();
            dioxus_ssr::render(&dom)
        }

        fn publish_disabled(&self, html: &str) -> bool {
            for part in html.split("</button>") {
                let Some(start) = part.rfind("<button") else {
                    continue;
                };
                let Some(button) = part.get(start..) else {
                    continue;
                };
                if !button.contains(&translate("features-publish")) {
                    continue;
                }
                let (open, _) = button.split_once('>').expect("button opening tag");
                return open.split_whitespace().any(|attribute| {
                    attribute == "disabled" || attribute.starts_with("disabled=")
                });
            }
            panic!("Publish action was not rendered");
        }

        fn review(&self, state: FeaturesUiState) -> String {
            let mut dom = VirtualDom::new_with_props(FeaturesReview, FeaturesReviewProps { state });
            dom.rebuild_in_place();
            dioxus_ssr::render(&dom)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = CurrentLocale::from(&self.previous);
        }
    }

    #[test]
    fn publish_is_disabled_until_the_current_reviewed_change_set_is_ready() {
        let fixture = Fixture::new();
        for (reviewed, unsaved, busy, allowed, base, current, tab, disabled) in [
            (false, false, false, true, 10, 10, "changes", true),
            (true, true, false, true, 10, 10, "changes", true),
            (true, false, true, true, 10, 10, "changes", true),
            (true, false, false, false, 10, 10, "changes", true),
            (true, false, false, true, 10, 11, "changes", true),
            (true, false, false, true, 10, 10, "overview", true),
            (true, false, false, true, 10, 10, "changes", false),
        ] {
            let state = FeaturesUiState {
                reviewed,
                unsaved,
                busy,
                can_publish: allowed,
                base_revision: base,
                revision: current,
                draft_id: "draft".into(),
                draft_revision: 1,
                tab: tab.into(),
                ..Default::default()
            };
            assert_eq!(fixture.publish_disabled(&fixture.actions(state)), disabled);
        }
    }

    #[test]
    fn review_shows_the_entire_change_set_even_when_search_filters_the_list() {
        let fixture = Fixture::new();
        let state = FeaturesUiState {
            query: "visible".into(),
            flags: vec![
                FlagRow {
                    key: "visible.flag".into(),
                    published_configuration: Some(Configuration::from(false).to_string()),
                    configuration: Configuration::from(true).to_string(),
                    published: Some(false),
                    proposed: true,
                    changed: true,
                    ..Default::default()
                },
                FlagRow {
                    key: "other.flag".into(),
                    published_configuration: Some(Configuration::from(true).to_string()),
                    configuration: Configuration::from(false).to_string(),
                    published: Some(true),
                    proposed: false,
                    changed: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let html = fixture.review(state);
        assert!(html.contains("visible.flag"));
        assert!(html.contains("other.flag"));
        assert!(html.contains(&translate("features-on")));
        assert!(html.contains(&translate("features-off")));
    }

    #[component]
    fn SwitchHarness(initial: FeaturesUiState) -> Element {
        let state = use_context::<Signal<FeaturesUiState>>();
        let _ = initial;
        rsx! { FeaturesBody { state: state() } }
    }

    #[test]
    fn switching_selected_flag_replaces_configuration_and_override_signals() {
        let _fixture = Fixture::new();
        let make_flag = |key: &str, config: &str| FlagRow {
            key: key.into(),
            value_type: "Json".into(),
            configuration: config.into(),
            ..Default::default()
        };
        let make_inspection = |key: &str, override_val: &str| InspectionRow {
            key: key.into(),
            scope: "installation".into(),
            default: "false".into(),
            local_override: override_val.into(),
            ..Default::default()
        };
        let state_a = FeaturesUiState {
            loaded: true,
            tab: "overview".into(),
            selected: "flag.a".into(),
            can_edit: true,
            can_override: true,
            flags: vec![
                make_flag("flag.a", "config-alpha"),
                make_flag("flag.b", "config-beta"),
            ],
            inspection: vec![
                make_inspection("flag.a", "override-alpha"),
                make_inspection("flag.b", "override-beta"),
            ],
            ..Default::default()
        };
        let mut state_b = state_a.clone();
        state_b.selected = "flag.b".into();

        let mut dom = VirtualDom::new_with_props(
            SwitchHarness,
            SwitchHarnessProps {
                initial: state_a.clone(),
            },
        );
        let mut shared = dom.in_scope(ScopeId::ROOT, || {
            let signal = Signal::new(state_a);
            provide_context(signal)
        });
        dom.rebuild_in_place();
        let html_a = dioxus_ssr::render(&dom);
        assert!(html_a.contains("config-alpha"), "{html_a}");
        assert!(html_a.contains("override-alpha"), "{html_a}");
        assert!(!html_a.contains("config-beta"), "{html_a}");

        dom.in_scope(ScopeId::ROOT, || shared.set(state_b));
        dom.render_immediate(&mut NoOpMutations);
        let html_b = dioxus_ssr::render(&dom);
        assert!(html_b.contains("config-beta"), "{html_b}");
        assert!(html_b.contains("override-beta"), "{html_b}");
        assert!(!html_b.contains("config-alpha"), "{html_b}");
        assert!(!html_b.contains("override-alpha"), "{html_b}");
    }

    #[test]
    fn the_registered_features_page_permits_its_typed_intents_only_for_its_route() {
        let mut app = App::new();
        app.add_plugins(FeaturesPage::plugin());
        app.update();
        let mut query = app.world_mut().query::<&vmux_api::UiEventPermissions>();
        let permissions = query.iter(app.world()).copied().collect::<Vec<_>>();
        assert!(
            !permissions.is_empty(),
            "the production page plugin must register IPC permissions"
        );
        for event in [
            FeaturesOpenRequest::PERMISSION,
            FeaturesFilterRequest::PERMISSION,
            FeatureSelectRequest::PERMISSION,
            DraftEditRequest::PERMISSION,
            DraftSaveRequest::PERMISSION,
            DraftReviewRequest::PERMISSION,
            DraftPublishRequest::PERMISSION,
            DraftDiscardRequest::PERMISSION,
            DraftConfigurationEditRequest::PERMISSION,
            DraftConfigurationInputRequest::PERMISSION,
            FlagRollbackRequest::PERMISSION,
            FlagAuditRequest::PERMISSION,
            FeatureOverrideRequest::PERMISSION,
            FeatureOverrideInputRequest::PERMISSION,
            FeatureOverrideClearRequest::PERMISSION,
            FeatureAssignmentRetireRequest::PERMISSION,
        ] {
            assert!(
                bool::from(UiPermissionCheck(
                    UiPermissionQuery {
                        page_url: "vmux://features/",
                        permission: event,
                    },
                    permissions.iter(),
                )),
                "{event}"
            );
            assert!(
                !bool::from(UiPermissionCheck(
                    UiPermissionQuery {
                        page_url: "vmux://settings/",
                        permission: event,
                    },
                    permissions.iter(),
                )),
                "{event}"
            );
        }
    }
}

#[component]
fn FeaturesHistory(state: FeaturesUiState) -> Element {
    rsx! {
        div {class:"min-h-0 flex-1 overflow-y-auto",
            if state.history.is_empty() {ManagerEmpty {title:translate("features-no-history"),detail:String::new()}}
            else {
                ManagerList {
                    for entry in state.history.iter().rev() {
                        {
                            let revision=entry.revision;
                            let revision_text=revision.to_string();
                            let title=translate_with("features-revision",&[("revision",TranslationValue::String(&revision_text))]);
                            let count=translate_with("features-history-changes",&[("count",TranslationValue::Number(entry.changes.len() as i64))]);
                            let timestamp = if entry.created_at == 0 {
                                None
                            } else {
                                i64::try_from(entry.created_at)
                                    .ok()
                                    .and_then(|secs| CivilDateTime::try_from(Utc(EpochSecs(secs))).ok())
                            };
                            let timestamp = timestamp
                                .map(|date| UtcDateTimeLabel(date).to_string())
                                .unwrap_or_else(|| "—".into());
                            let subtitle=format!("{} · {}",entry.actor,timestamp);
                            rsx! {ManagerRow {key:"{revision}",title,subtitle,show_icon:false,icon:rsx! {},
                                meta:rsx! {span {class:"text-xs text-muted-foreground","{count}"}},
                                actions:rsx! {ManagerButton {variant:ManagerButtonVariant::Secondary,disabled:state.busy || !state.can_rollback || !state.draft_id.is_empty() || revision==state.revision,
                                    onclick:move |_| {let _=send(&FlagRollbackRequest {revision});}, {translate("features-rollback")} }} }
                            }
                        }
                    }
                }
            }
            if let Some(before) = state.audit_before {
                div { class:"p-4",
                    ManagerButton { disabled:state.busy || !state.can_audit,
                        onclick:move |_| { let _=send(&FlagAuditRequest {before}); },
                        {translate("features-history-older")}
                    }
                }
            }
        }
    }
}
