use std::path::Path;

use crate::driver::service_socket::ServiceSocketDriver;

#[derive(Clone, Debug)]
pub struct CodeRequirement(#[cfg(target_os = "macos")] String);

impl CodeRequirement {
    pub fn for_binary(path: &Path) -> std::io::Result<Self> {
        #[cfg(target_os = "macos")]
        return ServiceSocketDriver::code_requirement(path).map(Self);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = path;
            Err(std::io::Error::other(
                "Desktop signing verification is unavailable",
            ))
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LocalPeer {
    uid: u32,
    pid: Option<u32>,
    verified_code: bool,
}

impl LocalPeer {
    pub fn inspect(
        stream: &tokio::net::UnixStream,
        requirement: Option<&CodeRequirement>,
    ) -> std::io::Result<Self> {
        let (uid, pid) = ServiceSocketDriver::peer_cred(stream)?;
        #[cfg(target_os = "macos")]
        let verified_code = match requirement {
            Some(requirement) => {
                ServiceSocketDriver::verify_peer_code(stream, &requirement.0).unwrap_or(false)
            }
            None => false,
        };
        #[cfg(not(target_os = "macos"))]
        let verified_code = {
            let _ = requirement;
            false
        };
        Ok(Self {
            uid,
            pid,
            verified_code,
        })
    }

    pub fn uid(&self) -> u32 {
        self.uid
    }
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }
    pub fn verified_code(&self) -> bool {
        self.verified_code
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn kernel_peer_matches_its_live_signed_executable_and_refuses_a_foreign_requirement() {
        let (server, _client) = tokio::net::UnixStream::pair().unwrap();
        let expected = CodeRequirement::for_binary(&std::env::current_exe().unwrap()).unwrap();
        let peer = LocalPeer::inspect(&server, Some(&expected)).unwrap();
        assert_eq!(peer.uid(), unsafe { libc::geteuid() });
        assert_eq!(peer.pid(), Some(std::process::id()));
        assert!(peer.verified_code());
        let foreign = CodeRequirement::for_binary(Path::new("/bin/ls")).unwrap();
        assert!(
            !LocalPeer::inspect(&server, Some(&foreign))
                .unwrap()
                .verified_code()
        );
        assert!(!LocalPeer::inspect(&server, None).unwrap().verified_code());
    }

    #[test]
    fn an_unsigned_file_cannot_become_a_trusted_executable_requirement() {
        let path = std::env::temp_dir().join(format!("vmx235-unsigned-{}", std::process::id()));
        std::fs::write(&path, b"not a signed executable").unwrap();
        let rejected = CodeRequirement::for_binary(&path).is_err();
        std::fs::remove_file(path).unwrap();
        assert!(rejected);
    }
}
