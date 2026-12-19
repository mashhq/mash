use std::{fs::File, io, os::windows::io::AsRawHandle as _};
use std::{
    os::windows::fs::{MetadataExt as _, OpenOptionsExt as _},
    path::Path,
};
use windows_acl::acl::{ACL, AceType};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_READ_ATTRIBUTES, READ_CONTROL, WRITE_DAC,
};

/// Keep the approved object open while editing its ACL. A later path lookup
/// could find a different object after a rename or a reparse point change.
pub(super) struct GrantTarget {
    file: File,
    inherit: bool,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::platform::connector) enum Access {
    Read,
    Execute,
}

impl GrantTarget {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let file = open_target(path, READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES)?;
        let inherit = file.metadata()?.is_dir();
        Ok(Self { file, inherit })
    }

    #[cfg(test)]
    pub(super) fn grant_read(&self, sid: &str) -> io::Result<()> {
        self.grant(sid, Access::Read)
    }

    pub(super) fn grant(&self, sid: &str, access: Access) -> io::Result<()> {
        let mut acl = self.acl()?;
        if acl.all().map_err(os_error)?.is_empty() {
            return Err(io::Error::other(
                "connector grant requires an existing access list",
            ));
        }
        let mut sid = sid_words(sid)?;
        let mask = FILE_GENERIC_READ
            | match access {
                Access::Read => 0,
                Access::Execute => FILE_GENERIC_EXECUTE,
            };
        acl.allow(sid.as_mut_ptr().cast(), self.inherit, mask)
            .map_err(os_error)?;
        Ok(())
    }

    pub(super) fn revoke_read(&self, sid: &str) -> io::Result<()> {
        let mut acl = self.acl()?;
        let mut sid = sid_words(sid)?;
        let sid = sid.as_mut_ptr().cast();
        if !acl
            .get(sid, Some(AceType::AccessAllow))
            .map_err(os_error)?
            .is_empty()
        {
            acl.remove(sid, Some(AceType::AccessAllow), None)
                .map_err(os_error)?;
        }
        Ok(())
    }

    fn acl(&self) -> io::Result<ACL> {
        ACL::from_file_handle(self.file.as_raw_handle().cast(), false).map_err(os_error)
    }

    pub(super) fn identity(&self) -> io::Result<FileIdentity> {
        identity(&self.file)
    }

    #[cfg(test)]
    pub(super) fn has_read(&self, sid: &str) -> io::Result<bool> {
        let mut words = sid_words(sid)?;
        let entries = self
            .acl()?
            .get(words.as_mut_ptr().cast(), Some(AceType::AccessAllow))
            .map_err(os_error)?;
        Ok(!entries.is_empty())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::platform::connector) struct FileIdentity {
    volume: u64,
    index: u64,
    created: u64,
}

impl FileIdentity {
    pub(in crate::platform::connector) fn of(path: &Path) -> io::Result<Self> {
        identity(&open_target(path, FILE_READ_ATTRIBUTES)?)
    }
}

fn open_target(path: &Path, access: u32) -> io::Result<File> {
    let file = File::options()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = file.metadata()?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || !(metadata.is_dir() || metadata.is_file())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "connector access requires a regular file or directory",
        ));
    }
    Ok(file)
}

fn identity(file: &File) -> io::Result<FileIdentity> {
    let info = winapi_util::file::information(file)?;
    let created = info
        .creation_time()
        .filter(|_| info.file_index() != 0)
        .ok_or_else(|| io::Error::other("could not identify the connector grant target"))?;
    Ok(FileIdentity {
        volume: info.volume_serial_number(),
        index: info.file_index(),
        created,
    })
}

fn os_error(value: u32) -> io::Error {
    io::Error::from_raw_os_error(i32::from_ne_bytes(value.to_ne_bytes()))
}

fn sid_words(sid: &str) -> io::Result<Vec<u32>> {
    fn invalid_sid() -> io::Error {
        io::Error::new(io::ErrorKind::InvalidInput, "expected an AppContainer SID")
    }
    let tail = sid.strip_prefix("S-1-15-").ok_or_else(invalid_sid)?;
    // Keep the SID aligned, with revision and subauthority count in the
    // first word and the six-byte application package authority set to 15.
    let mut words = vec![0, u32::from_le_bytes([0, 0, 0, 15])];
    for sub_authority in tail.split('-') {
        if words.len() == 17 {
            return Err(invalid_sid());
        }
        words.push(sub_authority.parse().map_err(|_| invalid_sid())?);
    }
    if words.len() < 4 || words[2] != 2 {
        return Err(invalid_sid());
    }
    let count = u8::try_from(words.len() - 2).map_err(|_| invalid_sid())?;
    words[0] = u32::from_le_bytes([1, count, 0, 0]);
    Ok(words)
}

#[test]
fn revocation_follows_the_open_object_after_a_rename() {
    use std::fs;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history");
    let moved = directory.path().join("moved");
    fs::write(&path, "original").unwrap();
    let (profile, _name) = super::OwnedProfile::create(&directory.path().join("profiles")).unwrap();
    let sid = profile.get().sid_string().unwrap();
    let target = GrantTarget::open(&path).unwrap();
    target.grant_read(&sid).unwrap();
    fs::rename(&path, &moved).unwrap();
    fs::write(&path, "replacement").unwrap();

    let mut words = sid_words(&sid).unwrap();
    let raw = words.as_mut_ptr().cast();
    let replacement = GrantTarget::open(&path).unwrap();
    let observe = |target: &GrantTarget| {
        target
            .acl()
            .unwrap()
            .get(raw, Some(AceType::AccessAllow))
            .unwrap()
    };
    assert!(!observe(&GrantTarget::open(&moved).unwrap()).is_empty());
    assert!(observe(&replacement).is_empty());
    target.revoke_read(&sid).unwrap();
    assert!(observe(&target).is_empty());
    assert!(observe(&replacement).is_empty());
    assert_eq!(fs::read_to_string(moved).unwrap(), "original");
    assert_eq!(fs::read_to_string(path).unwrap(), "replacement");
}
