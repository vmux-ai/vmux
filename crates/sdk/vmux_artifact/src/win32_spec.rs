pub(crate) const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub(crate) const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub(crate) const FILE_ATTRIBUTE_READONLY: u32 = 0x0000_0001;
pub(crate) const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
pub(crate) const MOVEFILE_WRITE_THROUGH: u32 = 0x0000_0008;
pub(crate) const ATOMIC_REPLACE_FLAGS: u32 = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
pub(crate) const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileTime {
    pub(crate) low_date_time: u32,
    pub(crate) high_date_time: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ByHandleFileInformation {
    pub(crate) file_attributes: u32,
    pub(crate) creation_time: FileTime,
    pub(crate) last_access_time: FileTime,
    pub(crate) last_write_time: FileTime,
    pub(crate) volume_serial_number: u32,
    pub(crate) file_size_high: u32,
    pub(crate) file_size_low: u32,
    pub(crate) number_of_links: u32,
    pub(crate) file_index_high: u32,
    pub(crate) file_index_low: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Win32FileIdentity {
    pub(crate) volume_serial: u32,
    pub(crate) file_index: u64,
    pub(crate) attributes: u32,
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

impl Win32FileIdentity {
    pub(crate) const fn is_regular_non_reparse(&self) -> bool {
        (self.attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0)
            && (self.attributes & FILE_ATTRIBUTE_DIRECTORY == 0)
    }

    pub(crate) const fn matches_same_file(&self, other: &Self) -> bool {
        self.is_regular_non_reparse()
            && other.is_regular_non_reparse()
            && self.volume_serial == other.volume_serial
            && self.file_index == other.file_index
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Win32ArchiveMode {
    posix_mode: u32,
}

impl Win32ArchiveMode {
    pub(crate) const fn new(posix_mode: u32) -> Self {
        Self { posix_mode }
    }

    pub(crate) const fn should_clear_readonly(&self) -> bool {
        self.posix_mode & 0o200 != 0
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
        assert!(same.is_regular_non_reparse());
        assert!(same.matches_same_file(&identical));
        assert_eq!(same.file_index, (1u64 << 32) | 0x2Au64);

        let different_index = Win32FileIdentity::from(&ByHandleFileInformation {
            file_index_low: 0x2B,
            ..regular
        });
        assert!(!same.matches_same_file(&different_index));

        let different_volume = Win32FileIdentity::from(&ByHandleFileInformation {
            volume_serial_number: 0xCAFE_BABE,
            ..regular
        });
        assert!(!same.matches_same_file(&different_volume));

        let reparse = Win32FileIdentity::from(&ByHandleFileInformation {
            file_attributes: FILE_ATTRIBUTE_REPARSE_POINT,
            ..regular
        });
        assert!(!reparse.is_regular_non_reparse());
        assert!(!same.matches_same_file(&reparse));
        assert!(!reparse.matches_same_file(&reparse));

        let directory = Win32FileIdentity::from(&ByHandleFileInformation {
            file_attributes: FILE_ATTRIBUTE_DIRECTORY,
            ..regular
        });
        assert!(!directory.is_regular_non_reparse());
    }

    #[test]
    fn archive_mode_mapping_handles_writable_and_readonly_without_unix_exec_bits() {
        assert!(Win32ArchiveMode::new(0o755).should_clear_readonly());
        assert!(Win32ArchiveMode::new(0o644).should_clear_readonly());
        assert!(!Win32ArchiveMode::new(0o444).should_clear_readonly());
        assert!(!Win32ArchiveMode::new(0o555).should_clear_readonly());
        assert_eq!(FILE_ATTRIBUTE_READONLY, 0x0000_0001);
    }
}
