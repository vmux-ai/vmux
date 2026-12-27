#[cfg(target_arch = "aarch64")]
use std::ffi::CString;
use std::io;
#[cfg(target_arch = "aarch64")]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_arch = "aarch64")]
use libloading::Library;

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

impl SeatbeltProfile {
    fn new(helper: &Path, settings: &Settings) -> Self {
        Self {
            helper: helper.to_path_buf(),
            directory: settings.directory.clone(),
            shared_directory: settings.shared_directory.clone(),
        }
    }

    fn render(&self) -> io::Result<String> {
        Ok(format!(
            "(version 1)\n(allow default)\n(deny file-read-data)\n(deny file-write*)\n(allow file-read-data (literal \"/\") (subpath \"/System\") (subpath \"/usr\") (subpath \"/Library\") (subpath \"/opt/homebrew\") (subpath \"/dev\") (subpath {data}) (subpath {project}) (literal {binary}))\n(allow file-write* (subpath {data}) (subpath {project}) (literal \"/dev/null\"))\n(deny file-read* (literal {key}))\n(deny file-write* (literal {key}))\n(deny file-link (literal {key}))\n(deny file-clone (literal {key}))\n",
            data = Self::literal(&self.directory)?,
            project = Self::literal(&self.shared_directory)?,
            binary = Self::literal(&self.helper)?,
            key = Self::literal(&self.directory.join("ssh-key"))?,
        ))
    }

    fn literal(path: &Path) -> io::Result<String> {
        let path = path.to_str().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "sandbox path must be UTF-8")
        })?;
        if path.chars().any(char::is_control) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sandbox path must not contain control characters",
            ));
        }
        let mut out = String::with_capacity(path.len() + 2);
        out.push('"');
        for ch in path.chars() {
            if matches!(ch, '\\' | '"') {
                out.push('\\');
            }
            out.push(ch);
        }
        out.push('"');
        Ok(out)
    }
}

impl TryFrom<(&Path, &Settings, &Path)> for MachineCommand {
    type Error = io::Error;

    fn try_from((helper, settings, configuration): (&Path, &Settings, &Path)) -> io::Result<Self> {
        let helper = helper.canonicalize()?;
        let profile = SeatbeltProfile::new(&helper, settings).render()?;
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
            NativeContext::run(settings)?;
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
impl FirmwareImage {
    fn write_kernel(&self, directory: &Path) -> io::Result<PathBuf> {
        let firmware = unsafe { Library::new(&self.0) }.map_err(io::Error::other)?;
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
        let image = unsafe { std::slice::from_raw_parts(image, length) };
        if &image[56..60] != b"ARMd" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "firmware kernel is not an ARM64 Linux image",
            ));
        }
        let path = directory.join("kernel.raw");
        vmux_path::AtomicFile::write(&path, image)?;
        Ok(path)
    }
}

#[cfg(target_arch = "aarch64")]
struct KrunFfi<'a> {
    library: &'a Library,
    id: u32,
}

#[cfg(target_arch = "aarch64")]
impl KrunFfi<'_> {
    fn symbol<T: Copy>(&self, name: &[u8]) -> io::Result<T> {
        let symbol = unsafe { self.library.get::<T>(name) }.map_err(io::Error::other)?;
        Ok(*symbol)
    }

    fn path(&self, name: &[u8], path: &Path) -> io::Result<()> {
        let configure = self.symbol::<unsafe extern "C" fn(u32, *const i8) -> i32>(name)?;
        let path = Self::string(path)?;
        Self::check(
            unsafe { configure(self.id, path.as_ptr()) },
            "configure VM path",
        )
    }

    fn exec(&self, settings: &Settings) -> io::Result<()> {
        let execute = self.symbol::<unsafe extern "C" fn(
            u32,
            *const i8,
            *const *const i8,
            *const *const i8,
        ) -> i32>(b"krun_set_exec\0")?;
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
            std::ptr::null(),
        ];
        let arguments = [std::ptr::null()];
        Self::check(
            unsafe {
                execute(
                    self.id,
                    c"/sbin/vmux-init".as_ptr(),
                    arguments.as_ptr(),
                    environment.as_ptr(),
                )
            },
            "configure guest init",
        )
    }

    fn network(&self, paths: &SettingsPaths) -> io::Result<()> {
        let network = self
            .symbol::<unsafe extern "C" fn(u32, *const i8, i32, *mut u8, u32, u32) -> i32>(
                b"krun_add_net_unixgram\0",
            )?;
        let network_path = Self::string(&paths.network_socket)?;
        let mut mac = [0x5a, 0x94, 0xef, 0xe4, 0x0c, 0xee];
        Self::check(
            unsafe { network(self.id, network_path.as_ptr(), -1, mac.as_mut_ptr(), 0, 1) },
            "attach network",
        )?;

        let vsock = self.symbol::<unsafe extern "C" fn(u32, u32, *const i8, bool) -> i32>(
            b"krun_add_vsock_port2\0",
        )?;
        for (port, path, label) in [
            (2375, &paths.transport_socket, "attach Docker socket"),
            (2376, &paths.guest_control, "attach guest control socket"),
        ] {
            let path = Self::string(path)?;
            Self::check(unsafe { vsock(self.id, port, path.as_ptr(), true) }, label)?;
        }

        Ok(())
    }

    fn string(path: impl AsRef<Path>) -> io::Result<CString> {
        CString::new(path.as_ref().as_os_str().as_bytes()).map_err(io::Error::other)
    }

    fn check(result: i32, operation: &str) -> io::Result<()> {
        if result >= 0 {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "{operation}: {}",
            io::Error::from_raw_os_error(-result)
        )))
    }
}

#[cfg(target_arch = "aarch64")]
struct NativeContext {
    guard: ContextGuard,
    firmware: FirmwareImage,
}

#[cfg(target_arch = "aarch64")]
impl NativeContext {
    fn run(settings: Settings) -> io::Result<()> {
        let _lease = Lease::new(&settings.directory, "machine.lock")?;
        let mut context = Self::new()?;
        context.configure(&settings)?;
        ParentWatch(settings.clone()).monitor()?;
        let ffi = KrunFfi {
            library: &context.guard.library,
            id: context.guard.id,
        };
        let enter = ffi.symbol::<unsafe extern "C" fn(u32) -> i32>(b"krun_start_enter\0")?;
        let id = context.guard.id;
        context.guard.consumed = true;
        KrunFfi::check(unsafe { enter(id) }, "start VM")
    }

    fn new() -> io::Result<Self> {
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
            KrunFfi::check(id, "create VM")?;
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

    fn configure(&self, settings: &Settings) -> io::Result<()> {
        let ffi = KrunFfi {
            library: &self.guard.library,
            id: self.guard.id,
        };
        let kernel = KrunFfi::string(self.firmware.write_kernel(&settings.directory)?)?;
        let load_kernel =
            ffi.symbol::<unsafe extern "C" fn(u32, *const i8, u32, *const i8, *const i8) -> i32>(
                b"krun_set_kernel\0",
            )?;
        KrunFfi::check(
            unsafe {
                load_kernel(
                    ffi.id,
                    kernel.as_ptr(),
                    0,
                    std::ptr::null(),
                    std::ptr::null(),
                )
            },
            "configure Linux kernel",
        )?;
        let configure =
            ffi.symbol::<unsafe extern "C" fn(u32, u8, u32) -> i32>(b"krun_set_vm_config\0")?;
        KrunFfi::check(
            unsafe { configure(ffi.id, settings.cpus, settings.memory_mib) },
            "configure VM",
        )?;
        let paths = SettingsPaths::from(settings);
        ffi.path(b"krun_set_root\0", &paths.rootfs)?;
        ffi.path(
            b"krun_set_console_output\0",
            &settings.directory.join("guest.log"),
        )?;

        let disk = ffi.symbol::<unsafe extern "C" fn(
            u32,
            *const i8,
            *const i8,
            u32,
            bool,
            bool,
            u32,
        ) -> i32>(b"krun_add_disk3\0")?;
        let disk_path = KrunFfi::string(&paths.disk)?;
        KrunFfi::check(
            unsafe {
                disk(
                    ffi.id,
                    c"data".as_ptr(),
                    disk_path.as_ptr(),
                    0,
                    false,
                    false,
                    2,
                )
            },
            "attach data disk",
        )?;

        let shared = ffi.symbol::<unsafe extern "C" fn(u32, *const i8, *const i8) -> i32>(
            b"krun_add_virtiofs\0",
        )?;
        let shared_path = KrunFfi::string(&settings.shared_directory)?;
        KrunFfi::check(
            unsafe { shared(ffi.id, c"vmux-shared".as_ptr(), shared_path.as_ptr()) },
            "share project directory",
        )?;

        ffi.network(&paths)?;
        ffi.exec(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seatbelt_profile_denies_reads_writes_links_and_clones_on_ssh_key() {
        let directory = vmux_test::TestTempDir::new("vm").unwrap();
        let helper = directory.path().join("helper");
        std::fs::write(&helper, b"").unwrap();
        let settings = Settings::new(
            directory.path().join("data"),
            directory.path().join("share"),
        );

        let profile = SeatbeltProfile::new(&helper, &settings).render().unwrap();
        let key = SeatbeltProfile::literal(&settings.directory.join("ssh-key")).unwrap();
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
