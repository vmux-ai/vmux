use bevy_app::{App, Plugin};
use vmux_ecs::FilePath;
use vmux_page::{Page, PageAppearance, PageHostConfig, PageHostMode, PageHostPlugin};
use vmux_window::{WindowHostConfig, WindowHostPlugin};

#[derive(Clone)]
pub struct DesktopConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub transparent: bool,
    pub ime_enabled: bool,
    pub exit_on_last_window_close: bool,
    pub startup_page: Option<&'static Page>,
    pub appearance: PageAppearance,
    pub stylesheet: Option<String>,
    pub asset_directory: Option<FilePath>,
    pub headless: bool,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            title: String::from("Vmux App"),
            width: 1280,
            height: 800,
            transparent: false,
            ime_enabled: true,
            exit_on_last_window_close: true,
            startup_page: None,
            appearance: PageAppearance::Dark,
            stylesheet: None,
            asset_directory: None,
            headless: false,
        }
    }
}

impl DesktopConfig {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Default::default()
        }
    }

    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    pub fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }

    pub fn exit_on_last_window_close(mut self, exit: bool) -> Self {
        self.exit_on_last_window_close = exit;
        self
    }

    pub fn page(mut self, page: &'static Page) -> Self {
        self.startup_page = Some(page);
        self
    }

    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.appearance = appearance;
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.stylesheet = Some(css.into());
        self
    }

    pub fn asset_directory(mut self, directory: impl Into<FilePath>) -> Self {
        self.asset_directory = Some(directory.into());
        self
    }

    pub fn headless(mut self) -> Self {
        self.headless = true;
        self
    }
}

impl From<&DesktopConfig> for WindowHostConfig {
    fn from(config: &DesktopConfig) -> Self {
        Self {
            title: config.title.clone(),
            width: config.width,
            height: config.height,
            transparent: config.transparent,
            ime_enabled: config.ime_enabled,
            exit_on_last_window_close: config.exit_on_last_window_close,
            headless: config.headless,
        }
    }
}

impl From<&DesktopConfig> for PageHostConfig {
    fn from(config: &DesktopConfig) -> Self {
        Self {
            appearance: config.appearance,
            stylesheet: config.stylesheet.clone(),
            asset_directory: config.asset_directory.clone(),
        }
    }
}

#[derive(Default)]
pub struct DesktopPlugin {
    config: DesktopConfig,
}

impl DesktopPlugin {
    pub fn new(config: DesktopConfig) -> Self {
        Self { config }
    }

    pub fn titled(title: impl Into<String>) -> Self {
        Self {
            config: DesktopConfig::new(title),
        }
    }

    pub fn headless(title: impl Into<String>) -> Self {
        Self {
            config: DesktopConfig::new(title).headless(),
        }
    }

    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.config = self.config.size(width, height);
        self
    }

    pub fn transparent(mut self, transparent: bool) -> Self {
        self.config = self.config.transparent(transparent);
        self
    }

    pub fn exit_on_last_window_close(mut self, exit: bool) -> Self {
        self.config = self.config.exit_on_last_window_close(exit);
        self
    }

    pub fn page(mut self, page: &'static Page) -> Self {
        self.config = self.config.page(page);
        self
    }

    pub fn appearance(mut self, appearance: PageAppearance) -> Self {
        self.config = self.config.appearance(appearance);
        self
    }

    pub fn stylesheet(mut self, css: impl Into<String>) -> Self {
        self.config = self.config.stylesheet(css);
        self
    }

    pub fn asset_directory(mut self, directory: impl Into<FilePath>) -> Self {
        self.config = self.config.asset_directory(directory);
        self
    }
}

impl Plugin for DesktopPlugin {
    fn build(&self, app: &mut App) {
        let mode = if self.config.headless {
            PageHostMode::Headless
        } else {
            PageHostMode::Auto
        };
        let mut page_host = PageHostPlugin::new(mode, PageHostConfig::from(&self.config));
        if let Some(page) = self.config.startup_page {
            page_host = page_host.page(page);
        }
        app.add_plugins((
            WindowHostPlugin::new(WindowHostConfig::from(&self.config)),
            page_host,
        ));
    }
}
