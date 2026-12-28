pub(super) use cli::{
    LinuxAlertExit, LinuxAlertTool, LinuxKdialogAlertCommand, LinuxKdialogOpenCommand,
    LinuxKdialogSaveCommand, LinuxZenityAlertCommand, LinuxZenityOpenCommand,
    LinuxZenitySaveCommand,
};
#[cfg(target_os = "linux")]
pub(super) use portal::{LinuxCommandSpec, LinuxUriList};
pub(super) use portal::{
    LinuxPortalHandlePath, LinuxPortalOpenCommand, LinuxPortalResponse, LinuxPortalSaveCommand,
};

mod cli;
mod portal;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::dialog::model::{
        AlertDialogOutcome, AlertDialogRequest, AlertKind, DialogId, FileFilter,
        OpenFileDialogRequest, SaveFileDialogRequest,
    };

    #[test]
    fn builds_portal_zenity_and_kdialog_open_commands() {
        let request = OpenFileDialogRequest {
            id: DialogId(7),
            title: Some("Open Source".to_string()),
            directory: Some(PathBuf::from("/home/dev/proj")),
            filters: vec![FileFilter {
                name: "Rust".to_string(),
                extensions: vec!["rs".to_string(), "toml".to_string()],
            }],
            multiple: true,
            pick_directories: false,
        };

        let portal = LinuxPortalOpenCommand::from((&request, "vmux_7")).0;
        assert_eq!(portal.program, "gdbus");
        assert!(
            portal
                .args
                .contains(&"org.freedesktop.portal.FileChooser.OpenFile".to_string())
        );
        let options = portal.args.last().expect("options dict");
        assert!(options.contains("'handle_token': <'vmux_7'>"));
        assert!(options.contains("'multiple': <true>"));
        assert!(options.contains("b\"/home/dev/proj\\x00\""));
        assert!(options.contains("('Rust', [(uint32 0, '*.rs'), (uint32 0, '*.toml')])"));

        let zenity = LinuxZenityOpenCommand::from(&request).0;
        assert_eq!(zenity.program, "zenity");
        assert!(zenity.args.contains(&"--multiple".to_string()));
        assert!(
            zenity
                .args
                .contains(&"--filename=/home/dev/proj/".to_string())
        );
        assert!(
            zenity
                .args
                .contains(&"--file-filter=Rust | *.rs *.toml".to_string())
        );

        let kdialog = LinuxKdialogOpenCommand::from(&request).0;
        assert_eq!(kdialog.program, "kdialog");
        assert!(kdialog.args.contains(&"--getopenfilename".to_string()));
        assert!(kdialog.args.contains(&"--separate-output".to_string()));
        assert!(kdialog.args.contains(&"*.rs *.toml|Rust".to_string()));
    }

    #[test]
    fn builds_portal_zenity_and_kdialog_save_commands() {
        let request = SaveFileDialogRequest {
            id: DialogId(9),
            title: Some("Export".to_string()),
            directory: Some(PathBuf::from("/tmp")),
            default_name: Some("out.json".to_string()),
            filters: vec![FileFilter {
                name: "JSON".to_string(),
                extensions: vec!["json".to_string()],
            }],
        };

        let portal = LinuxPortalSaveCommand::from((&request, "vmux_save_9")).0;
        assert!(
            portal
                .args
                .contains(&"org.freedesktop.portal.FileChooser.SaveFile".to_string())
        );
        assert!(
            portal
                .args
                .last()
                .expect("opts")
                .contains("'current_name': <'out.json'>")
        );

        let zenity = LinuxZenitySaveCommand::from(&request).0;
        assert!(zenity.args.contains(&"--save".to_string()));
        assert!(
            zenity
                .args
                .contains(&"--filename=/tmp/out.json".to_string())
        );

        let kdialog = LinuxKdialogSaveCommand::from(&request).0;
        assert!(kdialog.args.contains(&"--getsavefilename".to_string()));
        assert!(kdialog.args.contains(&"/tmp/out.json".to_string()));
    }

    #[test]
    fn parses_portal_handle_response_and_percent_encoded_uris() {
        let handle = LinuxPortalHandlePath::try_from(
            "(objectpath '/org/freedesktop/portal/desktop/request/1_42/vmux_7',)\n",
        )
        .expect("portal handle");
        assert_eq!(
            handle.0,
            "/org/freedesktop/portal/desktop/request/1_42/vmux_7"
        );

        let ok_line = "/org/freedesktop/portal/desktop/request/1_42/vmux_7: org.freedesktop.portal.Request.Response (uint32 0, {'uris': <['file:///tmp/my%20file.rs', 'file://localhost/tmp/caf%C3%A9.toml']>})";
        let outcome = LinuxPortalResponse::try_from(ok_line)
            .expect("portal response")
            .0;
        assert!(!outcome.cancelled);
        assert_eq!(
            outcome.paths,
            vec![
                PathBuf::from("/tmp/my file.rs"),
                PathBuf::from("/tmp/café.toml"),
            ]
        );

        let cancel_line = "/org/freedesktop/portal/desktop/request/1_42/vmux_7: org.freedesktop.portal.Request.Response (uint32 1, @a{sv} {})";
        let cancelled = LinuxPortalResponse::try_from(cancel_line)
            .expect("cancelled response")
            .0;
        assert!(cancelled.cancelled);
        assert!(cancelled.paths.is_empty());
    }

    #[test]
    fn maps_zenity_and_kdialog_alert_commands_and_exit_codes() {
        let request = AlertDialogRequest {
            id: DialogId(8),
            title: "Unsaved Changes".to_string(),
            message: "Save before closing?".to_string(),
            kind: AlertKind::Warning,
            buttons: vec![
                "Save".to_string(),
                "Cancel".to_string(),
                "Discard".to_string(),
            ],
        };
        let zenity = LinuxZenityAlertCommand::from(&request).0;
        assert!(zenity.args.contains(&"--extra-button=Discard".to_string()));

        let extra_clicked = AlertDialogOutcome::from(LinuxAlertExit {
            tool: LinuxAlertTool::Zenity,
            exit_code: Some(1),
            stdout: "Discard\n".to_string(),
            buttons: request.buttons.clone(),
        });
        assert_eq!(extra_clicked.button_index, Some(2));
        assert!(!extra_clicked.cancelled);

        let kdialog = LinuxKdialogAlertCommand::from(&request).0;
        assert!(kdialog.args.contains(&"--yesnocancel".to_string()));
        let third = AlertDialogOutcome::from(LinuxAlertExit {
            tool: LinuxAlertTool::Kdialog,
            exit_code: Some(2),
            stdout: String::new(),
            buttons: request.buttons,
        });
        assert_eq!(third.button_index, Some(2));
    }
}
