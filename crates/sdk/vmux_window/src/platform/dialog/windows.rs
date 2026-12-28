use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{from_mut, null, null_mut};

use super::win32_codec::{
    Win32AlertPlan, Win32AlertResult, Win32BufferSeed, Win32FileSelection, Win32FilterBuffer,
    Win32OpenFlags, Win32SinglePath, Win32WideString,
};
use super::{NativeAlertDialogOutcome, NativeFileDialogOutcome};
use crate::dialog::model::{
    AlertDialogOutcome, AlertDialogRequest, DialogError, FileDialogOutcome, OpenFileDialogRequest,
    SaveFileDialogRequest,
};

const BIF_RETURNONLYFSDIRS: u32 = 0x0000_0001;
const BIF_EDITBOX: u32 = 0x0000_0010;
const BIF_NEWDIALOGSTYLE: u32 = 0x0000_0040;
const COINIT_APARTMENTTHREADED: u32 = 0x0000_0002;
const COINIT_DISABLE_OLE1DDE: u32 = 0x0000_0004;
const UOI_FLAGS: i32 = 1;
const WSF_VISIBLE: u32 = 0x0000_0001;

#[repr(C)]
struct UserObjectFlags {
    f_inherit: i32,
    f_reserved: i32,
    dw_flags: u32,
}

#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: *mut c_void,
    h_instance: *mut c_void,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[repr(C)]
struct BrowseInfoW {
    hwnd_owner: *mut c_void,
    pidl_root: *const c_void,
    psz_display_name: *mut u16,
    lpsz_title: *const u16,
    ul_flags: u32,
    lpfn: *const c_void,
    l_param: isize,
    i_image: i32,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
    fn GetSaveFileNameW(lpofn: *mut OpenFileNameW) -> i32;
    fn CommDlgExtendedError() -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(
        hwnd: *mut c_void,
        lp_text: *const u16,
        lp_caption: *const u16,
        u_type: u32,
    ) -> i32;
    fn GetProcessWindowStation() -> *mut c_void;
    fn GetUserObjectInformationW(
        h_obj: *mut c_void,
        n_index: i32,
        pv_info: *mut c_void,
        n_length: u32,
        lpn_length_needed: *mut u32,
    ) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHBrowseForFolderW(lpbi: *mut BrowseInfoW) -> *mut c_void;
    fn SHGetPathFromIDListW(pidl: *const c_void, psz_path: *mut u16) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
    fn CoUninitialize();
    fn CoTaskMemFree(pv: *mut c_void);
}

#[derive(Clone, Copy)]
struct Win32DesktopSession {
    interactive: bool,
}

impl Default for Win32DesktopSession {
    fn default() -> Self {
        let station = unsafe { GetProcessWindowStation() };
        if station.is_null() {
            return Self { interactive: true };
        }
        let mut flags = UserObjectFlags {
            f_inherit: 0,
            f_reserved: 0,
            dw_flags: 0,
        };
        let mut needed = 0u32;
        let ok = unsafe {
            GetUserObjectInformationW(
                station,
                UOI_FLAGS,
                from_mut(&mut flags).cast::<c_void>(),
                size_of::<UserObjectFlags>() as u32,
                &mut needed,
            )
        };
        let interactive = ok == 0 || (flags.dw_flags & WSF_VISIBLE) != 0;
        Self { interactive }
    }
}

struct Win32DirectoryDialog(FileDialogOutcome);

impl From<&OpenFileDialogRequest> for Win32DirectoryDialog {
    fn from(request: &OpenFileDialogRequest) -> Self {
        let hr = unsafe {
            CoInitializeEx(
                null_mut(),
                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
            )
        };
        let mut display_name = vec![0u16; 260];
        let title_wide = request.title.as_deref().map(Win32WideString::from);
        let mut browse = BrowseInfoW {
            hwnd_owner: null_mut(),
            pidl_root: null(),
            psz_display_name: display_name.as_mut_ptr(),
            lpsz_title: title_wide.as_ref().map_or(null(), |wide| wide.0.as_ptr()),
            ul_flags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
            lpfn: null(),
            l_param: 0,
            i_image: 0,
        };
        let pidl = unsafe { SHBrowseForFolderW(&mut browse) };
        let outcome = if pidl.is_null() {
            FileDialogOutcome {
                paths: Vec::new(),
                cancelled: true,
                error: None,
            }
        } else {
            let mut path_buf = vec![0u16; 32768];
            let ok = unsafe { SHGetPathFromIDListW(pidl.cast_const(), path_buf.as_mut_ptr()) };
            unsafe { CoTaskMemFree(pidl) };
            if ok == 0 {
                FileDialogOutcome {
                    paths: Vec::new(),
                    cancelled: false,
                    error: Some(DialogError::PlatformFailed {
                        operation: "SHGetPathFromIDListW".to_string(),
                        message: "failed to resolve directory".to_string(),
                    }),
                }
            } else {
                FileDialogOutcome {
                    paths: Win32SinglePath::from(path_buf.as_slice())
                        .0
                        .into_iter()
                        .collect(),
                    cancelled: false,
                    error: None,
                }
            }
        };
        if hr >= 0 {
            unsafe { CoUninitialize() };
        }
        Self(outcome)
    }
}

impl From<&OpenFileDialogRequest> for NativeFileDialogOutcome {
    fn from(request: &OpenFileDialogRequest) -> Self {
        if !Win32DesktopSession::default().interactive {
            return Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::NoGraphicalSession {
                    details: "Windows desktop session is not interactive".to_string(),
                }),
            });
        }
        if request.pick_directories {
            return Self(Win32DirectoryDialog::from(request).0);
        }

        let mut file_buf = vec![0u16; 65536];
        let filter_buf = Win32FilterBuffer::from(request.filters.as_slice());
        let title_buf = request.title.as_deref().map(Win32WideString::from);
        let dir_buf = request.directory.as_deref().map(Win32WideString::from);
        let mut ofn = OpenFileNameW {
            l_struct_size: size_of::<OpenFileNameW>() as u32,
            hwnd_owner: null_mut(),
            h_instance: null_mut(),
            lpstr_filter: if filter_buf.0.is_empty() {
                null()
            } else {
                filter_buf.0.as_ptr()
            },
            lpstr_custom_filter: null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: if filter_buf.0.is_empty() { 0 } else { 1 },
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: dir_buf.as_ref().map_or(null(), |wide| wide.0.as_ptr()),
            lpstr_title: title_buf.as_ref().map_or(null(), |wide| wide.0.as_ptr()),
            flags: Win32OpenFlags::from(request).0,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: null(),
            l_cust_data: 0,
            lpfn_hook: null(),
            lp_template_name: null(),
            pv_reserved: null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };
        let ok = unsafe { GetOpenFileNameW(&mut ofn) };
        if ok != 0 {
            return Self(FileDialogOutcome {
                paths: Win32FileSelection::from(file_buf.as_slice()).0,
                cancelled: false,
                error: None,
            });
        }
        let err = unsafe { CommDlgExtendedError() };
        if err == 0 {
            Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: true,
                error: None,
            })
        } else {
            Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::PlatformFailed {
                    operation: "GetOpenFileNameW".to_string(),
                    message: format!("failed with code 0x{err:04X}"),
                }),
            })
        }
    }
}

impl From<&SaveFileDialogRequest> for NativeFileDialogOutcome {
    fn from(request: &SaveFileDialogRequest) -> Self {
        if !Win32DesktopSession::default().interactive {
            return Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::NoGraphicalSession {
                    details: "Windows desktop session is not interactive".to_string(),
                }),
            });
        }

        let mut file_buf = Win32BufferSeed::from((request.default_name.as_deref(), 4096)).0;
        let filter_buf = Win32FilterBuffer::from(request.filters.as_slice());
        let title_buf = request.title.as_deref().map(Win32WideString::from);
        let dir_buf = request.directory.as_deref().map(Win32WideString::from);
        let def_ext = request
            .filters
            .first()
            .and_then(|filter| filter.extensions.first())
            .map(|ext| Win32WideString::from(ext.as_str()));
        let mut ofn = OpenFileNameW {
            l_struct_size: size_of::<OpenFileNameW>() as u32,
            hwnd_owner: null_mut(),
            h_instance: null_mut(),
            lpstr_filter: if filter_buf.0.is_empty() {
                null()
            } else {
                filter_buf.0.as_ptr()
            },
            lpstr_custom_filter: null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: if filter_buf.0.is_empty() { 0 } else { 1 },
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: dir_buf.as_ref().map_or(null(), |wide| wide.0.as_ptr()),
            lpstr_title: title_buf.as_ref().map_or(null(), |wide| wide.0.as_ptr()),
            flags: Win32OpenFlags::from(request).0,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: def_ext.as_ref().map_or(null(), |wide| wide.0.as_ptr()),
            l_cust_data: 0,
            lpfn_hook: null(),
            lp_template_name: null(),
            pv_reserved: null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };
        let ok = unsafe { GetSaveFileNameW(&mut ofn) };
        if ok != 0 {
            return Self(FileDialogOutcome {
                paths: Win32FileSelection::from(file_buf.as_slice()).0,
                cancelled: false,
                error: None,
            });
        }
        let err = unsafe { CommDlgExtendedError() };
        if err == 0 {
            Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: true,
                error: None,
            })
        } else {
            Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::PlatformFailed {
                    operation: "GetSaveFileNameW".to_string(),
                    message: format!("failed with code 0x{err:04X}"),
                }),
            })
        }
    }
}

impl From<&AlertDialogRequest> for NativeAlertDialogOutcome {
    fn from(request: &AlertDialogRequest) -> Self {
        if !Win32DesktopSession::default().interactive {
            return Self(AlertDialogOutcome {
                button_index: None,
                cancelled: false,
                error: Some(DialogError::NoGraphicalSession {
                    details: "Windows desktop session is not interactive".to_string(),
                }),
            });
        }

        let plan = Win32AlertPlan::from(request);
        let caption_text = if request.title.is_empty() {
            "Vmux"
        } else {
            request.title.as_str()
        };
        let body_text = if request.message.is_empty() {
            request.title.as_str()
        } else {
            request.message.as_str()
        };
        let caption = Win32WideString::from(caption_text);
        let body = Win32WideString::from(body_text);
        let response =
            unsafe { MessageBoxW(null_mut(), body.0.as_ptr(), caption.0.as_ptr(), plan.flags) };
        Self(Win32AlertResult::from((&plan, response)).0)
    }
}
