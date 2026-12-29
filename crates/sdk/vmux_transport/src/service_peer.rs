use std::io;
use std::path::Path;

use crate::local_endpoint::{HostName, PeerCredentials};
use crate::platform::{
    CodeRequirementText, LocalHostName, LocalPeerCredentials, LocalStream, PeerCodeVerification,
    PlatformQuery,
};

#[derive(Clone, Debug)]
pub struct CodeRequirement(String);

impl CodeRequirement {
    pub fn for_binary(path: &Path) -> io::Result<Self> {
        CodeRequirementText::try_from(path).map(|text| Self(text.0))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LocalPeer {
    uid: u32,
    gid: Option<u32>,
    pid: Option<u32>,
    verified_code: bool,
}

impl LocalPeer {
    pub fn inspect(
        stream: &LocalStream,
        requirement: Option<&CodeRequirement>,
    ) -> io::Result<Self> {
        let credentials = LocalPeerCredentials::try_from(stream)?.0;
        let verified_code = match requirement {
            Some(requirement) => PeerCodeVerification::try_from((stream, requirement.0.as_str()))
                .map(|verified| verified.0)
                .unwrap_or(false),
            None => false,
        };
        Ok(Self {
            uid: credentials.uid,
            gid: credentials.gid,
            pid: credentials.pid,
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

impl From<&LocalPeer> for PeerCredentials {
    fn from(peer: &LocalPeer) -> Self {
        Self {
            uid: peer.uid,
            gid: peer.gid,
            pid: peer.pid,
        }
    }
}

impl From<LocalPeer> for PeerCredentials {
    fn from(peer: LocalPeer) -> Self {
        Self::from(&peer)
    }
}

impl TryFrom<()> for HostName {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let name = LocalHostName::from(PlatformQuery(())).0.ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "local host name is unavailable")
        })?;
        Self::try_from(name.as_str())
    }
}

#[cfg(test)]
mod host_name_tests {
    use super::*;

    #[test]
    fn local_host_name_returns_non_empty_name_on_supported_desktop_os() {
        if cfg!(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows"
        )) {
            let name = HostName::try_from(()).expect("desktop host name");
            assert!(!name.as_ref().trim().is_empty());
        }
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use std::env;
    #[cfg(target_os = "macos")]
    use std::fs;
    use std::process;

    use tokio::net::UnixStream;

    use super::*;

    #[tokio::test]
    async fn kernel_peer_matches_its_live_signed_executable_and_refuses_a_foreign_requirement() {
        let (server, _client) = UnixStream::pair().unwrap();
        let expected = CodeRequirement::for_binary(&env::current_exe().unwrap()).unwrap();
        let peer = LocalPeer::inspect(&server, Some(&expected)).unwrap();
        assert_eq!(peer.uid(), unsafe { libc::geteuid() });
        assert_eq!(
            PeerCredentials::from(&peer).gid,
            Some(unsafe { libc::getegid() })
        );
        assert_eq!(peer.pid(), Some(process::id()));
        assert!(peer.verified_code());
        let foreign_path = if cfg!(target_os = "macos") {
            "/bin/ls"
        } else {
            "/bin/sh"
        };
        let foreign = CodeRequirement::for_binary(Path::new(foreign_path)).unwrap();
        assert!(
            !LocalPeer::inspect(&server, Some(&foreign))
                .unwrap()
                .verified_code()
        );
        assert!(!LocalPeer::inspect(&server, None).unwrap().verified_code());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_unsigned_file_cannot_become_a_trusted_executable_requirement() {
        let path = env::temp_dir().join(format!("vmx235-unsigned-{}", process::id()));
        fs::write(&path, b"not a signed executable").unwrap();
        let rejected = CodeRequirement::for_binary(&path).is_err();
        fs::remove_file(path).unwrap();
        assert!(rejected);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_directory_or_missing_path_cannot_become_a_trusted_executable_requirement() {
        let missing = env::temp_dir().join(format!("vmx974-missing-exe-{}", process::id()));
        assert!(CodeRequirement::for_binary(&missing).is_err());
        assert!(CodeRequirement::for_binary(&env::temp_dir()).is_err());
    }
}
