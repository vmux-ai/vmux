use bevy_ecs::prelude::Entity;
use cef::ImplBrowserHost;

use crate::platform::active::surface;

use super::Browsers;

pub fn windowed_view_ready(browsers: &Browsers, webview: &Entity) -> bool {
    browsers
        .browsers
        .get(webview)
        .is_some_and(|browser| surface::windowed_view_ready(&browser.host, browser.windowed))
}

pub fn windowed_view_state(browsers: &Browsers, webview: &Entity) -> Option<String> {
    let browser = browsers.browsers.get(webview)?;
    surface::windowed_view_state(
        &browser.host,
        &browser.platform,
        browser.windowed,
        browser.hidden.get(),
    )
}

pub fn windowed_has_native_focus(browsers: &Browsers, webview: &Entity) -> Option<bool> {
    let browser = browsers.browsers.get(webview)?;
    surface::windowed_has_native_focus(&browser.host, browser.windowed, browser.allow_native_focus)
}

pub fn set_windowed_focus(browsers: &Browsers, webview: &Entity, focused: bool) {
    if let Some(browser) = browsers.browsers.get(webview)
        && browser.windowed
        && browser.allow_native_focus
    {
        surface::apply_windowed_focus(&browser.host, focused);
        if browser.last_renderer_focus.replace(Some(focused)) != Some(focused) {
            browser.host.set_focus(focused as _);
        }
    }
}

pub fn attach_media_overlay(browsers: &Browsers, webview: &Entity, file_path: &str) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::attach_media_overlay(&browser.host, &browser.platform, file_path);
}

pub fn set_media_overlay(
    browsers: &Browsers,
    webview: &Entity,
    file_path: &str,
    rect: (f32, f32, f32, f32),
) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::set_media_overlay(&browser.host, &browser.platform, file_path, rect);
}

pub fn detach_media_overlay(browsers: &Browsers, webview: &Entity) {
    if let Some(browser) = browsers.browsers.get(webview) {
        surface::detach_media_overlay(&browser.platform);
    }
}

pub fn set_agent_badge(
    browsers: &Browsers,
    webview: &Entity,
    scale: f32,
    badge: Option<(&[u8], u32, u32, [f32; 3], u8)>,
) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::set_agent_badge(&browser.host, &browser.platform, scale, badge);
}

pub fn set_windowed_corner_cover(
    browsers: &Browsers,
    webview: &Entity,
    radius_px: f32,
    scale: f32,
    all_corners: bool,
    backdrop_rgb: [f32; 3],
) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::set_windowed_corner_cover(
        &browser.host,
        &browser.platform,
        radius_px,
        scale,
        all_corners,
        backdrop_rgb,
    );
}

pub fn set_windowed_frame(
    browsers: &Browsers,
    webview: &Entity,
    left_px: f32,
    top_px: f32,
    w_px: f32,
    h_px: f32,
    scale: f32,
) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::set_windowed_frame(
        &browser.host,
        &browser.platform,
        left_px,
        top_px,
        w_px,
        h_px,
        scale,
    );
}

pub fn set_windowed_corner_radius(
    browsers: &Browsers,
    webview: &Entity,
    radius_px: f32,
    scale: f32,
    all_corners: bool,
) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::set_windowed_corner_radius(
        &browser.host,
        &browser.platform,
        radius_px,
        scale,
        all_corners,
    );
}

pub fn set_windowed_focus_ring(
    browsers: &Browsers,
    webview: &Entity,
    width_px: f32,
    scale: f32,
    rgb: [f32; 3],
) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::set_windowed_focus_ring(&browser.host, &browser.platform, width_px, scale, rgb);
}

pub fn set_windowed_hidden(browsers: &Browsers, webview: &Entity, hidden: bool) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::set_windowed_hidden(&browser.host, &browser.platform, &browser.hidden, hidden);
}

pub fn set_windowed_interactive(browsers: &Browsers, webview: &Entity, interactive: bool) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::set_windowed_interactive(&browser.host, &browser.platform, interactive);
}

pub fn host_in_child_window(
    browsers: &Browsers,
    webview: &Entity,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> bool {
    let Some(browser) = browsers.browsers.get(webview) else {
        return false;
    };
    if !browser.windowed {
        return false;
    }
    surface::host_in_child_window(&browser.host, &browser.platform, x, y, width, height)
}

pub fn ensure_child_window_key(browsers: &Browsers, webview: &Entity) -> bool {
    let Some(browser) = browsers.browsers.get(webview) else {
        return false;
    };
    if !browser.windowed {
        return false;
    }
    surface::ensure_child_window_key(&browser.platform)
}

pub fn hide_child_window(browsers: &Browsers, webview: &Entity) -> bool {
    let Some(browser) = browsers.browsers.get(webview) else {
        return false;
    };
    if !browser.windowed {
        return false;
    }
    surface::hide_child_window(&browser.platform)
}

pub fn raise_windowed_to_front(browsers: &Browsers, webview: &Entity) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::raise_windowed_to_front(&browser.host, &browser.platform);
}

pub fn set_windowed_z_position(browsers: &Browsers, webview: &Entity, z: f64) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::set_windowed_z_position(&browser.host, &browser.platform, z);
}

pub fn lower_windowed_to_back(browsers: &Browsers, webview: &Entity) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    if !browser.windowed {
        return;
    }
    surface::lower_windowed_to_back(&browser.host, &browser.platform);
}

pub fn nudge_windowed_repaint(browsers: &Browsers, webview: &Entity) -> bool {
    let Some(browser) = browsers.browsers.get(webview) else {
        return false;
    };
    if !browser.windowed {
        return false;
    }
    surface::nudge_windowed_repaint(&browser.host, &browser.platform)
}

pub fn windowed_view_matches_window(
    browsers: &Browsers,
    webview: &Entity,
    expected: isize,
) -> bool {
    let Some(browser) = browsers.browsers.get(webview) else {
        return false;
    };
    if !browser.windowed {
        return false;
    }
    surface::windowed_view_matches_window(&browser.host, expected)
}

pub fn try_raise_windowed_to_front(browsers: &Browsers, webview: &Entity) -> bool {
    let Some(browser) = browsers.browsers.get(webview) else {
        return false;
    };
    if !browser.windowed {
        return false;
    }
    surface::try_raise_windowed_to_front(&browser.host, &browser.platform)
}
