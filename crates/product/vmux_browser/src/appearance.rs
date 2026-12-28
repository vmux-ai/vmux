use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands, SystemParam};
use vmux_cef::core::prelude::WebviewCommittedNavigationEvent;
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

#[derive(SystemParam)]
pub(crate) struct BrowserTheme<'w, 's> {
    appearances: Query<'w, 's, Ref<'static, AppearanceState>>,
    layout: Query<'w, 's, Ref<'static, LayoutSettings>>,
    resolved: Query<'w, 's, Ref<'static, ResolvedColorScheme>>,
}

impl BrowserTheme<'_, '_> {
    pub(crate) fn accept_language_list(locale: &Locale) -> String {
        let locale = locale.as_str().trim();
        let language = locale.split('-').next().unwrap_or(locale);
        if language.eq_ignore_ascii_case("en") {
            if locale.eq_ignore_ascii_case(language) {
                return "en,en-US;q=0.9".to_string();
            }
            return format!("{locale},en;q=0.9");
        }
        if locale.eq_ignore_ascii_case(language) {
            return format!("{locale},en-US;q=0.9,en;q=0.8");
        }
        format!("{locale},{language};q=0.9,en-US;q=0.8,en;q=0.7")
    }
    fn is_changed(&self) -> bool {
        self.appearances
            .iter()
            .next()
            .is_some_and(|a| a.is_changed())
            || self.layout.iter().next().is_some_and(|l| l.is_changed())
            || self.resolved.iter().next().is_some_and(|r| r.is_changed())
    }

    fn locale_tag(&self) -> String {
        self.appearances
            .iter()
            .next()
            .map(|a| a.locale.clone())
            .unwrap_or_else(|| AppearanceState::default().locale)
    }

    fn color_mode(&self) -> ColorMode {
        let mode = self
            .appearances
            .iter()
            .next()
            .map_or(ColorScheme::default(), |a| a.mode);
        match mode {
            ColorScheme::Light => ColorMode::Light,
            ColorScheme::Dark => ColorMode::Dark,
            ColorScheme::Device => ColorMode::System,
        }
    }

    fn catalog(locale: &Locale) -> Option<String> {
        let tag = locale.as_str();
        let directory = Paths::current().config().join("locales");
        for candidate in [tag, tag.split('-').next().unwrap_or(tag)] {
            let path = directory.join(format!("{candidate}.ftl"));
            if EntryMetadata::try_from(path.as_path()).is_ok_and(|meta| meta.0.is_file())
                && let Ok(content) = BoundedFile::read_regular_to_string(&path, MAX_CATALOG_BYTES)
            {
                return Some(content);
            }
        }
        None
    }

    fn theme(&self) -> ThemeUiState {
        let default_appearance = AppearanceState::default();
        let appearance = self
            .appearances
            .iter()
            .next()
            .map(Ref::into_inner)
            .unwrap_or(&default_appearance);
        let locale = Locale::requested(Some(&appearance.locale));
        let resolved = self
            .resolved
            .iter()
            .next()
            .map(|resolved| resolved.0)
            .unwrap_or_else(|| ResolvedScheme::resolve(appearance.mode, None));
        ThemeUiState {
            radius: self
                .layout
                .iter()
                .next()
                .map_or(LayoutSettings::default().radius, |layout| layout.radius),
            catalog: Self::catalog(&locale),
            locale: String::from(locale),
            scheme: match resolved {
                ResolvedScheme::Light => ThemeScheme::Light,
                ResolvedScheme::Dark => ThemeScheme::Dark,
            },
            preset: ThemePreset::from_id(&appearance.preset).unwrap_or_default(),
            project_icon: appearance.project_icon,
        }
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
    theme: BrowserTheme,
    mut browsers: Option<NonSendMut<Browsers>>,
) {
    committed.clear();
    let Some(browsers) = browsers.as_deref_mut() else {
        return;
    };

    set_color_scheme(browsers, theme.color_mode());
}

fn webview_ready_send_theme(
    trigger: On<UiPageReady>,
    browsers: NonSend<Browsers>,
    theme: BrowserTheme,
    cef_q: Query<(), With<LayoutCef>>,
    modal_q: Query<(), With<WindowOverlay>>,
    mut zoom_q: Query<&mut ZoomLevel>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    commands.trigger(UiStateWrite::<ThemeUiState>::from_event(
        entity,
        &theme.theme(),
    ));
    if cef_q.get(entity).is_ok() || modal_q.get(entity).is_ok() {
        if let Ok(mut zoom) = zoom_q.get_mut(entity) {
            zoom.0 = 0.0;
        }
        set_zoom_level(&browsers, &entity, 0.0);
    }
}

fn sync_to_cef(
    theme: BrowserTheme,
    mut schemes: Query<&mut CefColorScheme>,
    mut accept_languages: Query<&mut AcceptLanguageList>,
    mut browsers: Option<NonSendMut<Browsers>>,
    ready: Query<Entity, With<PageReady>>,
    mut commands: Commands,
) {
    if !theme.is_changed() {
        return;
    }
    let mode = theme.color_mode();
    for mut scheme in &mut schemes {
        if scheme.0 != mode {
            scheme.0 = mode;
        }
    }
    let locale_tag = theme.locale_tag();
    let locale = Locale::requested(Some(&locale_tag));
    let next_accept_language_list = BrowserTheme::accept_language_list(&locale);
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
    let payload = theme.theme();
    for entity in &ready {
        commands.trigger(UiStateWrite::<ThemeUiState>::from_event(entity, &payload));
    }
}

#[cfg(test)]
mod appearance_bridge_tests {
    use super::BrowserTheme;
    use bevy_ecs::prelude::*;
    use bevy_ecs::system::RunSystemOnce;
    use vmux_cef::prelude::ColorMode;
    use vmux_contract::layout::LayoutSettings;
    use vmux_contract::{AppearanceState, ColorScheme, ResolvedColorScheme, ResolvedScheme};
    use vmux_ui::i18n::Locale;
    use vmux_ui::theme::ThemeScheme;

    #[test]
    fn maps_color_scheme_to_cef_mode() {
        let mut world = World::new();
        world.spawn(LayoutSettings::default());
        let appearance = world
            .spawn(AppearanceState {
                mode: ColorScheme::Light,
                ..Default::default()
            })
            .id();
        assert_eq!(
            world
                .run_system_once(|theme: BrowserTheme| theme.color_mode())
                .unwrap(),
            ColorMode::Light
        );
        world.get_mut::<AppearanceState>(appearance).unwrap().mode = ColorScheme::Dark;
        assert_eq!(
            world
                .run_system_once(|theme: BrowserTheme| theme.color_mode())
                .unwrap(),
            ColorMode::Dark
        );
        world.get_mut::<AppearanceState>(appearance).unwrap().mode = ColorScheme::Device;
        assert_eq!(
            world
                .run_system_once(|theme: BrowserTheme| theme.color_mode())
                .unwrap(),
            ColorMode::System
        );
    }

    #[test]
    fn selected_locale_leads_browser_accept_language() {
        assert_eq!(
            BrowserTheme::accept_language_list(&Locale::from("ja")),
            "ja,en-US;q=0.9,en;q=0.8"
        );
        assert_eq!(
            BrowserTheme::accept_language_list(&Locale::from("pt-BR")),
            "pt-BR,pt;q=0.9,en-US;q=0.8,en;q=0.7"
        );
        assert_eq!(
            BrowserTheme::accept_language_list(&Locale::from("en-US")),
            "en-US,en;q=0.9"
        );
    }

    #[test]
    fn resolved_scheme_is_sent_to_pages() {
        let mut world = World::new();
        world.spawn((LayoutSettings::default(), AppearanceState::default()));
        let entity = world.spawn(ResolvedColorScheme(ResolvedScheme::Light)).id();
        assert_eq!(
            world
                .run_system_once(|theme: BrowserTheme| theme.theme().scheme)
                .unwrap(),
            ThemeScheme::Light
        );
        world
            .entity_mut(entity)
            .insert(ResolvedColorScheme(ResolvedScheme::Dark));
        assert_eq!(
            world
                .run_system_once(|theme: BrowserTheme| theme.theme().scheme)
                .unwrap(),
            ThemeScheme::Dark
        );
    }
}
