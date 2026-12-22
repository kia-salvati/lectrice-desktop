//! Linux: memory from `/proc/meminfo`, the host name, and files only the user can read (mode 0600 in a 0700 folder).

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::platform::helper::{MemoryInfo, OpenedKey, SystemMemory};

pub(super) const MEMINFO: &str = "/proc/meminfo";
const HOSTNAME: &str = "/proc/sys/kernel/hostname";
const TOTAL_KEY: &str = "MemTotal";
const AVAILABLE_KEY: &str = "MemAvailable";
const KIB: u64 = 1024;
const PRIVATE_FILE_MODE: u32 = 0o600;
const PRIVATE_DIR_MODE: u32 = 0o700;
const TEMP_EXTENSION: &str = "tmp";
/// From `<fcntl.h>`, the same on x86-64 and arm64.
const O_NONBLOCK: i32 = 0o4000;

pub struct ProcMemory {
    meminfo: PathBuf,
}

impl ProcMemory {
    pub fn new() -> Self {
        Self { meminfo: MEMINFO.into() }
    }
}

impl Default for ProcMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemMemory for ProcMemory {
    fn read(&self) -> Option<MemoryInfo> {
        parse_meminfo(&fs::read_to_string(&self.meminfo).ok()?)
    }
}

pub fn parse_meminfo(meminfo: &str) -> Option<MemoryInfo> {
    Some(MemoryInfo { total_bytes: meminfo_bytes(meminfo, TOTAL_KEY)?, available_bytes: meminfo_bytes(meminfo, AVAILABLE_KEY)? })
}

pub(super) fn meminfo_bytes(meminfo: &str, key: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name == key).then(|| value.trim().trim_end_matches("kB").trim().parse::<u64>().ok()).flatten().map(|kib| kib * KIB)
    })
}

pub fn host_name() -> Option<String> {
    fs::read_to_string(HOSTNAME).ok()
}

/// Linux lets a file be moved or deleted while it is open; a network or Windows-formatted drive may still refuse for a
/// moment.
pub fn is_file_in_use(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy | io::ErrorKind::DirectoryNotEmpty)
}

/// Whether looking at `path` is harmless. Linux tells devices and pipes apart without opening them.
pub fn may_name_a_file(_path: &Path) -> bool {
    true
}

/// For reading. A pipe that took a file's place would otherwise wait for someone to write into it.
pub fn open_without_waiting(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(path)
}

/// Creates the folder (and its parents) and makes it the user's only.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(PRIVATE_DIR_MODE).create(dir)?;
    fs::set_permissions(dir, Permissions::from_mode(PRIVATE_DIR_MODE))
}

/// The key as it goes into its file. Linux has no per-user wrapping service that is always there (a keyring needs a
/// desktop session), so the file's mode is the protection: 0600 in a 0700 folder.
pub fn seal_key<const N: usize>(private: &[u8; N]) -> Vec<u8> {
    private.to_vec()
}

/// The key from its file; `None` unless it is exactly a key.
pub fn open_key<const N: usize>(stored: &[u8]) -> Option<OpenedKey<N>> {
    Some(OpenedKey { private: stored.try_into().ok()?, sealed: true })
}

/// Makes an existing file readable and writable by the user only.
pub fn make_private_file(path: &Path) -> io::Result<()> {
    fs::set_permissions(path, Permissions::from_mode(PRIVATE_FILE_MODE))
}

/// Written to a new 0600 file next to it, flushed, then renamed over it: never half a file, never readable by others.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(TEMP_EXTENSION);
    match fs::remove_file(&temp) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = OpenOptions::new().write(true).create_new(true).mode(PRIVATE_FILE_MODE).open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_gives_total_and_available_bytes() {
        let meminfo = "MemTotal:       14028316 kB\nMemFree:          408608 kB\nMemAvailable:    3139004 kB\n";

        assert_eq!(parse_meminfo(meminfo), Some(MemoryInfo { total_bytes: 14_028_316 * 1024, available_bytes: 3_139_004 * 1024 }));
        assert_eq!(parse_meminfo("MemTotal: 10 kB\n"), None);
    }

    #[test]
    fn private_files_and_folders_are_the_users_only() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("link");
        let file = dir.join("identity.key");

        create_private_dir(&dir).unwrap();
        write_private_file(&file, b"one").unwrap();
        write_private_file(&file, b"two").unwrap();

        assert_eq!(fs::read(&file).unwrap(), b"two");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, PRIVATE_FILE_MODE);
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, PRIVATE_DIR_MODE);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left behind");
    }

    #[test]
    fn an_existing_folder_is_made_private() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("link");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, Permissions::from_mode(0o755)).unwrap();

        create_private_dir(&dir).unwrap();

        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, PRIVATE_DIR_MODE);
    }
}
