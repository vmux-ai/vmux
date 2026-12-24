use serde::{Deserialize, Serialize};

use crate::backend::DisplaySnapshot;
use crate::components::{
    DisplayBounds, DisplayId, DisplayName, DisplayRefreshRate, DisplayScaleFactor, DisplayWorkArea,
};

pub(crate) const WIN32_STANDARD_DPI: f32 = 96.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32Rect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

impl From<Win32Rect> for DisplayBounds {
    fn from(rect: Win32Rect) -> Self {
        let width = (i64::from(rect.right) - i64::from(rect.left)).clamp(0, i64::from(u32::MAX));
        let height = (i64::from(rect.bottom) - i64::from(rect.top)).clamp(0, i64::from(u32::MAX));
        Self {
            x: rect.left,
            y: rect.top,
            width: width as u32,
            height: height as u32,
        }
    }
}

impl From<Win32Rect> for DisplayWorkArea {
    fn from(rect: Win32Rect) -> Self {
        let width = (i64::from(rect.right) - i64::from(rect.left)).clamp(0, i64::from(u32::MAX));
        let height = (i64::from(rect.bottom) - i64::from(rect.top)).clamp(0, i64::from(u32::MAX));
        Self {
            x: rect.left,
            y: rect.top,
            width: width as u32,
            height: height as u32,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32Dpi(pub(crate) Option<u32>);

impl From<Win32Dpi> for DisplayScaleFactor {
    fn from(dpi: Win32Dpi) -> Self {
        let Some(raw) = dpi.0 else {
            return Self(1.0);
        };
        if raw == 0 {
            return Self(1.0);
        }
        let ratio = (raw as f32) / WIN32_STANDARD_DPI;
        if ratio.is_finite() && ratio > 0.0 {
            Self(ratio)
        } else {
            Self(1.0)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32DeviceName(pub(crate) String);

impl From<&[u16]> for Win32DeviceName {
    fn from(units: &[u16]) -> Self {
        let len = units
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(units.len());
        Self(String::from_utf16_lossy(&units[..len]).trim().to_string())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32DisplayRecord {
    pub(crate) device_name: String,
    pub(crate) monitor_rect: Win32Rect,
    pub(crate) work_rect: Win32Rect,
    pub(crate) dpi_x: Option<u32>,
    pub(crate) refresh_hz: Option<u32>,
    pub(crate) is_primary: bool,
    pub(crate) fallback_index: usize,
}

impl From<Win32DisplayRecord> for DisplaySnapshot {
    fn from(record: Win32DisplayRecord) -> Self {
        let trimmed = record.device_name.trim();
        let id = if trimmed.is_empty() {
            DisplayId(format!("win32:monitor-{}", record.fallback_index))
        } else {
            DisplayId(format!("win32:{trimmed}"))
        };
        let friendly = trimmed
            .strip_prefix("\\\\.\\")
            .filter(|name| !name.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                if trimmed.is_empty() {
                    format!("Display {}", record.fallback_index + 1)
                } else {
                    trimmed.to_string()
                }
            });
        let refresh = record.refresh_hz.filter(|&hz| hz > 1).map(|hz| hz as f32);
        Self {
            id,
            name: DisplayName(friendly),
            bounds: DisplayBounds::from(record.monitor_rect),
            work_area: DisplayWorkArea::from(record.work_rect),
            scale_factor: DisplayScaleFactor::from(Win32Dpi(record.dpi_x)),
            refresh_rate: DisplayRefreshRate(refresh),
            is_primary: record.is_primary,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_win32_primary_and_negative_coordinate_monitors() {
        let primary = DisplaySnapshot::from(Win32DisplayRecord {
            device_name: "\\\\.\\DISPLAY1".to_string(),
            monitor_rect: Win32Rect {
                left: 0,
                top: 0,
                right: 2560,
                bottom: 1440,
            },
            work_rect: Win32Rect {
                left: 0,
                top: 0,
                right: 2560,
                bottom: 1392,
            },
            dpi_x: Some(144),
            refresh_hz: Some(144),
            is_primary: true,
            fallback_index: 0,
        });
        assert_eq!(primary.id, DisplayId("win32:\\\\.\\DISPLAY1".to_string()));
        assert_eq!(primary.name, DisplayName("DISPLAY1".to_string()));
        assert_eq!(
            primary.bounds,
            DisplayBounds {
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
            }
        );
        assert_eq!(
            primary.work_area,
            DisplayWorkArea {
                x: 0,
                y: 0,
                width: 2560,
                height: 1392,
            }
        );
        assert_eq!(primary.scale_factor, DisplayScaleFactor(1.5));
        assert_eq!(primary.refresh_rate, DisplayRefreshRate(Some(144.0)));
        assert!(primary.is_primary);

        let left = DisplaySnapshot::from(Win32DisplayRecord {
            device_name: String::new(),
            monitor_rect: Win32Rect {
                left: -1920,
                top: -200,
                right: 0,
                bottom: 880,
            },
            work_rect: Win32Rect {
                left: -1920,
                top: -200,
                right: 0,
                bottom: 840,
            },
            dpi_x: Some(0),
            refresh_hz: Some(1),
            is_primary: false,
            fallback_index: 1,
        });
        assert_eq!(left.id, DisplayId("win32:monitor-1".to_string()));
        assert_eq!(left.name, DisplayName("Display 2".to_string()));
        assert_eq!(
            left.bounds,
            DisplayBounds {
                x: -1920,
                y: -200,
                width: 1920,
                height: 1080,
            }
        );
        assert_eq!(left.scale_factor, DisplayScaleFactor(1.0));
        assert_eq!(left.refresh_rate, DisplayRefreshRate(None));
    }

    #[test]
    fn decodes_utf16_device_name_buffer() {
        let mut raw = [0u16; 32];
        let encoded: Vec<u16> = "\\\\.\\DISPLAY2".encode_utf16().collect();
        raw[..encoded.len()].copy_from_slice(&encoded);
        assert_eq!(Win32DeviceName::from(raw.as_slice()).0, "\\\\.\\DISPLAY2");
    }
}
