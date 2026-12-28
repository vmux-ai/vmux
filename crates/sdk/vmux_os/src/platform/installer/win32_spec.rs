#![cfg(any(target_os = "windows", test))]

pub(super) const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
pub(super) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub(super) const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub(super) const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
pub(super) const MOVEFILE_WRITE_THROUGH: u32 = 0x0000_0008;
pub(super) const ATOMIC_REPLACE_FLAGS: u32 = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
pub(super) const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FileTime {
    pub(super) _low_date_time: u32,
    pub(super) _high_date_time: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ByHandleFileInformation {
    pub(super) file_attributes: u32,
    pub(super) _creation_time: FileTime,
    pub(super) _last_access_time: FileTime,
    pub(super) _last_write_time: FileTime,
    pub(super) volume_serial_number: u32,
    pub(super) _file_size_high: u32,
    pub(super) _file_size_low: u32,
    pub(super) _number_of_links: u32,
    pub(super) file_index_high: u32,
    pub(super) file_index_low: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Win32FileIdentity {
    pub(super) volume_serial: u32,
    pub(super) file_index: u64,
    pub(super) attributes: u32,
}

impl From<&ByHandleFileInformation> for Win32FileIdentity {
    fn from(info: &ByHandleFileInformation) -> Self {
        let file_index = (u64::from(info.file_index_high) << 32) | u64::from(info.file_index_low);
        Self {
            volume_serial: info.volume_serial_number,
            file_index,
            attributes: info.file_attributes,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Win32RegularNonReparse(pub(super) bool);

impl From<Win32FileIdentity> for Win32RegularNonReparse {
    fn from(identity: Win32FileIdentity) -> Self {
        Self(
            (identity.attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0)
                && (identity.attributes & FILE_ATTRIBUTE_DIRECTORY == 0),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Win32SameFile(pub(super) bool);

impl From<(Win32FileIdentity, Win32FileIdentity)> for Win32SameFile {
    fn from((first, second): (Win32FileIdentity, Win32FileIdentity)) -> Self {
        Self(
            Win32RegularNonReparse::from(first).0
                && Win32RegularNonReparse::from(second).0
                && first.volume_serial == second.volume_serial
                && first.file_index == second.file_index,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Win32ClearReadonly(pub(super) bool);

impl From<u32> for Win32ClearReadonly {
    fn from(posix_mode: u32) -> Self {
        Self(posix_mode & 0o200 != 0)
    }
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;

    use super::*;

    #[test]
    fn win32_file_information_abi_and_identity_matching() {
        assert_eq!(size_of::<FileTime>(), 8);
        assert_eq!(size_of::<ByHandleFileInformation>(), 52);
        assert_eq!(FILE_FLAG_OPEN_REPARSE_POINT, 0x0020_0000);
        assert_eq!(FILE_ATTRIBUTE_REPARSE_POINT, 0x0000_0400);
        assert_eq!(ATOMIC_REPLACE_FLAGS, 0x0000_0009);
        assert_eq!(ERROR_PRIVILEGE_NOT_HELD, 1314);

        let regular = ByHandleFileInformation {
            file_attributes: 0x0000_0080,
            volume_serial_number: 0xDEAD_BEEF,
            file_index_high: 0x0000_0001,
            file_index_low: 0x0000_002A,
            ..Default::default()
        };
        let same = Win32FileIdentity::from(&regular);
        let identical = Win32FileIdentity::from(&regular);
        assert!(Win32RegularNonReparse::from(same).0);
        assert!(Win32SameFile::from((same, identical)).0);
        assert_eq!(same.file_index, (1u64 << 32) | 0x2Au64);

        let different_index = Win32FileIdentity::from(&ByHandleFileInformation {
            file_index_low: 0x2B,
            ..regular
        });
        assert!(!Win32SameFile::from((same, different_index)).0);

        let different_volume = Win32FileIdentity::from(&ByHandleFileInformation {
            volume_serial_number: 0xCAFE_BABE,
            ..regular
        });
        assert!(!Win32SameFile::from((same, different_volume)).0);

        let reparse = Win32FileIdentity::from(&ByHandleFileInformation {
            file_attributes: FILE_ATTRIBUTE_REPARSE_POINT,
            ..regular
        });
        assert!(!Win32RegularNonReparse::from(reparse).0);
        assert!(!Win32SameFile::from((same, reparse)).0);
        assert!(!Win32SameFile::from((reparse, reparse)).0);

        let directory = Win32FileIdentity::from(&ByHandleFileInformation {
            file_attributes: FILE_ATTRIBUTE_DIRECTORY,
            ..regular
        });
        assert!(!Win32RegularNonReparse::from(directory).0);
    }

    #[test]
    fn archive_mode_mapping_handles_writable_and_readonly_without_unix_exec_bits() {
        assert!(Win32ClearReadonly::from(0o755).0);
        assert!(Win32ClearReadonly::from(0o644).0);
        assert!(!Win32ClearReadonly::from(0o444).0);
        assert!(!Win32ClearReadonly::from(0o555).0);
    }
}
