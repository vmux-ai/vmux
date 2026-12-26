#[cfg(feature = "runtime")]
use std::collections::BTreeMap;
#[cfg(feature = "runtime")]
use std::ffi::OsString;

use bevy_app::App;
use bevy_ecs::prelude::Name;
#[cfg(feature = "runtime")]
use vmux_ecs::cli::CliInvocation;

use crate::theme::Rgb;

#[cfg(feature = "runtime")]
use super::TtySessionLaunchOptions;
use super::{
    Ansi16Color, Ansi256Color, BoxDrawingMode, DegradedFrame, LoginSessionInvocation,
    LoginSessionSnippet, LoginSessionSpec, LoginSessionStatus, LoginSessionTarget,
    LoginSessionValidationError, TerminalColorProfile, TerminalEnterSequence, TerminalExitSequence,
    TtyEnvironment, TtySessionMode, TtySessionPlugin, TtySessionProfile, TtySignalState,
    TtyTerminalModes,
};

fn base_tty_env() -> TtyEnvironment {
    TtyEnvironment {
        is_tty: true,
        ..TtyEnvironment::default()
    }
}

#[test]
fn detects_linux_virtual_console_from_term_and_dev_tty_path() {
    let linux_term = TtySessionProfile::from(TtyEnvironment {
        term: Some("linux".to_owned()),
        tty_device: Some("/dev/tty1".to_owned()),
        xdg_vtnr: Some("1".to_owned()),
        ..base_tty_env()
    });
    assert_eq!(linux_term.mode, TtySessionMode::LinuxVirtualConsole);
    assert_eq!(linux_term.color_profile, TerminalColorProfile::Ansi16);
    assert_eq!(linux_term.box_drawing, BoxDrawingMode::Ascii);
    assert!(!linux_term.supports_synchronized_output);
    assert!(!linux_term.supports_kitty_keyboard);
    assert!(!linux_term.supports_mouse_sgr);
    assert!(!linux_term.supports_osc_hyperlinks);
    assert!(!linux_term.supports_graphics_protocols);

    let vt_device_only = TtySessionProfile::from(TtyEnvironment {
        term: Some("xterm-256color".to_owned()),
        tty_device: Some("/dev/tty3".to_owned()),
        ..base_tty_env()
    });
    assert_eq!(vt_device_only.mode, TtySessionMode::LinuxVirtualConsole);
    assert_eq!(vt_device_only.color_profile, TerminalColorProfile::Ansi16);
    assert_eq!(vt_device_only.box_drawing, BoxDrawingMode::Ascii);

    let vt_with_truecolor = TtySessionProfile::from(TtyEnvironment {
        term: Some("linux".to_owned()),
        colorterm: Some("truecolor".to_owned()),
        tty_device: Some("/dev/tty2".to_owned()),
        ..base_tty_env()
    });
    assert_eq!(vt_with_truecolor.mode, TtySessionMode::LinuxVirtualConsole);
    assert_eq!(
        vt_with_truecolor.color_profile,
        TerminalColorProfile::TrueColor
    );
    assert_eq!(vt_with_truecolor.box_drawing, BoxDrawingMode::Unicode);
}

#[test]
fn detects_interactive_ssh_no_color_dumb_and_headless_profiles() {
    let xterm_256 = TtySessionProfile::from(TtyEnvironment {
        term: Some("xterm-256color".to_owned()),
        ..base_tty_env()
    });
    assert_eq!(xterm_256.mode, TtySessionMode::Interactive);
    assert_eq!(xterm_256.color_profile, TerminalColorProfile::Ansi256);
    assert_eq!(xterm_256.box_drawing, BoxDrawingMode::Unicode);
    assert!(xterm_256.supports_synchronized_output);
    assert!(xterm_256.supports_kitty_keyboard);
    assert!(xterm_256.supports_mouse_sgr);
    assert!(xterm_256.supports_osc_hyperlinks);
    assert!(xterm_256.supports_graphics_protocols);

    let truecolor = TtySessionProfile::from(TtyEnvironment {
        term: Some("xterm-256color".to_owned()),
        colorterm: Some("truecolor".to_owned()),
        ..base_tty_env()
    });
    assert_eq!(truecolor.mode, TtySessionMode::Interactive);
    assert_eq!(truecolor.color_profile, TerminalColorProfile::TrueColor);

    let ssh = TtySessionProfile::from(TtyEnvironment {
        term: Some("xterm-256color".to_owned()),
        colorterm: Some("24bit".to_owned()),
        ssh_connection: Some("10.0.0.2 51234 10.0.0.1 22".to_owned()),
        vmux_login_session: true,
        ..base_tty_env()
    });
    assert_eq!(ssh.mode, TtySessionMode::SshLogin);
    assert_eq!(ssh.color_profile, TerminalColorProfile::TrueColor);
    assert_eq!(ssh.box_drawing, BoxDrawingMode::Unicode);
    assert!(ssh.login_session);
    assert!(ssh.supports_synchronized_output);
    assert!(ssh.supports_mouse_sgr);
    assert!(!ssh.supports_graphics_protocols);

    let no_color = TtySessionProfile::from(TtyEnvironment {
        term: Some("xterm-256color".to_owned()),
        colorterm: Some("truecolor".to_owned()),
        no_color: true,
        ..base_tty_env()
    });
    assert_eq!(no_color.color_profile, TerminalColorProfile::Monochrome);

    let vt100 = TtySessionProfile::from(TtyEnvironment {
        term: Some("vt100".to_owned()),
        ..base_tty_env()
    });
    assert_eq!(vt100.color_profile, TerminalColorProfile::Ansi16);
    assert_eq!(vt100.box_drawing, BoxDrawingMode::Ascii);
    assert!(!vt100.supports_kitty_keyboard);

    let dumb = TtySessionProfile::from(TtyEnvironment {
        term: Some("dumb".to_owned()),
        ..base_tty_env()
    });
    assert_eq!(dumb.color_profile, TerminalColorProfile::Monochrome);
    assert_eq!(dumb.box_drawing, BoxDrawingMode::Ascii);
    let dumb_modes = TtyTerminalModes::from((&dumb, true));
    assert!(!dumb_modes.alt_screen);
    assert!(!dumb_modes.mouse_sgr);
    assert!(!dumb_modes.kitty_keyboard);

    let headless = TtySessionProfile::from(TtyEnvironment {
        term: Some("xterm-256color".to_owned()),
        colorterm: Some("truecolor".to_owned()),
        is_tty: false,
        ..TtyEnvironment::default()
    });
    assert_eq!(headless.mode, TtySessionMode::Headless);
    assert!(!headless.supports_synchronized_output);
    assert!(!headless.supports_mouse_sgr);
}

#[test]
fn terminal_enter_and_exit_sequences_respect_tty_capabilities() {
    let linux_profile = TtySessionProfile::from(TtyEnvironment {
        term: Some("linux".to_owned()),
        tty_device: Some("/dev/tty1".to_owned()),
        ..base_tty_env()
    });
    let linux_modes = TtyTerminalModes::from((&linux_profile, true));
    assert!(!linux_modes.mouse_sgr);
    assert!(!linux_modes.mouse_motion);
    assert!(!linux_modes.kitty_keyboard);
    assert!(linux_modes.alt_screen);

    let enter = TerminalEnterSequence::from(linux_modes);
    assert!(enter.0.contains("\x1b[?1049h"));
    assert!(!enter.0.contains("\x1b[?1000h"));
    assert!(!enter.0.contains("\x1b[>1u"));

    let exit = TerminalExitSequence::from(linux_modes);
    assert!(exit.0.contains("\x1b[?25h"));
    assert!(exit.0.contains("\x1b[?1049l"));
    assert!(exit.0.ends_with("\x1b[0m"));
    assert!(!exit.0.contains("\x1b[<u"));
    assert!(!exit.0.contains("\x1b[?1006l"));

    let modern_profile = TtySessionProfile::from(TtyEnvironment {
        term: Some("xterm-kitty".to_owned()),
        ..base_tty_env()
    });
    let modern_modes = TtyTerminalModes::from((&modern_profile, true));
    let modern_enter = TerminalEnterSequence::from(modern_modes);
    let modern_exit = TerminalExitSequence::from(modern_modes);
    assert!(modern_enter.0.contains("\x1b[?1003h"));
    assert!(modern_enter.0.contains("\x1b[?1006h"));
    assert!(modern_enter.0.contains("\x1b[>1u"));
    assert!(modern_exit.0.contains("\x1b[<u"));
    assert!(modern_exit.0.contains("\x1b[?1003l"));
    assert!(modern_exit.0.contains("\x1b[?1006l"));
}

#[test]
fn rgb_quantizes_accurately_to_ansi16_and_ansi256() {
    assert_eq!(Ansi16Color::from(Rgb(0, 0, 0)), Ansi16Color(0));
    assert_eq!(Ansi16Color::from(Rgb(170, 0, 0)), Ansi16Color(1));
    assert_eq!(Ansi16Color::from(Rgb(0, 170, 0)), Ansi16Color(2));
    assert_eq!(Ansi16Color::from(Rgb(0, 0, 170)), Ansi16Color(4));
    assert_eq!(Ansi16Color::from(Rgb(85, 85, 85)), Ansi16Color(8));
    assert_eq!(Ansi16Color::from(Rgb(255, 85, 85)), Ansi16Color(9));
    assert_eq!(Ansi16Color::from(Rgb(85, 255, 85)), Ansi16Color(10));
    assert_eq!(Ansi16Color::from(Rgb(255, 255, 255)), Ansi16Color(15));
    assert_eq!(Ansi16Color::from(Rgb(245, 70, 75)), Ansi16Color(9));
    assert_eq!(Ansi16Color::from(Rgb(20, 22, 34)), Ansi16Color(0));

    let Ansi256Color(red_idx) = Ansi256Color::from(Rgb(255, 0, 0));
    assert_eq!(red_idx, 196);
    let Ansi256Color(gray_idx) = Ansi256Color::from(Rgb(128, 128, 128));
    assert!((232..=255).contains(&gray_idx));
}

#[test]
fn degraded_frame_rewrites_colors_box_drawing_and_suppresses_unsupported_escapes() {
    let raw = concat!(
        "\x1b[?2026h",
        "\x1b[1;1H",
        "\x1b[1;38;2;255;85;85;48;2;0;0;170;4:3;58;2;255;0;0m",
        "╭─╮│╰─╯",
        "\x1b]8;;https://vmux.ai\x07link\x1b]8;;\x07",
        "\x1b_Ga=T,f=32;AAAA\x1b\\",
        "\x1bPq#0;2;0;0;0\x1b\\",
        "\x1b[38;5;196m!",
        "\x1b[0m",
        "\x1b[?2026l"
    );

    let linux_profile = TtySessionProfile::from(TtyEnvironment {
        term: Some("linux".to_owned()),
        tty_device: Some("/dev/tty1".to_owned()),
        ..base_tty_env()
    });
    let linux_out = DegradedFrame::from((raw, &linux_profile)).0;
    assert!(!linux_out.contains("\x1b[?2026h"));
    assert!(!linux_out.contains("\x1b[?2026l"));
    assert!(!linux_out.contains("38;2;"));
    assert!(!linux_out.contains("48;2;"));
    assert!(!linux_out.contains("58;2;"));
    assert!(!linux_out.contains("4:3"));
    assert!(!linux_out.contains("\x1b]8;"));
    assert!(!linux_out.contains("\x1b_G"));
    assert!(!linux_out.contains("\x1bPq"));
    assert!(linux_out.contains("\x1b[1;1H"));
    assert!(linux_out.contains("\x1b[1;91;44;4m"));
    assert!(linux_out.contains("+-+|+-+"));
    assert!(linux_out.contains("link"));
    assert!(linux_out.contains("\x1b[31m!"));

    let mono_profile = TtySessionProfile::from(TtyEnvironment {
        term: Some("xterm-256color".to_owned()),
        no_color: true,
        ..base_tty_env()
    });
    let mono_out = DegradedFrame::from((raw, &mono_profile)).0;
    assert!(mono_out.contains("\x1b[1;4m"));
    assert!(!mono_out.contains("91"));
    assert!(!mono_out.contains("44"));
    assert!(mono_out.contains("╭─╮"));

    let full_profile = TtySessionProfile::default();
    let pass_through = DegradedFrame::from((raw, &full_profile)).0;
    assert_eq!(pass_through, raw);
}

#[test]
fn login_session_spec_generates_and_validates_target_configs() {
    let greetd = LoginSessionSpec {
        binary_path: "/usr/bin/vmux".to_owned(),
        user: Some("alice".to_owned()),
        profile: Some("work".to_owned()),
        root: Some("/srv/workspace".to_owned()),
        vt: 2,
        ascii_box: true,
        no_mouse: true,
        target: LoginSessionTarget::Greetd,
    };
    let invocation = LoginSessionInvocation::try_from(&greetd).unwrap();
    assert_eq!(
        invocation.argv,
        vec![
            "/usr/bin/vmux",
            "tui",
            "--login-session",
            "--profile",
            "work",
            "--root",
            "/srv/workspace",
            "--no-mouse",
            "--ascii",
        ]
    );
    assert!(
        invocation
            .environment
            .contains(&("VMUX_LOGIN_SESSION", "1".to_owned()))
    );
    assert!(
        invocation
            .environment
            .contains(&("VMUX_ASCII_BOX", "1".to_owned()))
    );

    let greetd_snippet = LoginSessionSnippet::try_from(&greetd).unwrap();
    assert_eq!(greetd_snippet.suggested_path, "/etc/greetd/config.toml");
    assert!(greetd_snippet.content.contains("vt = 2"));
    assert!(
        greetd_snippet
            .content
            .contains("command = \"/usr/bin/vmux tui --login-session")
    );
    assert!(greetd_snippet.content.contains("user = \"alice\""));

    let ssh = LoginSessionSpec {
        user: Some("ops".to_owned()),
        target: LoginSessionTarget::SshForceCommand,
        ..LoginSessionSpec::default()
    };
    let ssh_snippet = LoginSessionSnippet::try_from(&ssh).unwrap();
    assert!(ssh_snippet.content.contains("Match User ops"));
    assert!(ssh_snippet.content.contains("SetEnv VMUX_LOGIN_SESSION=1"));
    assert!(
        ssh_snippet
            .content
            .contains("ForceCommand /usr/local/bin/vmux tui --login-session")
    );

    let getty = LoginSessionSpec {
        user: Some("dev".to_owned()),
        vt: 1,
        target: LoginSessionTarget::GettyOverride,
        ..LoginSessionSpec::default()
    };
    let getty_snippet = LoginSessionSnippet::try_from(&getty).unwrap();
    assert_eq!(
        getty_snippet.suggested_path,
        "/etc/systemd/system/getty@tty1.service.d/override.conf"
    );
    assert!(getty_snippet.content.contains("--autologin dev"));

    assert_eq!(
        LoginSessionInvocation::try_from(&LoginSessionSpec {
            binary_path: "vmux".to_owned(),
            user: Some("alice".to_owned()),
            ..LoginSessionSpec::default()
        }),
        Err(LoginSessionValidationError::RelativeBinaryPath)
    );
    assert_eq!(
        LoginSessionInvocation::try_from(&LoginSessionSpec {
            user: None,
            target: LoginSessionTarget::Greetd,
            ..LoginSessionSpec::default()
        }),
        Err(LoginSessionValidationError::MissingUser)
    );
    assert_eq!(
        LoginSessionInvocation::try_from(&LoginSessionSpec {
            user: Some("alice;rm -rf /".to_owned()),
            ..LoginSessionSpec::default()
        }),
        Err(LoginSessionValidationError::UnsafeCharacters { field: "user" })
    );
    assert_eq!(
        LoginSessionInvocation::try_from(&LoginSessionSpec {
            user: Some("alice".to_owned()),
            vt: 0,
            ..LoginSessionSpec::default()
        }),
        Err(LoginSessionValidationError::InvalidVt(0))
    );
}

#[test]
fn tty_session_plugin_initializes_profile_and_syncs_login_spec_in_ecs() {
    let mut app = App::new();
    app.add_plugins(TtySessionPlugin {
        login_session_flag: true,
        no_mouse_flag: true,
        ascii_box_flag: false,
        environment: Some(TtyEnvironment {
            term: Some("linux".to_owned()),
            tty_device: Some("/dev/tty1".to_owned()),
            is_tty: true,
            ..TtyEnvironment::default()
        }),
    });
    app.world_mut().spawn((
        Name::new("LoginSessionSpec"),
        LoginSessionSpec {
            user: Some("alice".to_owned()),
            target: LoginSessionTarget::Greetd,
            ..LoginSessionSpec::default()
        },
    ));
    app.finish();
    app.cleanup();
    app.update();

    let profile = app
        .world_mut()
        .query::<&TtySessionProfile>()
        .single(app.world())
        .unwrap();
    assert_eq!(profile.mode, TtySessionMode::LinuxVirtualConsole);
    assert_eq!(profile.color_profile, TerminalColorProfile::Ansi16);
    assert_eq!(profile.box_drawing, BoxDrawingMode::Ascii);
    assert!(profile.login_session);
    assert!(!profile.supports_mouse_sgr);

    let signal_state = app
        .world_mut()
        .query::<&TtySignalState>()
        .single(app.world())
        .unwrap();
    assert!(!signal_state.terminated);
    assert_eq!(signal_state.signal_code, None);

    let status = app
        .world_mut()
        .query::<&LoginSessionStatus>()
        .single(app.world())
        .unwrap();
    let (invocation, snippet) = status.result.as_ref().expect("valid greetd spec");
    assert!(invocation.argv.contains(&"--login-session".to_owned()));
    assert!(snippet.content.contains("user = \"alice\""));
}

#[cfg(feature = "runtime")]
#[test]
fn cli_invocation_maps_login_session_and_fallback_flags_into_launch_options() {
    let mut arguments = BTreeMap::new();
    arguments.insert("login-session".to_owned(), vec![OsString::from("true")]);
    arguments.insert("no-mouse".to_owned(), vec![OsString::from("true")]);
    arguments.insert("ascii".to_owned(), vec![OsString::from("true")]);
    let invocation = CliInvocation {
        command: "dx.tui".to_owned(),
        arguments,
    };
    let options = TtySessionLaunchOptions::from(&invocation);
    assert!(options.login_session_flag);
    assert!(options.no_mouse_flag);
    assert!(options.ascii_box_flag);

    let mut app = App::new();
    app.add_plugins(TtySessionPlugin {
        login_session_flag: options.login_session_flag,
        no_mouse_flag: options.no_mouse_flag,
        ascii_box_flag: options.ascii_box_flag,
        environment: Some(TtyEnvironment {
            term: Some("xterm-256color".to_owned()),
            colorterm: Some("truecolor".to_owned()),
            is_tty: true,
            ..TtyEnvironment::default()
        }),
    });
    app.finish();
    app.cleanup();
    app.update();

    let profile = app
        .world_mut()
        .query::<&TtySessionProfile>()
        .single(app.world())
        .unwrap();
    assert!(profile.login_session);
    assert!(!profile.supports_mouse_sgr);
    assert_eq!(profile.box_drawing, BoxDrawingMode::Ascii);
}
