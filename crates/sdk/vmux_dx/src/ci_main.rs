use std::env;
use std::process;

use vmux_dx::ci::CiRun;

fn main() {
    match CiRun::try_from(env::args_os().skip(1).collect::<Vec<_>>()).and_then(CiRun::execute) {
        Ok(code) => process::exit(i32::from(code)),
        Err(error) => {
            eprintln!("vmux-ci: {error}");
            process::exit(1);
        }
    }
}
