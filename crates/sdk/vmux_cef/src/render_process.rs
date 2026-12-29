use cef::args::Args;
use cef::{api_hash, execute_process, sys};
use std::process;
use std::ptr;

use crate::platform::active::load_cef_render_library;
use app::RenderProcessAppBuilder;

pub mod app;
pub mod cef_api_handler;
pub mod registry;
pub mod render_process_handler;

pub fn execute_render_process() {
    let args = Args::new();
    let _loader = load_cef_render_library();
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let mut app = cef::App::from(RenderProcessAppBuilder::default());
    let code = execute_process(Some(args.as_main_args()), Some(&mut app), ptr::null_mut());
    process::exit(code);
}
