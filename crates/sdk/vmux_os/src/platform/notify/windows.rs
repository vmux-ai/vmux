use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingRuntime, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake, Lane};

use crate::notify::dispatch::{DeliverNotificationJob, DeliveryOutcome};
use crate::notify::model::NotificationUrgency;

const TOAST_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$toast = $xml.CreateElement('toast')
if ($env:VMUX_NOTIFY_SCENARIO) { $toast.SetAttribute('scenario', $env:VMUX_NOTIFY_SCENARIO) }
$visual = $xml.CreateElement('visual')
$binding = $xml.CreateElement('binding')
$binding.SetAttribute('template', 'ToastGeneric')
$title = $xml.CreateElement('text')
$title.AppendChild($xml.CreateTextNode($env:VMUX_NOTIFY_TITLE)) | Out-Null
$binding.AppendChild($title) | Out-Null
if ($env:VMUX_NOTIFY_SUBTITLE) {
    $sub = $xml.CreateElement('text')
    $sub.AppendChild($xml.CreateTextNode($env:VMUX_NOTIFY_SUBTITLE)) | Out-Null
    $binding.AppendChild($sub) | Out-Null
}
$body = $xml.CreateElement('text')
$body.AppendChild($xml.CreateTextNode($env:VMUX_NOTIFY_BODY)) | Out-Null
$binding.AppendChild($body) | Out-Null
$visual.AppendChild($binding) | Out-Null
$toast.AppendChild($visual) | Out-Null
if ($env:VMUX_NOTIFY_SILENT -eq '1') {
    $audio = $xml.CreateElement('audio')
    $audio.SetAttribute('silent', 'true')
    $toast.AppendChild($audio) | Out-Null
}
$xml.AppendChild($toast) | Out-Null
$notification = [Windows.UI.Notifications.ToastNotification]::new($xml)
$notifier = [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Vmux')
$notifier.Show($notification)"#;

pub(crate) struct PlatformNotifyPlugin;

impl Plugin for PlatformNotifyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            submit
                .in_set(JobSet::Submit)
                .run_if(any_with_component::<DeliverNotificationJob>),
        );
    }
}

fn submit(
    pending: Query<
        (Entity, &DeliverNotificationJob, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<DeliveryOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let scenario = match job.urgency {
                    NotificationUrgency::Critical => "urgent",
                    NotificationUrgency::Low | NotificationUrgency::Normal => "",
                };
                let mut command = Command::new("powershell.exe");
                command
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-WindowStyle",
                        "Hidden",
                        "-Command",
                        TOAST_SCRIPT,
                    ])
                    .env("VMUX_NOTIFY_TITLE", &job.title)
                    .env("VMUX_NOTIFY_BODY", &job.body)
                    .env(
                        "VMUX_NOTIFY_SUBTITLE",
                        job.subtitle.as_deref().unwrap_or(""),
                    )
                    .env("VMUX_NOTIFY_SCENARIO", scenario)
                    .env("VMUX_NOTIFY_SILENT", if job.silent { "1" } else { "0" });
                let result = match command.output() {
                    Ok(output) if output.status.success() => Ok(()),
                    Ok(output) => {
                        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                        if stderr.is_empty() {
                            Err(format!(
                                "powershell.exe exited with status {}",
                                output.status
                            ))
                        } else {
                            Err(format!("powershell.exe failed: {stderr}"))
                        }
                    }
                    Err(error) => Err(format!("failed to invoke powershell.exe: {error}")),
                };
                DeliveryOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<DeliverNotificationJob>()
                .try_insert(OperationState::Running);
        }
    }
}
