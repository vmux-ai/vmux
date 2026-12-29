use std::ptr;

use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PixelBufferLayout {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) stride: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ValidatedPixelBuffer {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) row_bytes: usize,
    pub(super) total_bytes: usize,
}

impl TryFrom<PixelBufferLayout> for ValidatedPixelBuffer {
    type Error = ();

    fn try_from(layout: PixelBufferLayout) -> Result<Self, Self::Error> {
        if layout.width == 0 || layout.height == 0 {
            return Err(());
        }
        let width = u32::try_from(layout.width).map_err(|_| ())?;
        let height = u32::try_from(layout.height).map_err(|_| ())?;
        let row_bytes = layout.width.checked_mul(4).ok_or(())?;
        if layout.stride < row_bytes {
            return Err(());
        }
        let total_bytes = row_bytes.checked_mul(layout.height).ok_or(())?;
        let source_bytes = layout.stride.checked_mul(layout.height).ok_or(())?;
        if total_bytes > isize::MAX as usize || source_bytes > isize::MAX as usize {
            return Err(());
        }
        Ok(Self {
            width,
            height,
            row_bytes,
            total_bytes,
        })
    }
}

pub(super) struct BgraPixelBuffer {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) bytes: Vec<u8>,
}

impl TryFrom<&CVPixelBuffer> for BgraPixelBuffer {
    type Error = ();

    fn try_from(pixel_buffer: &CVPixelBuffer) -> Result<Self, Self::Error> {
        unsafe {
            if CVPixelBufferLockBaseAddress(pixel_buffer, CVPixelBufferLockFlags::ReadOnly) != 0 {
                return Err(());
            }
            let layout = PixelBufferLayout {
                width: CVPixelBufferGetWidth(pixel_buffer),
                height: CVPixelBufferGetHeight(pixel_buffer),
                stride: CVPixelBufferGetBytesPerRow(pixel_buffer),
            };
            let base = CVPixelBufferGetBaseAddress(pixel_buffer) as *const u8;
            let copied = if base.is_null() {
                Err(())
            } else {
                ValidatedPixelBuffer::try_from(layout).map(|valid| {
                    let mut bytes = vec![0u8; valid.total_bytes];
                    for row in 0..valid.height as usize {
                        let src = base.add(row * layout.stride);
                        let dst = bytes.as_mut_ptr().add(row * valid.row_bytes);
                        ptr::copy_nonoverlapping(src, dst, valid.row_bytes);
                    }
                    Self {
                        width: valid.width,
                        height: valid.height,
                        bytes,
                    }
                })
            };
            CVPixelBufferUnlockBaseAddress(pixel_buffer, CVPixelBufferLockFlags::ReadOnly);
            copied
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_buffer_layout_rejects_short_stride_zero_dimensions_and_overflow() {
        assert_eq!(
            ValidatedPixelBuffer::try_from(PixelBufferLayout {
                width: 64,
                height: 32,
                stride: 256,
            }),
            Ok(ValidatedPixelBuffer {
                width: 64,
                height: 32,
                row_bytes: 256,
                total_bytes: 8192,
            })
        );
        assert_eq!(
            ValidatedPixelBuffer::try_from(PixelBufferLayout {
                width: 64,
                height: 32,
                stride: 320,
            }),
            Ok(ValidatedPixelBuffer {
                width: 64,
                height: 32,
                row_bytes: 256,
                total_bytes: 8192,
            })
        );
        assert_eq!(
            ValidatedPixelBuffer::try_from(PixelBufferLayout {
                width: 64,
                height: 32,
                stride: 255,
            }),
            Err(())
        );
        assert_eq!(
            ValidatedPixelBuffer::try_from(PixelBufferLayout {
                width: 0,
                height: 32,
                stride: 256,
            }),
            Err(())
        );
        assert_eq!(
            ValidatedPixelBuffer::try_from(PixelBufferLayout {
                width: 64,
                height: 0,
                stride: 256,
            }),
            Err(())
        );
        assert_eq!(
            ValidatedPixelBuffer::try_from(PixelBufferLayout {
                width: usize::MAX / 2,
                height: 2,
                stride: usize::MAX,
            }),
            Err(())
        );
        assert_eq!(
            ValidatedPixelBuffer::try_from(PixelBufferLayout {
                width: u32::MAX as usize,
                height: u32::MAX as usize,
                stride: (u32::MAX as usize) * 4,
            }),
            Err(())
        );
    }
}
