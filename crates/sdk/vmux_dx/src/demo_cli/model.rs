use std::path::PathBuf;

use bevy_ecs::prelude::*;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct DemoCliParsed;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliCheck {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub slugs: Vec<String>,
    pub stale: bool,
    pub warn_only: bool,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliRecord {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub slugs: Vec<String>,
    pub out_dir: PathBuf,
    pub app_bundle: Option<PathBuf>,
    pub web_dist: Option<PathBuf>,
    pub wallpaper: Option<PathBuf>,
    pub jobs: usize,
    pub screenshots: bool,
    pub only_stale: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliReview {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub media_dir: PathBuf,
    pub out_dir: PathBuf,
    pub slugs: Vec<String>,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliPublish {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub slugs: Vec<String>,
    pub manifest: Option<PathBuf>,
    pub verify_cdn: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliOutput {
    pub ok: bool,
    pub rendered: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DemoCliReportOutput(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct DemoCliAsync;
