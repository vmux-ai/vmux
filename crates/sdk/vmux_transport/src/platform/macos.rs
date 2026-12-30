use std::ffi::c_void;
use std::fs;
use std::io;
use std::mem;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::ptr;
use std::slice;

use tokio::net::UnixStream;

use crate::local_endpoint::{HostName, PeerCredentials};

use super::{
    CodeRequirementText, CurrentEuid, LocalHostName, LocalPeerCredentials, PeerCodeVerification,
    PlatformQuery, SocketConnectFuture, SplitLocalSocket,
};

type NativeRef = *const c_void;

impl TryFrom<&Path> for CodeRequirementText {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let path = fs::canonicalize(path)?;
        let url = Object::try_from(path.as_path())?;
        let mut pointer = ptr::null();
        let status = unsafe { SecStaticCodeCreateWithPath(url.0, 0, &mut pointer) };
        let code = Object::try_from((status, pointer))?;
        let status = unsafe { SecStaticCodeCheckValidity(code.0, 0, ptr::null()) };
        if status != 0 {
            return Err(io::Error::other(format!(
                "invalid trusted executable signature: {status}"
            )));
        }
        let mut pointer = ptr::null();
        let status = unsafe { SecCodeCopyDesignatedRequirement(code.0, 0, &mut pointer) };
        let requirement = Object::try_from((status, pointer))?;
        let mut pointer = ptr::null();
        let status = unsafe { SecRequirementCopyString(requirement.0, 0, &mut pointer) };
        String::try_from(Object::try_from((status, pointer))?).map(Self)
    }
}

impl TryFrom<(&UnixStream, &str)> for PeerCodeVerification {
    type Error = io::Error;

    fn try_from((stream, requirement): (&UnixStream, &str)) -> io::Result<Self> {
        let mut token = [0u32; 8];
        let mut length = mem::size_of_val(&token) as libc::socklen_t;
        let status = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                0,
                0x006,
                token.as_mut_ptr().cast(),
                &mut length,
            )
        };
        if status != 0 {
            return Err(io::Error::last_os_error());
        }
        if length as usize != mem::size_of_val(&token) {
            return Err(io::Error::other("invalid Unix peer audit token"));
        }
        let bytes =
            unsafe { slice::from_raw_parts(token.as_ptr().cast::<u8>(), mem::size_of_val(&token)) };
        let audit = Object::try_from(bytes)?;
        let key = unsafe { kSecGuestAttributeAudit };
        let attributes = Object::try_from((key, audit.0))?;
        let mut pointer = ptr::null();
        let status =
            unsafe { SecCodeCopyGuestWithAttributes(ptr::null(), attributes.0, 0, &mut pointer) };
        let guest = Object::try_from((status, pointer))?;
        let text = Object::try_from(requirement)?;
        let mut pointer = ptr::null();
        let status = unsafe { SecRequirementCreateWithString(text.0, 0, &mut pointer) };
        let requirement = Object::try_from((status, pointer))?;
        Ok(Self(
            unsafe { SecCodeCheckValidity(guest.0, 0, requirement.0) } == 0,
        ))
    }
}

impl From<PlatformQuery> for CurrentEuid {
    fn from(_: PlatformQuery) -> Self {
        Self(Some(unsafe { libc::geteuid() }))
    }
}

impl From<PlatformQuery> for LocalHostName {
    fn from(_: PlatformQuery) -> Self {
        let mut buffer = [0u8; 256];
        let status =
            unsafe { libc::gethostname(buffer.as_mut_ptr().cast::<libc::c_char>(), buffer.len()) };
        if status != 0 {
            return Self(None);
        }
        buffer[255] = 0;
        Self(HostName::try_from(&buffer[..]).ok().map(String::from))
    }
}

impl From<&Path> for SocketConnectFuture {
    fn from(path: &Path) -> Self {
        let path = path.to_path_buf();
        Self(Box::pin(async move { UnixStream::connect(path).await }))
    }
}

impl From<UnixStream> for SplitLocalSocket {
    fn from(stream: UnixStream) -> Self {
        let (read, write) = stream.into_split();
        Self(read, write)
    }
}

impl TryFrom<&UnixStream> for LocalPeerCredentials {
    type Error = io::Error;

    fn try_from(stream: &UnixStream) -> io::Result<Self> {
        let credentials = stream.peer_cred()?;
        Ok(Self(PeerCredentials {
            uid: credentials.uid(),
            gid: Some(credentials.gid()),
            pid: credentials.pid().map(|pid| pid as u32),
        }))
    }
}

struct Object(NativeRef);

impl TryFrom<(i32, NativeRef)> for Object {
    type Error = io::Error;

    fn try_from((status, pointer): (i32, NativeRef)) -> io::Result<Self> {
        if status != 0 || pointer.is_null() {
            return Err(io::Error::other(format!(
                "native signing operation failed: {status}"
            )));
        }
        Ok(Self(pointer))
    }
}

impl TryFrom<&Path> for Object {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let bytes = path.as_os_str().as_encoded_bytes();
        let pointer = unsafe {
            CFURLCreateFromFileSystemRepresentation(
                ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                false,
            )
        };
        Self::try_from((0, pointer))
    }
}

impl TryFrom<&str> for Object {
    type Error = io::Error;

    fn try_from(text: &str) -> io::Result<Self> {
        let pointer = unsafe {
            CFStringCreateWithBytes(
                ptr::null(),
                text.as_ptr(),
                text.len() as isize,
                0x08000100,
                false,
            )
        };
        Self::try_from((0, pointer))
    }
}

impl TryFrom<&[u8]> for Object {
    type Error = io::Error;

    fn try_from(bytes: &[u8]) -> io::Result<Self> {
        let pointer = unsafe { CFDataCreate(ptr::null(), bytes.as_ptr(), bytes.len() as isize) };
        Self::try_from((0, pointer))
    }
}

impl TryFrom<(NativeRef, NativeRef)> for Object {
    type Error = io::Error;

    fn try_from((key, value): (NativeRef, NativeRef)) -> io::Result<Self> {
        let pointer =
            unsafe { CFDictionaryCreate(ptr::null(), &key, &value, 1, ptr::null(), ptr::null()) };
        Self::try_from((0, pointer))
    }
}

impl TryFrom<Object> for String {
    type Error = io::Error;

    fn try_from(object: Object) -> io::Result<Self> {
        let length = unsafe { CFStringGetLength(object.0) };
        let maximum = unsafe { CFStringGetMaximumSizeForEncoding(length, 0x08000100) };
        if !(0..=65535).contains(&maximum) {
            return Err(io::Error::other("signing requirement exceeds native bound"));
        }
        let mut bytes = vec![0u8; maximum as usize + 1];
        if !unsafe {
            CFStringGetCString(
                object.0,
                bytes.as_mut_ptr().cast(),
                bytes.len() as isize,
                0x08000100,
            )
        } {
            return Err(io::Error::other("invalid signing requirement encoding"));
        }
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| io::Error::other("unterminated signing requirement"))?;
        String::from_utf8(bytes[..end].to_vec()).map_err(io::Error::other)
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.0);
        }
    }
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecGuestAttributeAudit: NativeRef;
    fn SecStaticCodeCreateWithPath(path: NativeRef, flags: u32, code: *mut NativeRef) -> i32;
    fn SecStaticCodeCheckValidity(code: NativeRef, flags: u32, requirement: NativeRef) -> i32;
    fn SecCodeCopyDesignatedRequirement(
        code: NativeRef,
        flags: u32,
        requirement: *mut NativeRef,
    ) -> i32;
    fn SecRequirementCopyString(requirement: NativeRef, flags: u32, text: *mut NativeRef) -> i32;
    fn SecRequirementCreateWithString(
        text: NativeRef,
        flags: u32,
        requirement: *mut NativeRef,
    ) -> i32;
    fn SecCodeCopyGuestWithAttributes(
        host: NativeRef,
        attributes: NativeRef,
        flags: u32,
        guest: *mut NativeRef,
    ) -> i32;
    fn SecCodeCheckValidity(code: NativeRef, flags: u32, requirement: NativeRef) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: NativeRef);
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: NativeRef,
        bytes: *const u8,
        length: isize,
        directory: bool,
    ) -> NativeRef;
    fn CFStringCreateWithBytes(
        allocator: NativeRef,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        external: bool,
    ) -> NativeRef;
    fn CFDataCreate(allocator: NativeRef, bytes: *const u8, length: isize) -> NativeRef;
    fn CFDictionaryCreate(
        allocator: NativeRef,
        keys: *const NativeRef,
        values: *const NativeRef,
        count: isize,
        key_callbacks: NativeRef,
        value_callbacks: NativeRef,
    ) -> NativeRef;
    fn CFStringGetLength(string: NativeRef) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(string: NativeRef, bytes: *mut i8, length: isize, encoding: u32) -> bool;
}
