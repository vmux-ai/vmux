use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use image::{ImageFormat, Rgba, RgbaImage};

use super::media::{MediaPathGenerator, SimulatorRecordingState};
use super::{
    ActiveSimulatorView, Axe, SimulatorControlResponse, SimulatorDevice, SimulatorDeviceOps,
    ViewSelector,
};
use crate::driver::media::SimulatorMediaDriver;

pub(super) struct SimulatorMediaToolsPlugin;

impl Plugin for SimulatorMediaToolsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SimulatorRecordVideoRequest>()
            .add_message::<SimulatorVisualDiffToolRequest>()
            .add_message::<SimulatorConsoleLogsToolRequest>()
            .add_message::<SimulatorUiConfigToolRequest>()
            .add_systems(
                Update,
                (
                    handle_record_tool,
                    handle_visual_diff_tool,
                    handle_console_logs_tool,
                    handle_ui_config_tool,
                ),
            );
    }
}

#[derive(Message, Clone)]
pub struct SimulatorRecordVideoRequest {
    pub request_id: [u8; 16],
    pub start: bool,
    pub output: Option<String>,
}

#[derive(Message, Clone)]
pub struct SimulatorVisualDiffToolRequest {
    pub request_id: [u8; 16],
    pub baseline: String,
    pub current: Option<String>,
    pub diff_output: Option<String>,
}

#[derive(Message, Clone)]
pub struct SimulatorConsoleLogsToolRequest {
    pub request_id: [u8; 16],
    pub seconds: u32,
    pub filter: Option<String>,
    pub limit: usize,
}

#[derive(Message, Clone)]
pub struct SimulatorUiConfigToolRequest {
    pub request_id: [u8; 16],
    pub appearance: Option<String>,
    pub content_size: Option<String>,
}

pub(super) struct VisualDiffOutcome {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) mismatched_pixels: u64,
    pub(super) total_pixels: u64,
    pub(super) diff_ratio_bps: u32,
    pub(super) diff_png: Vec<u8>,
}

pub(super) struct PngVisualDiff<'a> {
    pub(super) baseline: &'a [u8],
    pub(super) current: &'a [u8],
    pub(super) channel_threshold: u8,
}

impl PngVisualDiff<'_> {
    pub(super) fn compare(&self) -> Result<VisualDiffOutcome, String> {
        let base_img = image::load_from_memory_with_format(self.baseline, ImageFormat::Png)
            .map_err(|error| format!("invalid baseline PNG: {error}"))?
            .to_rgba8();
        let curr_img = image::load_from_memory_with_format(self.current, ImageFormat::Png)
            .map_err(|error| format!("invalid current PNG: {error}"))?
            .to_rgba8();
        if base_img.dimensions() != curr_img.dimensions() {
            return Err(format!(
                "visual diff dimension mismatch: baseline {}x{} vs current {}x{}",
                base_img.width(),
                base_img.height(),
                curr_img.width(),
                curr_img.height()
            ));
        }
        let (width, height) = base_img.dimensions();
        let total_pixels = u64::from(width) * u64::from(height);
        let mut mismatched_pixels = 0u64;
        let mut diff_img = RgbaImage::new(width, height);
        for (x, y, base_px) in base_img.enumerate_pixels() {
            let curr_px = curr_img.get_pixel(x, y);
            let changed = (0..4).any(|channel| {
                base_px[channel].abs_diff(curr_px[channel]) > self.channel_threshold
            });
            if changed {
                mismatched_pixels += 1;
                diff_img.put_pixel(x, y, Rgba([239, 68, 68, 255]));
            } else {
                let luma = ((u16::from(curr_px[0]) * 77
                    + u16::from(curr_px[1]) * 150
                    + u16::from(curr_px[2]) * 29)
                    >> 8) as u8;
                let dimmed = luma / 2;
                diff_img.put_pixel(x, y, Rgba([dimmed, dimmed, dimmed, 255]));
            }
        }
        let diff_ratio_bps = mismatched_pixels
            .saturating_mul(10_000)
            .checked_div(total_pixels)
            .unwrap_or(0)
            .min(10_000) as u32;
        let mut diff_png = Vec::new();
        diff_img
            .write_to(&mut Cursor::new(&mut diff_png), ImageFormat::Png)
            .map_err(|error| format!("failed to encode diff PNG: {error}"))?;
        Ok(VisualDiffOutcome {
            width,
            height,
            mismatched_pixels,
            total_pixels,
            diff_ratio_bps,
            diff_png,
        })
    }
}

fn handle_record_tool(
    mut requests: MessageReader<SimulatorRecordVideoRequest>,
    mut responses: MessageWriter<SimulatorControlResponse>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorDevice, Option<&SimulatorRecordingState>)>,
    mut commands: Commands,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let result = match ViewSelector(active).select(attachments.iter().map(|(e, _, _)| e)) {
            None => Err("no iOS Simulator is attached".to_string()),
            Some(entity) => {
                let (_, device, recording) = attachments.get(entity).unwrap();
                if request.start {
                    if let Some(existing) = recording {
                        Ok(format!("already recording to {}", existing.output_path))
                    } else {
                        let path = request
                            .output
                            .as_deref()
                            .map(PathBuf::from)
                            .unwrap_or_else(|| MediaPathGenerator::temp_file("recording", "mp4"));
                        SimulatorMediaDriver::start_recording(&device.udid, &path).map(|child| {
                            let saved = path.to_string_lossy().into_owned();
                            commands.entity(entity).insert(SimulatorRecordingState {
                                output_path: saved.clone(),
                                handle: Arc::new(Mutex::new(Some(child))),
                            });
                            format!("recording started: {saved}")
                        })
                    }
                } else if let Some(active_rec) = recording {
                    if let Ok(mut guard) = active_rec.handle.lock()
                        && let Some(mut child) = guard.take()
                    {
                        let _ = SimulatorMediaDriver::stop_recording(&mut child);
                    }
                    let saved = active_rec.output_path.clone();
                    commands.entity(entity).remove::<SimulatorRecordingState>();
                    Ok(format!("recording saved: {saved}"))
                } else {
                    Err("no simulator recording is active".to_string())
                }
            }
        };
        responses.write(SimulatorControlResponse {
            request_id: request.request_id,
            result,
        });
    }
}

fn handle_visual_diff_tool(
    mut requests: MessageReader<SimulatorVisualDiffToolRequest>,
    mut responses: MessageWriter<SimulatorControlResponse>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorDevice, &Axe)>,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let baseline = match SimulatorMediaDriver::read_bytes(&PathBuf::from(&request.baseline)) {
            Ok(bytes) => bytes,
            Err(error) => {
                responses.write(SimulatorControlResponse {
                    request_id: request.request_id,
                    result: Err(error),
                });
                continue;
            }
        };
        let current = if let Some(path) = &request.current {
            SimulatorMediaDriver::read_bytes(&PathBuf::from(path))
        } else if let Some(entity) =
            ViewSelector(active).select(attachments.iter().map(|(e, _, _)| e))
        {
            let (_, device, axe) = attachments.get(entity).unwrap();
            let temp = MediaPathGenerator::temp_file("diff-current", "png");
            SimulatorDeviceOps(device).screenshot(axe, &temp)
        } else {
            Err("no iOS Simulator is attached and no current screenshot path provided".to_string())
        };
        let result = current.and_then(|current_bytes| {
            let outcome = PngVisualDiff {
                baseline: &baseline,
                current: &current_bytes,
                channel_threshold: 4,
            }
            .compare()?;
            let diff_path = request
                .diff_output
                .as_deref()
                .map(PathBuf::from)
                .unwrap_or_else(|| MediaPathGenerator::temp_file("diff", "png"));
            SimulatorMediaDriver::write_bytes(&diff_path, &outcome.diff_png)?;
            Ok(format!(
                "diff {:.2}% ({}/{} px, {}x{}) saved to {}",
                f64::from(outcome.diff_ratio_bps) / 100.0,
                outcome.mismatched_pixels,
                outcome.total_pixels,
                outcome.width,
                outcome.height,
                diff_path.display()
            ))
        });
        responses.write(SimulatorControlResponse {
            request_id: request.request_id,
            result,
        });
    }
}

fn handle_console_logs_tool(
    mut requests: MessageReader<SimulatorConsoleLogsToolRequest>,
    mut responses: MessageWriter<SimulatorControlResponse>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorDevice)>,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let result = match ViewSelector(active).select(attachments.iter().map(|(e, _)| e)) {
            Some(entity) => {
                let (_, device) = attachments.get(entity).unwrap();
                SimulatorMediaDriver::read_console_logs(
                    &device.udid,
                    request.seconds,
                    request.filter.as_deref(),
                    request.limit,
                )
                .map(|lines| lines.join("\n"))
            }
            None => Err("no iOS Simulator is attached".to_string()),
        };
        responses.write(SimulatorControlResponse {
            request_id: request.request_id,
            result,
        });
    }
}

fn handle_ui_config_tool(
    mut requests: MessageReader<SimulatorUiConfigToolRequest>,
    mut responses: MessageWriter<SimulatorControlResponse>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    attachments: Query<(Entity, &SimulatorDevice)>,
) {
    let active = active.iter().next();
    for request in requests.read() {
        let result = match ViewSelector(active).select(attachments.iter().map(|(e, _)| e)) {
            Some(entity) => {
                let (_, device) = attachments.get(entity).unwrap();
                let mut applied = Vec::new();
                let mut err = None;
                if let Some(appearance) = &request.appearance {
                    match SimulatorMediaDriver::set_appearance(&device.udid, appearance) {
                        Ok(()) => applied.push(format!("appearance={appearance}")),
                        Err(message) => err = Some(message),
                    }
                }
                if err.is_none()
                    && let Some(content_size) = &request.content_size
                {
                    match SimulatorMediaDriver::set_content_size(&device.udid, content_size) {
                        Ok(()) => applied.push(format!("content_size={content_size}")),
                        Err(message) => err = Some(message),
                    }
                }
                match err {
                    Some(message) => Err(message),
                    None => Ok(applied.join(", ")),
                }
            }
            None => Err("no iOS Simulator is attached".to_string()),
        };
        responses.write(SimulatorControlResponse {
            request_id: request.request_id,
            result,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_png(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(width, height, Rgba(pixel));
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn identical_pngs_report_zero_visual_diff() {
        let baseline = solid_png(4, 4, [24, 32, 48, 255]);
        let current = solid_png(4, 4, [24, 32, 48, 255]);
        let outcome = PngVisualDiff {
            baseline: &baseline,
            current: &current,
            channel_threshold: 4,
        }
        .compare()
        .unwrap();
        assert_eq!(outcome.mismatched_pixels, 0);
        assert_eq!(outcome.total_pixels, 16);
        assert_eq!(outcome.diff_ratio_bps, 0);
        assert!(!outcome.diff_png.is_empty());
    }

    #[test]
    fn differing_pngs_report_exact_ratio_and_crimson_highlights() {
        let baseline = solid_png(2, 2, [20, 20, 20, 255]);
        let mut curr = RgbaImage::from_pixel(2, 2, Rgba([20, 20, 20, 255]));
        curr.put_pixel(1, 0, Rgba([220, 220, 220, 255]));
        let mut current = Vec::new();
        curr.write_to(&mut Cursor::new(&mut current), ImageFormat::Png)
            .unwrap();

        let outcome = PngVisualDiff {
            baseline: &baseline,
            current: &current,
            channel_threshold: 4,
        }
        .compare()
        .unwrap();
        assert_eq!(outcome.mismatched_pixels, 1);
        assert_eq!(outcome.total_pixels, 4);
        assert_eq!(outcome.diff_ratio_bps, 2500);
        let decoded = image::load_from_memory_with_format(&outcome.diff_png, ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!(*decoded.get_pixel(1, 0), Rgba([239, 68, 68, 255]));
    }

    #[test]
    fn dimension_mismatch_returns_error() {
        let baseline = solid_png(4, 4, [0, 0, 0, 255]);
        let current = solid_png(8, 4, [0, 0, 0, 255]);
        let error = PngVisualDiff {
            baseline: &baseline,
            current: &current,
            channel_threshold: 4,
        }
        .compare()
        .err()
        .unwrap();
        assert!(error.contains("dimension mismatch"));
    }
}
