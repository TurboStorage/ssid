//! Folders SSID writes to. SSID may run as administrator while its data folder belongs to the user, so a
//! folder is opened and held in place first: a link planted there cannot send a write or a delete elsewhere.
use std::fs::File;
use std::path::{Path, PathBuf};

/// A folder that is not a link and that nobody can rename or replace while this value lives.
pub struct Held {
    #[cfg_attr(not(windows), allow(dead_code))]
    open: Vec<File>,
    path: PathBuf,
}

const FAILED: &str = "SSID's data folder cannot be used.";

impl Held {
    /// Where the folder really is. Use only this path while writing.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A folder inside this one, made when it is missing and held the same way.
    pub fn inside(mut self, name: &str) -> Result<Held, String> {
        if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
            return Err(FAILED.to_string());
        }
        let next = open(&self.path.join(name))?;
        self.open.extend(next.open);
        self.path = next.path;
        Ok(self)
    }

    /// A new file in this folder. It fails when the name is taken, and a link never leads it elsewhere.
    pub fn create(&self, name: &str) -> std::io::Result<File> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, OPEN_LINK_ITSELF);
        options.open(self.path.join(name))
    }
}

/// Holds the folder, making it first when it is missing.
pub fn hold(dir: &Path) -> Result<Held, String> {
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|_| FAILED.to_string())?;
    }
    open(dir)
}

#[cfg(windows)]
const OPEN_LINK_ITSELF: u32 = 0x0020_0000;

fn open(dir: &Path) -> Result<Held, String> {
    let failed = |_| FAILED.to_string();
    match std::fs::create_dir(dir) {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(FAILED.to_string()),
        _ => {}
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        // Sharing without delete blocks a rename. The flags open a folder and never follow a link.
        let folder = std::fs::OpenOptions::new().read(true).share_mode(3).custom_flags(0x0200_0000 | OPEN_LINK_ITSELF).open(dir).map_err(failed)?;
        let kind = folder.metadata().map_err(failed)?.file_attributes();
        if kind & 0x10 == 0 || kind & 0x400 != 0 {
            return Err(FAILED.to_string());
        }
        let path = real_path(&folder).ok_or(FAILED)?;
        // An empty folder could still be turned into a link while it is open. This file keeps it from being empty.
        // Its own real place shows whether that happened before it was made. It deletes itself when it is closed.
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let name = format!(".held-{}-{}", std::process::id(), COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let guard = std::fs::OpenOptions::new().access_mode(0x4001_0000).write(true).create_new(true).share_mode(0)
            .custom_flags(0x0400_0000 | OPEN_LINK_ITSELF).open(path.join(&name)).map_err(failed)?;
        let still = folder.metadata().map_err(failed)?.file_attributes() & 0x400 == 0;
        if !still || real_path(&guard) != Some(path.join(&name)) {
            return Err(FAILED.to_string());
        }
        Ok(Held { open: vec![guard, folder], path })
    }
    #[cfg(not(windows))]
    {
        if !std::fs::symlink_metadata(dir).map_err(failed)?.is_dir() {
            return Err(FAILED.to_string());
        }
        Ok(Held { open: Vec::new(), path: std::fs::canonicalize(dir).map_err(failed)? })
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetFinalPathNameByHandleW(file: *mut std::ffi::c_void, path: *mut u16, length: u32, flags: u32) -> u32;
}

/// Where an open file or folder really is, with every link resolved. Only places on a drive letter are accepted.
#[cfg(windows)]
pub(crate) fn real_path(folder: &File) -> Option<PathBuf> {
    use std::os::windows::io::AsRawHandle;
    let mut buffer = vec![0u16; 32768];
    let length = unsafe { GetFinalPathNameByHandleW(folder.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, 0) } as usize;
    let path = String::from_utf16(buffer.get(..length).filter(|path| !path.is_empty())?).ok()?;
    let path = path.strip_prefix(r"\\?\")?;
    (path.as_bytes().get(1..3) == Some(br":\")).then(|| PathBuf::from(path))
}

/// True for a link, a junction and anything that cannot be looked at.
pub fn is_link(path: &Path) -> bool {
    let Ok(info) = std::fs::symlink_metadata(path) else { return true };
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&info) & 0x400 != 0 {
        return true;
    }
    info.is_symlink()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ssid-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }
    fn link(at: &Path, to: &Path) {
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap().status.success());
        #[cfg(not(windows))]
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[test]
    fn a_link_in_place_of_the_folder_is_refused() {
        let base = scratch("held-link");
        let (elsewhere, planted) = (base.join("elsewhere"), base.join("data"));
        std::fs::create_dir_all(&elsewhere).unwrap();
        link(&planted, &elsewhere);
        assert!(is_link(&planted) && !is_link(&elsewhere) && is_link(&base.join("missing")));
        assert!(hold(&planted).is_err());
        assert!(hold(&base).unwrap().inside("data").is_err());
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        std::fs::remove_dir(&planted).or_else(|_| std::fs::remove_file(&planted)).unwrap();
        std::fs::remove_dir_all(base).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn an_empty_folder_cannot_become_a_link_while_it_is_held() {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        #[link(name = "kernel32")]
        extern "system" {
            fn DeviceIoControl(file: *mut std::ffi::c_void, code: u32, input: *mut std::ffi::c_void, size: u32, out: *mut std::ffi::c_void, room: u32, used: *mut u32, wait: *mut std::ffi::c_void) -> i32;
        }
        // Turns a folder into a junction to C:\Windows\Temp, as another program of the same user could.
        let turn = |dir: &Path| {
            let target: Vec<u8> = r"\??\C:\Windows\Temp".encode_utf16().flat_map(u16::to_le_bytes).collect();
            let names = target.len() as u16;
            let mut data = 0xA000_0003u32.to_le_bytes().to_vec();
            for part in [names + 12, 0, 0, names, names + 2, 0] {
                data.extend(part.to_le_bytes());
            }
            data.extend(&target);
            data.extend([0; 4]);
            let folder = std::fs::OpenOptions::new().access_mode(0x100).share_mode(7).custom_flags(0x0220_0000).open(dir).unwrap();
            unsafe { DeviceIoControl(folder.as_raw_handle(), 0x0009_00A4, data.as_mut_ptr().cast(), data.len() as u32, std::ptr::null_mut(), 0, &mut 0, std::ptr::null_mut()) != 0 }
        };
        let base = scratch("held-turn");
        let dir = base.join("data");
        let held = hold(&dir).unwrap();
        assert!(!turn(&dir));
        drop(held);
        assert!(turn(&dir), "the check itself must work on a folder that is not held");
        assert!(hold(&dir).is_err());
        std::fs::remove_dir(&dir).unwrap();
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_held_folder_stays_in_place_and_names_cannot_leave_it() {
        let base = scratch("held");
        let held = hold(&base.join("data")).unwrap().inside("models").unwrap();
        assert!(held.path().ends_with("models") && held.path().is_dir());
        std::fs::File::create(held.path().join("a")).unwrap();
        assert!(held.create("a").is_err());
        #[cfg(windows)]
        assert!(std::fs::rename(base.join("data"), base.join("moved")).is_err());
        assert!(std::fs::read_dir(held.path().parent().unwrap()).unwrap().count() >= 1);
        drop(held);
        assert_eq!(std::fs::read_dir(base.join("data")).unwrap().count(), 1);
        for name in ["..", "a/b", "a\\b", "c:x", ""] {
            assert!(hold(&base).unwrap().inside(name).is_err(), "{name}");
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
