use bevy::prelude::*;
use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};

use crate::runtime::{HideAllWindowsRequest, QuitRequest, ShowAllWindowsRequest};
#[cfg(feature = "recording")]
use vmux_capture::recording::{
    CaptureRecordingFinishRequest, CaptureRecordingPauseRequest, CaptureRecordingResumeRequest,
    RecordingStatus,
};
use vmux_menu::{Entry, MenuSet, Selection};
use vmux_setting::AppSettings;
use vmux_ui::i18n::Locale;

pub(crate) struct TrayPlugin;

impl Plugin for TrayPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<TrayRuntime>()
            .add_systems(Startup, setup.after(vmux_setting::SettingsLoadSet))
            .add_systems(
                Update,
                (toggle_visibility, quit_from, control_recording_from).in_set(MenuSet::Dispatch),
            )
            .add_systems(Update, (sync_menu_state, sync_recording));
    }
}

#[derive(Component)]
struct ToggleTrayVisibility;

#[derive(Component)]
struct QuitFromTray;

#[cfg(feature = "recording")]
#[derive(Component)]
struct PauseRecordingFromTray;

#[cfg(feature = "recording")]
#[derive(Component)]
struct ResumeRecordingFromTray;

#[cfg(feature = "recording")]
#[derive(Component)]
struct FinishRecordingFromTray;

struct TrayHandle {
    _tray: TrayIcon,
    toggle: MenuItem,
    quit: MenuItem,
    #[cfg(feature = "recording")]
    pause: MenuItem,
    #[cfg(feature = "recording")]
    resume: MenuItem,
    #[cfg(feature = "recording")]
    done: MenuItem,
    last_any_visible: Option<bool>,
    last_locale: Locale,
    #[cfg(feature = "recording")]
    last_status: Option<RecordingStatus>,
}

#[derive(Default)]
struct TrayRuntime(Option<TrayHandle>);

fn setup(settings: Res<AppSettings>, mut runtime: NonSendMut<TrayRuntime>, mut commands: Commands) {
    let locale = TrayHandle::locale(&settings);
    let menu = Menu::new();
    let toggle = MenuItem::new(TrayHandle::toggle_label(true, &locale), true, None);
    #[cfg(feature = "recording")]
    let pause = MenuItem::new(locale.translate("tray-pause-recording"), false, None);
    #[cfg(feature = "recording")]
    let resume = MenuItem::new(locale.translate("tray-resume-recording"), false, None);
    #[cfg(feature = "recording")]
    let done = MenuItem::new(locale.translate("tray-finish-recording"), false, None);
    let quit = MenuItem::new(locale.translate("tray-quit"), true, None);
    let toggle_id = toggle.id().0.clone();
    let quit_id = quit.id().0.clone();
    #[cfg(feature = "recording")]
    let pause_id = pause.id().0.clone();
    #[cfg(feature = "recording")]
    let resume_id = resume.id().0.clone();
    #[cfg(feature = "recording")]
    let done_id = done.id().0.clone();

    #[cfg(feature = "recording")]
    let append_result = menu.append_items(&[
        &toggle,
        &PredefinedMenuItem::separator(),
        &pause,
        &resume,
        &done,
        &PredefinedMenuItem::separator(),
        &quit,
    ]);
    #[cfg(not(feature = "recording"))]
    let append_result = menu.append_items(&[&toggle, &PredefinedMenuItem::separator(), &quit]);
    if let Err(e) = append_result {
        tracing::error!(error = %e, "failed to append tray menu items");
        return;
    }

    let icon = match TrayHandle::icon() {
        Ok(icon) => icon,
        Err(error) => {
            tracing::error!(%error, "failed to decode product tray icon");
            return;
        }
    };
    let tray = match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(vmux_profile::Product::name())
        .with_icon(icon)
        .with_icon_as_template(true)
        .build()
    {
        Ok(t) => t,
        Err(e) => {
            tracing::error!(error = %e, "failed to build tray icon");
            return;
        }
    };

    runtime.0 = Some(TrayHandle {
        _tray: tray,
        toggle,
        quit,
        #[cfg(feature = "recording")]
        pause,
        #[cfg(feature = "recording")]
        resume,
        #[cfg(feature = "recording")]
        done,
        last_any_visible: None,
        last_locale: locale,
        #[cfg(feature = "recording")]
        last_status: None,
    });
    commands.spawn((
        Name::new("Toggle tray visibility"),
        Entry::identified(toggle_id),
        ToggleTrayVisibility,
    ));
    commands.spawn((
        Name::new("Quit from tray"),
        Entry::identified(quit_id),
        QuitFromTray,
    ));
    #[cfg(feature = "recording")]
    commands.spawn((
        Name::new("Pause recording from tray"),
        Entry::identified(pause_id),
        PauseRecordingFromTray,
    ));
    #[cfg(feature = "recording")]
    commands.spawn((
        Name::new("Resume recording from tray"),
        Entry::identified(resume_id),
        ResumeRecordingFromTray,
    ));
    #[cfg(feature = "recording")]
    commands.spawn((
        Name::new("Finish recording from tray"),
        Entry::identified(done_id),
        FinishRecordingFromTray,
    ));
}

fn toggle_visibility(
    mut selections: MessageReader<Selection>,
    menu_items: Query<(), With<ToggleTrayVisibility>>,
    windows: Query<&Window>,
    mut hide_windows: MessageWriter<HideAllWindowsRequest>,
    mut show_windows: MessageWriter<ShowAllWindowsRequest>,
) {
    if !selections
        .read()
        .any(|selection| menu_items.contains(selection.target()))
    {
        return;
    }
    let any_visible = windows.iter().any(|w| w.visible);
    if any_visible {
        hide_windows.write(HideAllWindowsRequest);
    } else {
        show_windows.write(ShowAllWindowsRequest);
    }
}

fn quit_from(
    mut selections: MessageReader<Selection>,
    menu_items: Query<(), With<QuitFromTray>>,
    mut quit: MessageWriter<QuitRequest>,
) {
    if selections
        .read()
        .any(|selection| menu_items.contains(selection.target()))
    {
        quit.write(QuitRequest);
    }
}

fn control_recording_from(
    mut selections: MessageReader<Selection>,
    #[cfg(feature = "recording")] pause: Query<(), With<PauseRecordingFromTray>>,
    #[cfg(feature = "recording")] resume: Query<(), With<ResumeRecordingFromTray>>,
    #[cfg(feature = "recording")] finish: Query<(), With<FinishRecordingFromTray>>,
    #[cfg(feature = "recording")] mut pause_requests: MessageWriter<CaptureRecordingPauseRequest>,
    #[cfg(feature = "recording")] mut resume_requests: MessageWriter<CaptureRecordingResumeRequest>,
    #[cfg(feature = "recording")] mut finish_requests: MessageWriter<CaptureRecordingFinishRequest>,
) {
    #[cfg(feature = "recording")]
    for selection in selections.read() {
        let target = selection.target();
        if pause.contains(target) {
            pause_requests.write(CaptureRecordingPauseRequest);
        } else if resume.contains(target) {
            resume_requests.write(CaptureRecordingResumeRequest);
        } else if finish.contains(target) {
            finish_requests.write(CaptureRecordingFinishRequest);
        }
    }
    #[cfg(not(feature = "recording"))]
    for _ in selections.read() {}
}

fn sync_menu_state(
    mut runtime: NonSendMut<TrayRuntime>,
    windows: Query<&Window>,
    settings: Res<AppSettings>,
) {
    let Some(handle) = runtime.0.as_mut() else {
        return;
    };
    let any_visible = windows.iter().any(|w| w.visible);
    if handle.last_any_visible == Some(any_visible) && !settings.is_changed() {
        return;
    }
    let locale = TrayHandle::locale(&settings);
    if handle.last_any_visible == Some(any_visible) && handle.last_locale == locale {
        return;
    }
    handle.last_any_visible = Some(any_visible);
    handle.last_locale.clone_from(&locale);
    handle
        .toggle
        .set_text(TrayHandle::toggle_label(any_visible, &locale));
    handle.quit.set_text(locale.translate("tray-quit"));
    #[cfg(feature = "recording")]
    {
        handle
            .pause
            .set_text(locale.translate("tray-pause-recording"));
        handle
            .resume
            .set_text(locale.translate("tray-resume-recording"));
        handle
            .done
            .set_text(locale.translate("tray-finish-recording"));
    }
}

fn sync_recording(
    #[cfg(feature = "recording")] status: Query<&RecordingStatus>,
    #[cfg(feature = "recording")] mut runtime: NonSendMut<TrayRuntime>,
) {
    #[cfg(feature = "recording")]
    {
        let Ok(status) = status.single() else {
            return;
        };
        let Some(handle) = runtime.0.as_mut() else {
            return;
        };
        if handle.last_status == Some(*status) {
            return;
        }
        handle.last_status = Some(*status);

        let recording = !matches!(*status, RecordingStatus::Idle);
        let icon = if recording {
            TrayHandle::recording_icon()
        } else {
            match TrayHandle::icon() {
                Ok(icon) => icon,
                Err(error) => {
                    tracing::error!(%error, "failed to decode product tray icon");
                    return;
                }
            }
        };
        let _ = handle
            ._tray
            .set_icon_with_as_template(Some(icon), !recording);

        handle
            .pause
            .set_enabled(matches!(*status, RecordingStatus::Recording));
        handle
            .resume
            .set_enabled(matches!(*status, RecordingStatus::Paused));
        handle.done.set_enabled(recording);
    }
}

impl TrayHandle {
    fn toggle_label(any_visible: bool, locale: &Locale) -> String {
        if any_visible {
            locale.translate("tray-close-window")
        } else {
            locale.translate("tray-open-window")
        }
    }

    fn locale(settings: &AppSettings) -> Locale {
        let locale = Locale::requested(Some(&settings.appearance.locale));
        let directory = vmux_ecs::profile::ProfilePaths::current()
            .config()
            .join("locales");
        let tag = locale.as_str();
        if let Some(source) = [tag, tag.split('-').next().unwrap_or(tag)]
            .into_iter()
            .find_map(|tag| {
                crate::driver::fs::DesktopFsIo::read_to_string(
                    &directory.join(format!("{tag}.ftl")),
                )
                .ok()
            })
        {
            let _ = locale.register_catalog(&source);
        }
        locale
    }

    fn icon() -> Result<tray_icon::Icon, String> {
        let image = image::load_from_memory_with_format(
            vmux_profile::Product::tray_icon(),
            image::ImageFormat::Png,
        )
        .map_err(|error| error.to_string())?;
        let rgba = image
            .resize_exact(16, 16, image::imageops::FilterType::Lanczos3)
            .into_rgba8();
        tray_icon::Icon::from_rgba(rgba.into_raw(), 16, 16).map_err(|error| error.to_string())
    }

    #[cfg(feature = "recording")]
    fn recording_icon() -> tray_icon::Icon {
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        let (cx, cy, r) = (7.5_f32, 7.5_f32, 5.5_f32);
        for y in 0..16 {
            for x in 0..16 {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                if dx * dx + dy * dy <= r * r {
                    rgba.extend_from_slice(&[224, 38, 38, 255]);
                } else {
                    rgba.extend_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
        tray_icon::Icon::from_rgba(rgba, 16, 16).expect("valid recording rgba")
    }
}

#[cfg(test)]
mod tests {
    use super::TrayHandle;
    use vmux_ui::i18n::Locale;

    #[test]
    fn toggle_label_reflects_visibility() {
        assert_eq!(
            TrayHandle::toggle_label(true, &Locale::from("en-US")),
            "Close Window"
        );
        assert_eq!(
            TrayHandle::toggle_label(false, &Locale::from("en-US")),
            "Open Window"
        );
        assert_eq!(
            TrayHandle::toggle_label(false, &Locale::from("ja")),
            "ウインドウを開く"
        );
    }
}
