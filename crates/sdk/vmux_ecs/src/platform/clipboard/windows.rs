#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use std::mem;
#[cfg(target_os = "windows")]
use std::ptr;
#[cfg(target_os = "windows")]
use std::slice;
use std::str;
#[cfg(target_os = "windows")]
use std::thread;
#[cfg(target_os = "windows")]
use std::time::Duration;

#[cfg(target_os = "windows")]
use tracing::warn;

#[cfg(target_os = "windows")]
use super::{
    ClipboardHasImage, ClipboardHtmlRead, ClipboardHtmlWrite, ClipboardImageFilePath,
    ClipboardImagePng, ClipboardQuery, ClipboardTextRead, ClipboardTextWrite,
};

#[cfg(target_os = "windows")]
const CF_UNICODETEXT: u32 = 13;
#[cfg(target_os = "windows")]
const GMEM_MOVEABLE: u32 = 0x0002;
#[cfg(target_os = "windows")]
const HWND_MESSAGE: *mut c_void = -3isize as *mut c_void;
#[cfg(target_os = "windows")]
const STATIC_CLASS_UTF16: [u16; 7] = [
    b'S' as u16,
    b'T' as u16,
    b'A' as u16,
    b'T' as u16,
    b'I' as u16,
    b'C' as u16,
    0,
];
#[cfg(target_os = "windows")]
const EMPTY_UTF16: [u16; 1] = [0];
#[cfg(target_os = "windows")]
const OPEN_CLIPBOARD_RETRIES: usize = 5;
#[cfg(target_os = "windows")]
const OPEN_CLIPBOARD_RETRY_DELAY_MS: u64 = 5;

const CF_HTML_PREFIX: &str = "<html><body>\r\n<!--StartFragment-->";
const CF_HTML_SUFFIX: &str = "<!--EndFragment-->\r\n</body></html>";
const CF_HTML_HEADER_LEN: usize = 105;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WideText(pub(super) Vec<u16>);

impl From<&str> for WideText {
    fn from(text: &str) -> Self {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        units.push(0);
        Self(units)
    }
}

impl From<&[u16]> for WideText {
    fn from(units: &[u16]) -> Self {
        let end = units
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(units.len());
        let mut out = units[..end].to_vec();
        out.push(0);
        Self(out)
    }
}

impl From<&[u8]> for WideText {
    fn from(bytes: &[u8]) -> Self {
        let mut units = Vec::with_capacity(bytes.len() / 2 + 1);
        for chunk in bytes.chunks_exact(2) {
            let unit = u16::from_le_bytes([chunk[0], chunk[1]]);
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        units.push(0);
        Self(units)
    }
}

impl From<&WideText> for String {
    fn from(wide: &WideText) -> Self {
        let end = wide
            .0
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(wide.0.len());
        String::from_utf16_lossy(&wide.0[..end])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WideBytes(pub(super) Vec<u8>);

impl From<&WideText> for WideBytes {
    fn from(wide: &WideText) -> Self {
        let mut bytes = Vec::with_capacity(wide.0.len() * 2);
        for &unit in &wide.0 {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        Self(bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CfHtml(pub(super) Vec<u8>);

impl From<&str> for CfHtml {
    fn from(fragment: &str) -> Self {
        let start_html = CF_HTML_HEADER_LEN;
        let start_fragment = start_html + CF_HTML_PREFIX.len();
        let end_fragment = start_fragment + fragment.len();
        let end_html = end_fragment + CF_HTML_SUFFIX.len();
        let header = format!(
            "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
        );
        debug_assert_eq!(header.len(), CF_HTML_HEADER_LEN);
        let mut bytes = Vec::with_capacity(end_html + 1);
        bytes.extend_from_slice(header.as_bytes());
        bytes.extend_from_slice(CF_HTML_PREFIX.as_bytes());
        bytes.extend_from_slice(fragment.as_bytes());
        bytes.extend_from_slice(CF_HTML_SUFFIX.as_bytes());
        bytes.push(0);
        Self(bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HtmlFragment(pub(super) String);

impl TryFrom<&[u8]> for HtmlFragment {
    type Error = ();

    fn try_from(raw: &[u8]) -> Result<Self, Self::Error> {
        let trimmed_len = raw.iter().position(|&byte| byte == 0).unwrap_or(raw.len());
        let payload = &raw[..trimmed_len];
        let text = str::from_utf8(payload).map_err(|_| ())?;
        let mut start_fragment: Option<usize> = None;
        let mut end_fragment: Option<usize> = None;
        let mut start_html: Option<usize> = None;
        let mut end_html: Option<usize> = None;
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(value) = trimmed.strip_prefix("StartFragment:") {
                start_fragment = value.trim().parse().ok();
            } else if let Some(value) = trimmed.strip_prefix("EndFragment:") {
                end_fragment = value.trim().parse().ok();
            } else if let Some(value) = trimmed.strip_prefix("StartHTML:") {
                start_html = value.trim().parse().ok();
            } else if let Some(value) = trimmed.strip_prefix("EndHTML:") {
                end_html = value.trim().parse().ok();
            } else if trimmed.starts_with('<') {
                break;
            }
        }
        let range = match (start_fragment, end_fragment) {
            (Some(start), Some(end)) if start <= end && end <= payload.len() => Some((start, end)),
            _ => match (start_html, end_html) {
                (Some(start), Some(end)) if start <= end && end <= payload.len() => {
                    Some((start, end))
                }
                _ => None,
            },
        };
        if let Some((start, end)) = range {
            let fragment = str::from_utf8(&payload[start..end]).map_err(|_| ())?;
            return Ok(Self(fragment.to_owned()));
        }
        if let Some((_, after_start)) = text.split_once("<!--StartFragment-->")
            && let Some((fragment, _)) = after_start.split_once("<!--EndFragment-->")
        {
            return Ok(Self(fragment.to_owned()));
        }
        Err(())
    }
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: *mut c_void,
        menu: *mut c_void,
        instance: *mut c_void,
        param: *mut c_void,
    ) -> *mut c_void;
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
    fn GetActiveWindow() -> *mut c_void;
    fn GetDesktopWindow() -> *mut c_void;
    fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(format: u32) -> *mut c_void;
    fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn RegisterClipboardFormatW(format_name: *const u16) -> u32;
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
    fn GlobalFree(mem: *mut c_void) -> *mut c_void;
    fn GlobalLock(mem: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(mem: *mut c_void) -> i32;
    fn GlobalSize(mem: *mut c_void) -> usize;
}

#[cfg(target_os = "windows")]
struct OwnerWindowGuard {
    hwnd: *mut c_void,
}

#[cfg(target_os = "windows")]
impl Drop for OwnerWindowGuard {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

#[cfg(target_os = "windows")]
struct ClipboardGuard;

#[cfg(target_os = "windows")]
impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

#[cfg(target_os = "windows")]
struct GlobalAllocGuard {
    handle: *mut c_void,
}

#[cfg(target_os = "windows")]
impl Drop for GlobalAllocGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                let _ = GlobalFree(self.handle);
            }
        }
    }
}

#[cfg(target_os = "windows")]
struct GlobalLockGuard {
    handle: *mut c_void,
    ptr: *mut c_void,
}

#[cfg(target_os = "windows")]
impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                let _ = GlobalUnlock(self.handle);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn create_owner_window() -> (OwnerWindowGuard, *mut c_void) {
    let created = unsafe {
        CreateWindowExW(
            0,
            STATIC_CLASS_UTF16.as_ptr(),
            EMPTY_UTF16.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    let owner = if !created.is_null() {
        created
    } else {
        let active = unsafe { GetActiveWindow() };
        if !active.is_null() {
            active
        } else {
            unsafe { GetDesktopWindow() }
        }
    };
    (OwnerWindowGuard { hwnd: created }, owner)
}

#[cfg(target_os = "windows")]
fn allocate_global_bytes(bytes: &[u8]) -> Option<GlobalAllocGuard> {
    if bytes.is_empty() {
        return None;
    }
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
    if handle.is_null() {
        warn!("Win32 GlobalAlloc failed");
        return None;
    }
    let alloc = GlobalAllocGuard { handle };
    {
        let locked_ptr = unsafe { GlobalLock(alloc.handle) };
        if locked_ptr.is_null() {
            warn!("Win32 GlobalLock failed");
            return None;
        }
        let lock = GlobalLockGuard {
            handle: alloc.handle,
            ptr: locked_ptr,
        };
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), lock.ptr.cast::<u8>(), bytes.len());
        }
    }
    Some(alloc)
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy)]
struct ClipboardFormat {
    id: u32,
}

#[cfg(target_os = "windows")]
impl TryFrom<&str> for ClipboardFormat {
    type Error = ();

    fn try_from(name: &str) -> Result<Self, Self::Error> {
        let wide = WideText::from(name);
        let id = unsafe { RegisterClipboardFormatW(wide.0.as_ptr()) };
        if id != 0 { Ok(Self { id }) } else { Err(()) }
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<*mut c_void> for ClipboardGuard {
    type Error = ();

    fn try_from(owner: *mut c_void) -> Result<Self, Self::Error> {
        for attempt in 0..OPEN_CLIPBOARD_RETRIES {
            if unsafe { OpenClipboard(owner) } != 0 {
                return Ok(Self);
            }
            if attempt + 1 < OPEN_CLIPBOARD_RETRIES {
                thread::sleep(Duration::from_millis(OPEN_CLIPBOARD_RETRY_DELAY_MS));
            }
        }
        warn!("Win32 OpenClipboard failed after retries");
        Err(())
    }
}

#[cfg(target_os = "windows")]
impl From<(ClipboardFormat, &[u8])> for ClipboardTextWrite {
    fn from((format, bytes): (ClipboardFormat, &[u8])) -> Self {
        let Some(alloc) = allocate_global_bytes(bytes) else {
            return Self(false);
        };
        let (_owner_window, owner) = create_owner_window();
        let Ok(_clipboard) = ClipboardGuard::try_from(owner) else {
            return Self(false);
        };
        if unsafe { EmptyClipboard() } == 0 {
            warn!("Win32 EmptyClipboard failed");
            return Self(false);
        }
        let result = unsafe { SetClipboardData(format.id, alloc.handle) };
        if result.is_null() {
            warn!("Win32 SetClipboardData failed");
            return Self(false);
        }
        mem::forget(alloc);
        Self(true)
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<ClipboardFormat> for Vec<u8> {
    type Error = ();

    fn try_from(format: ClipboardFormat) -> Result<Self, Self::Error> {
        let _clipboard = ClipboardGuard::try_from(ptr::null_mut())?;
        let handle = unsafe { GetClipboardData(format.id) };
        if handle.is_null() {
            return Err(());
        }
        let size = unsafe { GlobalSize(handle) };
        if size == 0 {
            return Err(());
        }
        let locked_ptr = unsafe { GlobalLock(handle) };
        if locked_ptr.is_null() {
            return Err(());
        }
        let lock = GlobalLockGuard {
            handle,
            ptr: locked_ptr,
        };
        let bytes = unsafe { slice::from_raw_parts(lock.ptr.cast::<u8>(), size) };
        Ok(bytes.to_vec())
    }
}

#[cfg(target_os = "windows")]
impl From<&str> for ClipboardTextWrite {
    fn from(text: &str) -> Self {
        let wide = WideText::from(text);
        let bytes = WideBytes::from(&wide);
        Self::from((ClipboardFormat { id: CF_UNICODETEXT }, bytes.0.as_slice()))
    }
}

#[cfg(target_os = "windows")]
impl From<ClipboardQuery> for ClipboardTextRead {
    fn from(_: ClipboardQuery) -> Self {
        let text = Vec::<u8>::try_from(ClipboardFormat { id: CF_UNICODETEXT })
            .ok()
            .map(|bytes| {
                let wide = WideText::from(bytes.as_slice());
                String::from(&wide)
            });
        Self(text)
    }
}

#[cfg(target_os = "windows")]
impl From<&str> for ClipboardHtmlWrite {
    fn from(html: &str) -> Self {
        let Ok(format) = ClipboardFormat::try_from("HTML Format") else {
            return Self(false);
        };
        let payload = CfHtml::from(html);
        Self(ClipboardTextWrite::from((format, payload.0.as_slice())).0)
    }
}

#[cfg(target_os = "windows")]
impl From<ClipboardQuery> for ClipboardHtmlRead {
    fn from(_: ClipboardQuery) -> Self {
        let html = ClipboardFormat::try_from("HTML Format")
            .ok()
            .and_then(|format| Vec::<u8>::try_from(format).ok())
            .and_then(|bytes| HtmlFragment::try_from(bytes.as_slice()).ok())
            .map(|fragment| fragment.0);
        Self(html)
    }
}

#[cfg(target_os = "windows")]
impl From<ClipboardQuery> for ClipboardHasImage {
    fn from(_: ClipboardQuery) -> Self {
        Self(
            ClipboardFormat::try_from("PNG")
                .is_ok_and(|format| unsafe { IsClipboardFormatAvailable(format.id) != 0 }),
        )
    }
}

#[cfg(target_os = "windows")]
impl From<ClipboardQuery> for ClipboardImagePng {
    fn from(_: ClipboardQuery) -> Self {
        let bytes = ClipboardFormat::try_from("PNG")
            .ok()
            .and_then(|format| Vec::<u8>::try_from(format).ok())
            .filter(|bytes| !bytes.is_empty());
        Self(bytes)
    }
}

#[cfg(target_os = "windows")]
impl From<ClipboardQuery> for ClipboardImageFilePath {
    fn from(_: ClipboardQuery) -> Self {
        Self(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_round_trip_preserves_ascii_unicode_and_surrogate_pairs() {
        let samples = [
            "",
            "hello vmux",
            "line1\r\nline2",
            "caf\u{00e9} \u{2603} \u{65e5}\u{672c}\u{8a9e}",
            "rocket \u{1f680} family \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        ];
        for sample in samples {
            let wide = WideText::from(sample);
            assert_eq!(wide.0.last(), Some(&0));
            assert_eq!(String::from(&wide), sample);

            let bytes = WideBytes::from(&wide);
            assert_eq!(bytes.0.len(), wide.0.len() * 2);
            let from_bytes = WideText::from(bytes.0.as_slice());
            assert_eq!(from_bytes, wide);
            assert_eq!(String::from(&from_bytes), sample);

            let from_slice = WideText::from(wide.0.as_slice());
            assert_eq!(from_slice, wide);
        }
    }

    #[test]
    fn utf16_decoder_stops_at_embedded_nul_and_handles_trailing_garbage() {
        let mut raw = WideBytes::from(&WideText::from("first")).0;
        raw.extend_from_slice(&WideBytes::from(&WideText::from("ignored")).0);
        raw.push(0xFF);
        let wide = WideText::from(raw.as_slice());
        assert_eq!(String::from(&wide), "first");

        let slice_with_nul = [b'o' as u16, b'k' as u16, 0, b'x' as u16];
        let from_slice = WideText::from(slice_with_nul.as_slice());
        assert_eq!(String::from(&from_slice), "ok");
    }

    #[test]
    fn cf_html_round_trip_frames_utf8_and_emoji_with_exact_byte_offsets() {
        let fragment = "<p>Hello <b>caf\u{00e9} \u{1f680}</b></p>";
        let framed = CfHtml::from(fragment);
        assert_eq!(framed.0.last(), Some(&0));
        let header_text = str::from_utf8(&framed.0[..framed.0.len() - 1]).unwrap();
        assert!(header_text.starts_with("Version:0.9\r\nStartHTML:0000000105\r\n"));
        assert!(header_text.contains("<!--StartFragment-->"));
        assert!(header_text.contains("<!--EndFragment-->"));

        let decoded = HtmlFragment::try_from(framed.0.as_slice()).unwrap();
        assert_eq!(decoded.0, fragment);
    }

    #[test]
    fn cf_html_parser_falls_back_to_markers_and_rejects_malformed_payloads() {
        let marker_only =
            b"<html><body><!--StartFragment--><span>hi</span><!--EndFragment--></body></html>\0";
        assert_eq!(
            HtmlFragment::try_from(marker_only.as_slice()),
            Ok(HtmlFragment("<span>hi</span>".to_owned()))
        );

        let html_offsets_only =
            b"Version:0.9\r\nStartHTML:0000000055\r\nEndHTML:0000000067\r\n<b>hello</b>";
        assert_eq!(
            HtmlFragment::try_from(html_offsets_only.as_slice()),
            Ok(HtmlFragment("<b>hello</b>".to_owned()))
        );

        assert!(
            HtmlFragment::try_from(
                b"Version:0.9\r\nStartFragment:999\r\nEndFragment:10\r\n".as_slice()
            )
            .is_err()
        );
        assert!(HtmlFragment::try_from([0xFF, 0xFE].as_slice()).is_err());
    }
}
