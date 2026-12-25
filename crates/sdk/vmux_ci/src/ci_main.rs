fn main() {
    match vmux_ci::CiRun::try_from(std::env::args_os().skip(1).collect::<Vec<_>>())
        .and_then(vmux_ci::CiRun::execute)
    {
        Ok(code) => std::process::exit(i32::from(code)),
        Err(error) => {
            eprintln!("vmux-ci: {error}");
            std::process::exit(1);
        }
    }
}
