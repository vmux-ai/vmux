#[cfg(target_arch = "aarch64")]
use std::ffi::CString;
use std::io;
#[cfg(target_arch = "aarch64")]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(target_arch = "aarch64")]
use std::ptr;
#[cfg(target_arch = "aarch64")]
use std::slice;

#[cfg(target_arch = "aarch64")]
use libloading::{Library, Symbol};
#[cfg(target_arch = "aarch64")]
use vmux_path::AtomicPublication;

use super::{MachineCommand, NativeBackendSupport, NativeVmRun};
use crate::Settings;
#[cfg(target_arch = "aarch64")]
use crate::SettingsPaths;
#[cfg(target_arch = "aarch64")]
use crate::process::{Lease, ParentWatch};

struct SeatbeltProfile {
    helper: PathBuf,
    directory: PathBuf,
    shared_directory: PathBuf,
}

impl From<(&Path, &Settings)> for SeatbeltProfile {
    fn from((helper, settings): (&Path, &Settings)) -> Self {
        Self {
            helper: helper.to_path_buf(),
            directory: settings.directory.clone(),
            shared_directory: settings.shared_directory.clone(),
        }
    }
}

impl TryFrom<&SeatbeltProfile> for String {
    type Error = io::Error;

    fn try_from(profile: &SeatbeltProfile) -> io::Result<Self> {
        let key_path = profile.directory.join("ssh-key");
        let paths = [
            profile.directory.as_path(),
            profile.shared_directory.as_path(),
            profile.helper.as_path(),
            key_path.as_path(),
        ];
        let mut literals = Vec::with_capacity(paths.len());
        for path in paths {
            let text = path.to_str().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "sandbox path must be UTF-8")
            })?;
            if text.chars().any(char::is_control) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "sandbox path must not contain control characters",
                ));
            }
            let mut out = String::with_capacity(text.len() + 2);
            out.push('"');
            for ch in text.chars() {
                if matches!(ch, '\\' | '"') {
                    out.push('\\');
                }
                out.push(ch);
            }
            out.push('"');
            literals.push(out);
        }
        Ok(format!(
            "(version 1)\n(allow default)\n(deny file-read-data)\n(deny file-write*)\n(allow file-read-data (literal \"/\") (subpath \"/System\") (subpath \"/usr\") (subpath \"/Library\") (subpath \"/opt/homebrew\") (subpath \"/dev\") (subpath {data}) (subpath {project}) (literal {binary}))\n(allow file-write* (subpath {data}) (subpath {project}) (literal \"/dev/null\"))\n(deny file-read* (literal {key}))\n(deny file-write* (literal {key}))\n(deny file-link (literal {key}))\n(deny file-clone (literal {key}))\n",
            data = literals[0],
            project = literals[1],
            binary = literals[2],
            key = literals[3],
        ))
    }
}

impl TryFrom<(&Path, &Settings, &Path)> for MachineCommand {
    type Error = io::Error;

    fn try_from((helper, settings, configuration): (&Path, &Settings, &Path)) -> io::Result<Self> {
        let helper = helper.canonicalize()?;
        let profile = String::try_from(&SeatbeltProfile::from((helper.as_path(), settings)))?;
        let mut command = Command::new("/usr/bin/sandbox-exec");
        command.env("TMPDIR", &settings.directory);
        command
            .arg("-p")
            .arg(profile)
            .arg(helper)
            .arg("native")
            .arg(configuration);
        Ok(Self(command))
    }
}

impl TryFrom<()> for NativeBackendSupport {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        if cfg!(target_arch = "aarch64") {
            return Ok(Self);
        }
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the native VM backend currently requires Apple Silicon macOS",
        ))
    }
}

impl TryFrom<Settings> for NativeVmRun {
    type Error = io::Error;

    fn try_from(settings: Settings) -> io::Result<Self> {
        #[cfg(target_arch = "aarch64")]
        {
            let _lease = Lease::try_from((settings.directory.as_path(), "machine.lock"))?;
            let mut context = NativeContext::try_from(())?;
            let paths = SettingsPaths::from(&settings);
            let ffi = KrunFfi::try_from((&context.guard, &context.firmware, &settings))?;
            let ffi = KrunFfi::try_from((ffi, &paths))?;
            let ffi = KrunFfi::try_from((ffi, &settings))?;
            ParentWatch::try_from(settings)?;
            let enter = unsafe {
                ffi.library
                    .get::<unsafe extern "C" fn(u32) -> i32>(b"krun_start_enter\0")
            }
            .map_err(io::Error::other)?;
            let enter = *enter;
            let id = ffi.id;
            context.guard.consumed = true;
            let result = unsafe { enter(id) };
            if result < 0 {
                return Err(io::Error::other(format!(
                    "start VM: {}",
                    io::Error::from_raw_os_error(-result)
                )));
            }
            Ok(Self)
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = settings;
            NativeBackendSupport::try_from(())?;
            Ok(Self)
        }
    }
}

#[cfg(target_arch = "aarch64")]
struct ContextGuard {
    library: Library,
    id: u32,
    consumed: bool,
}

#[cfg(target_arch = "aarch64")]
impl Drop for ContextGuard {
    fn drop(&mut self) {
        if self.consumed {
            return;
        }
        if let Ok(free) = unsafe {
            self.library
                .get::<unsafe extern "C" fn(u32) -> i32>(b"krun_free_ctx\0")
        } {
            unsafe { free(self.id) };
        }
    }
}

#[cfg(target_arch = "aarch64")]
struct FirmwareImage(PathBuf);

#[cfg(target_arch = "aarch64")]
impl TryFrom<(&FirmwareImage, &Path)> for FirmwareImage {
    type Error = io::Error;

    fn try_from((firmware_path, directory): (&FirmwareImage, &Path)) -> io::Result<Self> {
        let firmware = unsafe { Library::new(&firmware_path.0) }.map_err(io::Error::other)?;
        let load = unsafe {
            firmware.get::<unsafe extern "C" fn(*mut u64, *mut u64, *mut usize) -> *const u8>(
                b"krunfw_get_kernel\0",
            )
        }
        .map_err(io::Error::other)?;
        let mut base = 0;
        let mut entry = 0;
        let mut length = 0;
        let image = unsafe { load(&mut base, &mut entry, &mut length) };
        if image.is_null() || !(64..=256 * 1024 * 1024).contains(&length) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid firmware kernel image",
            ));
        }
        let image = unsafe { slice::from_raw_parts(image, length) };
        if &image[56..60] != b"ARMd" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "firmware kernel is not an ARM64 Linux image",
            ));
        }
        let path = directory.join("kernel.raw");
        AtomicPublication::from((path.as_ref(), image)).result?;
        Ok(Self(path))
    }
}

#[cfg(target_arch = "aarch64")]
struct KrunFfi<'a> {
    library: &'a Library,
    id: u32,
}

#[cfg(target_arch = "aarch64")]
impl<'a> TryFrom<(&'a ContextGuard, &FirmwareImage, &Settings)> for KrunFfi<'a> {
    type Error = io::Error;

    fn try_from(
        (guard, firmware, settings): (&'a ContextGuard, &FirmwareImage, &Settings),
    ) -> io::Result<Self> {
        let ffi = Self {
            library: &guard.library,
            id: guard.id,
        };
        let kernel_image = FirmwareImage::try_from((firmware, settings.directory.as_path()))?;
        let kernel =
            CString::new(kernel_image.0.as_os_str().as_bytes()).map_err(io::Error::other)?;
        let load_kernel = *unsafe {
            ffi.library
                .get::<unsafe extern "C" fn(u32, *const i8, u32, *const i8, *const i8) -> i32>(
                    b"krun_set_kernel\0",
                )
        }
        .map_err(io::Error::other)?;
        let result = unsafe { load_kernel(ffi.id, kernel.as_ptr(), 0, ptr::null(), ptr::null()) };
        if result < 0 {
            return Err(io::Error::other(format!(
                "configure Linux kernel: {}",
                io::Error::from_raw_os_error(-result)
            )));
        }
        let configure = *unsafe {
            ffi.library
                .get::<unsafe extern "C" fn(u32, u8, u32) -> i32>(b"krun_set_vm_config\0")
        }
        .map_err(io::Error::other)?;
        let result = unsafe { configure(ffi.id, settings.cpus, settings.memory_mib) };
        if result < 0 {
            return Err(io::Error::other(format!(
                "configure VM: {}",
                io::Error::from_raw_os_error(-result)
            )));
        }
        let paths = SettingsPaths::from(settings);
        let guest_log = settings.directory.join("guest.log");
        for (symbol_name, path) in [
            (b"krun_set_root\0".as_slice(), paths.rootfs.as_path()),
            (b"krun_set_console_output\0".as_slice(), guest_log.as_path()),
        ] {
            let configure_path = *unsafe {
                ffi.library
                    .get::<unsafe extern "C" fn(u32, *const i8) -> i32>(symbol_name)
            }
            .map_err(io::Error::other)?;
            let raw = CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
            let result = unsafe { configure_path(ffi.id, raw.as_ptr()) };
            if result < 0 {
                return Err(io::Error::other(format!(
                    "configure VM path: {}",
                    io::Error::from_raw_os_error(-result)
                )));
            }
        }
        let disk: Symbol<
            '_,
            unsafe extern "C" fn(u32, *const i8, *const i8, u32, bool, bool, u32) -> i32,
        > = unsafe { ffi.library.get(b"krun_add_disk3\0") }.map_err(io::Error::other)?;
        let disk = *disk;
        let disk_path =
            CString::new(paths.disk.as_os_str().as_bytes()).map_err(io::Error::other)?;
        let result = unsafe {
            disk(
                ffi.id,
                c"data".as_ptr(),
                disk_path.as_ptr(),
                0,
                false,
                false,
                2,
            )
        };
        if result < 0 {
            return Err(io::Error::other(format!(
                "attach data disk: {}",
                io::Error::from_raw_os_error(-result)
            )));
        }
        let shared = *unsafe {
            ffi.library
                .get::<unsafe extern "C" fn(u32, *const i8, *const i8) -> i32>(
                    b"krun_add_virtiofs\0",
                )
        }
        .map_err(io::Error::other)?;
        let shared_path = CString::new(settings.shared_directory.as_os_str().as_bytes())
            .map_err(io::Error::other)?;
        let result = unsafe { shared(ffi.id, c"vmux-shared".as_ptr(), shared_path.as_ptr()) };
        if result < 0 {
            return Err(io::Error::other(format!(
                "share project directory: {}",
                io::Error::from_raw_os_error(-result)
            )));
        }
        Ok(ffi)
    }
}

#[cfg(target_arch = "aarch64")]
impl<'a> TryFrom<(KrunFfi<'a>, &SettingsPaths)> for KrunFfi<'a> {
    type Error = io::Error;

    fn try_from((ffi, paths): (KrunFfi<'a>, &SettingsPaths)) -> io::Result<Self> {
        let network = *unsafe {
            ffi.library
                .get::<unsafe extern "C" fn(u32, *const i8, i32, *mut u8, u32, u32) -> i32>(
                    b"krun_add_net_unixgram\0",
                )
        }
        .map_err(io::Error::other)?;
        let network_path =
            CString::new(paths.network_socket.as_os_str().as_bytes()).map_err(io::Error::other)?;
        let mut mac = [0x5a, 0x94, 0xef, 0xe4, 0x0c, 0xee];
        let result = unsafe { network(ffi.id, network_path.as_ptr(), -1, mac.as_mut_ptr(), 0, 1) };
        if result < 0 {
            return Err(io::Error::other(format!(
                "attach network: {}",
                io::Error::from_raw_os_error(-result)
            )));
        }
        let vsock = *unsafe {
            ffi.library
                .get::<unsafe extern "C" fn(u32, u32, *const i8, bool) -> i32>(
                    b"krun_add_vsock_port2\0",
                )
        }
        .map_err(io::Error::other)?;
        for (port, path, label) in [
            (2375, &paths.transport_socket, "attach Docker socket"),
            (2376, &paths.guest_control, "attach guest control socket"),
        ] {
            let path = CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
            let result = unsafe { vsock(ffi.id, port, path.as_ptr(), true) };
            if result < 0 {
                return Err(io::Error::other(format!(
                    "{label}: {}",
                    io::Error::from_raw_os_error(-result)
                )));
            }
        }
        Ok(ffi)
    }
}

#[cfg(target_arch = "aarch64")]
impl<'a> TryFrom<(KrunFfi<'a>, &Settings)> for KrunFfi<'a> {
    type Error = io::Error;

    fn try_from((ffi, settings): (KrunFfi<'a>, &Settings)) -> io::Result<Self> {
        let execute = *unsafe {
            ffi.library.get::<unsafe extern "C" fn(
                u32,
                *const i8,
                *const *const i8,
                *const *const i8,
            ) -> i32>(b"krun_set_exec\0")
        }
        .map_err(io::Error::other)?;
        let shared_environment = CString::new(format!(
            "VMUX_SHARED_PATH={}",
            settings.shared_directory.display()
        ))
        .map_err(io::Error::other)?;
        let disk_environment = CString::new(format!(
            "VMUX_NEW_DISK={}",
            u8::from(settings.directory.join("data.new").exists())
        ))
        .map_err(io::Error::other)?;
        let environment = [
            c"PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".as_ptr(),
            shared_environment.as_ptr(),
            disk_environment.as_ptr(),
            ptr::null(),
        ];
        let arguments = [ptr::null()];
        let result = unsafe {
            execute(
                ffi.id,
                c"/sbin/vmux-init".as_ptr(),
                arguments.as_ptr(),
                environment.as_ptr(),
            )
        };
        if result < 0 {
            return Err(io::Error::other(format!(
                "configure guest init: {}",
                io::Error::from_raw_os_error(-result)
            )));
        }
        Ok(ffi)
    }
}

#[cfg(target_arch = "aarch64")]
struct NativeContext {
    guard: ContextGuard,
    firmware: FirmwareImage,
}

#[cfg(target_arch = "aarch64")]
impl TryFrom<()> for NativeContext {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        for (path, firmware) in [
            (
                "/opt/homebrew/opt/libkrun/lib/libkrun.1.dylib",
                "/opt/homebrew/opt/libkrunfw/lib/libkrunfw.5.dylib",
            ),
            (
                "/usr/local/opt/libkrun/lib/libkrun.1.dylib",
                "/usr/local/opt/libkrunfw/lib/libkrunfw.5.dylib",
            ),
        ] {
            if !Path::new(path).exists() {
                continue;
            }
            let library = unsafe { Library::new(path) }.map_err(io::Error::other)?;
            let create =
                unsafe { library.get::<unsafe extern "C" fn() -> i32>(b"krun_create_ctx\0") }
                    .map_err(io::Error::other)?;
            let id = unsafe { create() };
            if id < 0 {
                return Err(io::Error::other(format!(
                    "create VM: {}",
                    io::Error::from_raw_os_error(-id)
                )));
            }
            return Ok(Self {
                guard: ContextGuard {
                    library,
                    id: id as u32,
                    consumed: false,
                },
                firmware: FirmwareImage(PathBuf::from(firmware)),
            });
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "libkrun is not installed",
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn seatbelt_profile_denies_reads_writes_links_and_clones_on_ssh_key() {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let helper = directory.path().join("helper");
        fs::write(&helper, b"").unwrap();
        let settings = Settings::from((
            directory.path().join("data"),
            directory.path().join("share"),
        ));

        let profile =
            String::try_from(&SeatbeltProfile::from((helper.as_path(), &settings))).unwrap();
        let key_path = settings.directory.join("ssh-key");
        let key = format!("\"{}\"", key_path.to_str().unwrap());
        let allow_write_pos = profile
            .find("(allow file-write*")
            .expect("profile allows data/project writes");
        let deny_read = format!("(deny file-read* (literal {key}))");
        let deny_write = format!("(deny file-write* (literal {key}))");
        let deny_link = format!("(deny file-link (literal {key}))");
        let deny_clone = format!("(deny file-clone (literal {key}))");

        for rule in [&deny_read, &deny_write, &deny_link, &deny_clone] {
            let pos = profile
                .find(rule)
                .unwrap_or_else(|| panic!("missing rule {rule} in profile:\n{profile}"));
            assert!(
                pos > allow_write_pos,
                "deny rule {rule} must appear after allow file-write*"
            );
        }
    }
}
