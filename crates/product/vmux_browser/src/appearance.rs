use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_cef::core::prelude::WebviewCommittedNavigationEvent;
use vmux_cef::prelude::AcceptLanguageList as CefAcceptLanguageList;
use vmux_cef::prelude::ColorScheme as CefColorScheme;
use vmux_cef::prelude::*;
use vmux_contract::layout::LayoutSettings;
use vmux_contract::layout::surface::LayoutCef;
use vmux_contract::overlay::WindowOverlay;
use vmux_contract::{AppearanceState, ColorScheme, ResolvedColorScheme, ResolvedScheme};
use vmux_ecs::page::PageReady;
use vmux_ecs::{UiPageReady, UiStatePlugin, UiStateWrite};
use vmux_path::{BoundedFile, EntryMetadata};
use vmux_profile::Paths;
use vmux_ui::i18n::Locale;
use vmux_ui::theme::{ThemePreset, ThemeScheme, ThemeUiState};

const MAX_CATALOG_BYTES: u64 = 1024 * 1024;

pub(crate) struct AcceptLanguageList(pub(crate) String);

impl From<&Locale> for AcceptLanguageList {
    fn from(locale: &Locale) -> Self {
        let locale = locale.as_str().trim();
        let language = locale.split('-').next().unwrap_or(locale);
        let value = if language.eq_ignore_ascii_case("en") {
            if locale.eq_ignore_ascii_case(language) {
                "en,en-US;q=0.9".to_string()
            } else {
                format!("{locale},en;q=0.9")
            }
        } else if locale.eq_ignore_ascii_case(language) {
            format!("{locale},en-US;q=0.9,en;q=0.8")
        } else {
            format!("{locale},{language};q=0.9,en-US;q=0.8,en;q=0.7")
        };
        Self(value)
    }
}

struct CefColorModeValue(ColorMode);

impl From<ColorScheme> for CefColorModeValue {
    fn from(mode: ColorScheme) -> Self {
        Self(match mode {
            ColorScheme::Light => ColorMode::Light,
            ColorScheme::Dark => ColorMode::Dark,
            ColorScheme::Device => ColorMode::System,
        })
    }
}

struct ThemeUiStateValue(ThemeUiState);

impl
    From<(
        &AppearanceState,
        f32,
        Option<ResolvedScheme>,
        Option<String>,
    )> for ThemeUiStateValue
{
    fn from(
        (appearance, radius, resolved, catalog): (
            &AppearanceState,
            f32,
            Option<ResolvedScheme>,
            Option<String>,
        ),
    ) -> Self {
        let locale = Locale::requested(Some(&appearance.locale));
        let resolved = resolved.unwrap_or_else(|| ResolvedScheme::resolve(appearance.mode, None));
        Self(ThemeUiState {
            radius,
            catalog,
            locale: String::from(locale),
            scheme: match resolved {
                ResolvedScheme::Light => ThemeScheme::Light,
                ResolvedScheme::Dark => ThemeScheme::Dark,
            },
            preset: ThemePreset::from_id(&appearance.preset).unwrap_or_default(),
            project_icon: appearance.project_icon,
        })
    }
}

pub(crate) struct AppearancePlugin;

impl Plugin for AppearancePlugin {
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if world
            .query::<&AppearanceState>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Appearance state"), AppearanceState::default()));
        }
        app.add_plugins(UiStatePlugin::<ThemeUiState>::default())
            .add_observer(webview_ready_send_theme)
            .add_systems(Update, sync_to_cef.before(WebviewSet::CreateAndResize))
            .add_systems(Update, reassert_color_scheme);
    }
}

fn reassert_color_scheme(
    mut committed: PopulatedMessageReader<WebviewCommittedNavigationEvent>,
    appearances: Query<&AppearanceState>,
    mut browsers: Option<NonSendMut<Browsers>>,
) {
    committed.clear();
    let Some(browsers) = browsers.as_deref_mut() else {
        return;
    };
    let mode = appearances
        .iter()
        .next()
        .map_or(ColorScheme::default(), |a| a.mode);
    set_color_scheme(browsers, CefColorModeValue::from(mode).0);
}

fn webview_ready_send_theme(
    trigger: On<UiPageReady>,
    browsers: NonSend<Browsers>,
    appearances: Query<&AppearanceState>,
    layout: Query<&LayoutSettings>,
    resolved: Query<&ResolvedColorScheme>,
    mut pages: Query<(Has<LayoutCef>, Has<WindowOverlay>, Option<&mut ZoomLevel>)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let default_appearance = AppearanceState::default();
    let appearance = appearances.iter().next().unwrap_or(&default_appearance);
    let locale = Locale::requested(Some(&appearance.locale));
    let tag = locale.as_str();
    let directory = Paths::current().config().join("locales");
    let mut catalog = None;
    for candidate in [tag, tag.split('-').next().unwrap_or(tag)] {
        let path = directory.join(format!("{candidate}.ftl"));
        if EntryMetadata::try_from(path.as_path()).is_ok_and(|meta| meta.0.is_file())
            && let Ok(content) = BoundedFile::read_regular_to_string(&path, MAX_CATALOG_BYTES)
        {
            catalog = Some(content);
            break;
        }
    }
    let radius = layout
        .iter()
        .next()
        .map_or(LayoutSettings::default().radius, |l| l.radius);
    let payload = ThemeUiStateValue::from((
        appearance,
        radius,
        resolved.iter().next().map(|r| r.0),
        catalog,
    ))
    .0;
    commands.trigger(UiStateWrite::<ThemeUiState>::from_event(entity, &payload));
    if let Ok((is_cef, is_modal, zoom)) = pages.get_mut(entity)
        && (is_cef || is_modal)
    {
        if let Some(mut zoom) = zoom {
            zoom.0 = 0.0;
        }
        set_zoom_level(&browsers, &entity, 0.0);
    }
}

fn sync_to_cef(
    appearances: Query<Ref<AppearanceState>>,
    layout: Query<Ref<LayoutSettings>>,
    resolved: Query<Ref<ResolvedColorScheme>>,
    mut schemes: Query<&mut CefColorScheme>,
    mut accept_languages: Query<&mut CefAcceptLanguageList>,
    mut browsers: Option<NonSendMut<Browsers>>,
    ready: Query<Entity, With<PageReady>>,
    mut commands: Commands,
) {
    let changed = appearances.iter().next().is_some_and(|a| a.is_changed())
        || layout.iter().next().is_some_and(|l| l.is_changed())
        || resolved.iter().next().is_some_and(|r| r.is_changed());
    if !changed {
        return;
    }
    let default_appearance = AppearanceState::default();
    let appearance = appearances
        .iter()
        .next()
        .map(Ref::into_inner)
        .unwrap_or(&default_appearance);
    let mode = CefColorModeValue::from(appearance.mode).0;
    for mut scheme in &mut schemes {
        if scheme.0 != mode {
            scheme.0 = mode;
        }
    }
    let locale = Locale::requested(Some(&appearance.locale));
    let next_accept_language_list = AcceptLanguageList::from(&locale).0;
    let mut updated_lang = false;
    for mut current in &mut accept_languages {
        if current.0 != next_accept_language_list {
            current.0 = next_accept_language_list.clone();
            updated_lang = true;
        }
    }
    if (updated_lang || accept_languages.is_empty())
        && let Some(browsers) = browsers.as_deref_mut()
    {
        set_accept_language_list(browsers, &next_accept_language_list);
    }
    let tag = locale.as_str();
    let directory = Paths::current().config().join("locales");
    let mut catalog = None;
    for candidate in [tag, tag.split('-').next().unwrap_or(tag)] {
        let path = directory.join(format!("{candidate}.ftl"));
        if EntryMetadata::try_from(path.as_path()).is_ok_and(|meta| meta.0.is_file())
            && let Ok(content) = BoundedFile::read_regular_to_string(&path, MAX_CATALOG_BYTES)
        {
            catalog = Some(content);
            break;
        }
    }
    let radius = layout
        .iter()
        .next()
        .map_or(LayoutSettings::default().radius, |l| l.radius);
    let payload = ThemeUiStateValue::from((
        appearance,
        radius,
        resolved.iter().next().map(|r| r.0),
        catalog,
    ))
    .0;
    for entity in &ready {
        commands.trigger(UiStateWrite::<ThemeUiState>::from_event(entity, &payload));
    }
}

#[cfg(test)]
mod appearance_bridge_tests {
    use super::{AcceptLanguageList, CefColorModeValue, ThemeUiStateValue};
    use vmux_cef::prelude::ColorMode;
    use vmux_contract::layout::LayoutSettings;
    use vmux_contract::{AppearanceState, ColorScheme, ResolvedScheme};
    use vmux_ui::i18n::Locale;
    use vmux_ui::theme::ThemeScheme;

    #[test]
    fn maps_color_scheme_to_cef_mode() {
        assert_eq!(
            CefColorModeValue::from(ColorScheme::Light).0,
            ColorMode::Light
        );
        assert_eq!(
            CefColorModeValue::from(ColorScheme::Dark).0,
            ColorMode::Dark
        );
        assert_eq!(
            CefColorModeValue::from(ColorScheme::Device).0,
            ColorMode::System
        );
    }

    #[test]
    fn selected_locale_leads_browser_accept_language() {
        assert_eq!(
            AcceptLanguageList::from(&Locale::from("ja")).0,
            "ja,en-US;q=0.9,en;q=0.8"
        );
        assert_eq!(
            AcceptLanguageList::from(&Locale::from("pt-BR")).0,
            "pt-BR,pt;q=0.9,en-US;q=0.8,en;q=0.7"
        );
        assert_eq!(
            AcceptLanguageList::from(&Locale::from("en-US")).0,
            "en-US,en;q=0.9"
        );
    }

    #[test]
    fn resolved_scheme_is_sent_to_pages() {
        let appearance = AppearanceState::default();
        let radius = LayoutSettings::default().radius;
        assert_eq!(
            ThemeUiStateValue::from((&appearance, radius, Some(ResolvedScheme::Light), None))
                .0
                .scheme,
            ThemeScheme::Light
        );
        assert_eq!(
            ThemeUiStateValue::from((&appearance, radius, Some(ResolvedScheme::Dark), None))
                .0
                .scheme,
            ThemeScheme::Dark
        );
    }
}
