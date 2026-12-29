use cef::{args::Args, *};
use std::process;
use std::ptr;
use vmux_cef::core::prelude::*;

fn main() {
    let args = Args::new();
    let _loader = load_cef_render_library();
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let mut app = cef::App::from(RenderProcessAppBuilder::default());
    let code = execute_process(Some(args.as_main_args()), Some(&mut app), ptr::null_mut());
    process::exit(code);
}
