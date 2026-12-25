//! Unpacks a downloaded VLO tool into its own empty folder, runs it once on one
//! drive and collects the files it wrote. Only tools that read a drive are listed.
use crate::folder::real_path;
use serde_json::{json, Value};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) struct RunTool {
    pub key: &'static str,
    exe: &'static str,
    libraries: &'static [&'static str],
    /// The tool saves the drive's identify page, so its results can be matched by serial number.
    saves_identify: bool,
    /// The drive connections the tool can read.
    buses: &'static [&'static str],
}

const NVME: &[&str] = &["NVMe"];
/// The SATA tools also reach drives behind many USB to SATA adapters.
const SATA: &[&str] = &["SATA", "ATA", "USB"];
const USB: &[&str] = &["USB"];

const fn single(key: &'static str, exe: &'static str, buses: &'static [&'static str]) -> RunTool {
    RunTool { key, exe, libraries: &[], saves_identify: false, buses }
}

const RUN_TOOLS: [RunTool; 12] = [
    RunTool {
        key: "phison_nvme_flash_id2",
        exe: "phison_nvme_flash_id2.exe",
        libraries: &["phison_nvme_flash_id2.dll", "phison_nvme_flash_id4p.dll", "msvcp100.dll", "msvcr100.dll"],
        saves_identify: true,
        buses: NVME,
    },
    single("smi_nvme_flash_id", "smi_nvme_flash_id.exe", NVME),
    single("maxio_nvme_fid", "maxio_nvme_fid.exe", NVME),
    single("rtl_nvme_flash_id", "rtl_nvme_flash_id.exe", NVME),
    single("innogrit_nvme_flash_id", "innogrit_nvme_flash_id.exe", NVME),
    single("tenafe_nvme_flash_id", "tenafe_nvme_flash_id.exe", NVME),
    single("mv1160_flash_id", "mv1160_flash_id.exe", NVME),
    single("phison_flash_id", "phison_flash_id.exe", SATA),
    single("rtl_flash_id", "rtl_flash_id.exe", SATA),
    single("jm_id", "jm_id.exe", SATA),
    single("phison_usb_pssd_flash_id", "phison_usb_pssd_flash_id.exe", USB),
    single("smi_pssd_flash_id", "smi_pssd_flash_id.exe", USB),
];

/// What the tool prints on screen. Kept in the run folder for troubleshooting.
const CONSOLE_FILE: &str = "console.txt";
const FILE_LIMIT: u64 = 1024 * 1024;
const PROGRAM_LIMIT: u64 = 8 * 1024 * 1024;

pub(crate) fn find(key: &str) -> Option<&'static RunTool> {
    RUN_TOOLS.iter().find(|tool| tool.key == key)
}

impl RunTool {
    pub(crate) fn reads(&self, bus: &str) -> bool {
        self.buses.iter().any(|known| known.eq_ignore_ascii_case(bus))
    }

    /// The SATA tool unlocks an S11 controller before it reads. SSID starts it only when the firmware names another
    /// Phison controller: S5F, S8F, S9F or SAF (S10). A USB adapter can hide the name, and then the drive could be an S11.
    pub(crate) fn suits(&self, firmware: &str) -> bool {
        let firmware = firmware.trim().to_ascii_uppercase();
        self.key != "phison_flash_id" || ["S5F", "S8F", "S9F", "SAF"].iter().any(|start| firmware.starts_with(start))
    }

    fn programs(&self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.exe).chain(self.libraries.iter().copied())
    }
}

#[link(name = "advapi32")]
extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: *const u16, revision: u32, descriptor: *mut *mut c_void, size: *mut u32) -> i32;
    fn GetSecurityInfo(object: *mut c_void, kind: i32, wanted: u32, owner: *mut *mut c_void, group: *mut *mut c_void, dacl: *mut *mut c_void, sacl: *mut *mut c_void, descriptor: *mut *mut c_void) -> u32;
    fn ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor: *mut c_void, revision: u32, wanted: u32, text: *mut *mut u16, length: *mut u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateDirectoryW(path: *const u16, attributes: *const SecurityAttributes) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}
#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

/// Administrators own the folder. They and Windows may change it, signed-in users may only read it.
const LOCKED_FOLDER: &str = "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1200a9;;;IU)";

/// Makes a new folder that only administrators can change, because its program runs with
/// administrator rights. While the returned handle is open, nobody can rename or replace the folder.
/// Use only the returned path: it has no links in it that could be pointed elsewhere during a run.
pub(crate) fn locked_folder(dir: &Path) -> Result<(std::fs::File, PathBuf), String> {
    let failed = || "The run folder could not be made.".to_string();
    let wide = |text: &std::ffi::OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (rules, path) = (wide(LOCKED_FOLDER.as_ref()), wide(dir.as_os_str()));
    let mut descriptor = std::ptr::null_mut();
    let made = unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(rules.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) == 0 {
            return Err(failed());
        }
        let attributes = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32, descriptor, inherit: 0 };
        let made = CreateDirectoryW(path.as_ptr(), &attributes);
        LocalFree(descriptor);
        made
    };
    if made == 0 {
        return Err(failed());
    }
    open_locked_folder(dir)
}

/// Opens a folder made by `locked_folder` and refuses it if its owner or permissions differ.
fn open_locked_folder(dir: &Path) -> Result<(std::fs::File, PathBuf), String> {
    let failed = || "The run folder could not be made.".to_string();
    // Sharing without delete blocks a rename. The flags open a folder and never follow a link.
    let folder = std::fs::OpenOptions::new().read(true).share_mode(3).custom_flags(0x0220_0000).open(dir).map_err(|_| failed())?;
    let kind = folder.metadata().map_err(|_| failed())?.file_attributes();
    if kind & 0x10 == 0 || kind & 0x400 != 0 || folder_rules(&folder).as_deref() != Some(LOCKED_FOLDER) {
        return Err(failed());
    }
    let real = real_path(&folder).ok_or_else(failed)?;
    Ok((folder, real))
}

/// The owner and permissions of an open folder, in the same text form as `LOCKED_FOLDER`.
fn folder_rules(folder: &std::fs::File) -> Option<String> {
    let (mut descriptor, mut text, mut length, none) = (std::ptr::null_mut(), std::ptr::null_mut(), 0u32, std::ptr::null_mut());
    unsafe {
        // 1 is a file object. 5 asks for the owner and the permissions.
        if GetSecurityInfo(folder.as_raw_handle() as *mut c_void, 1, 5, none, none, none, none, &mut descriptor) != 0 {
            return None;
        }
        let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, 1, 5, &mut text, &mut length) != 0;
        let rules = ok.then(|| String::from_utf16_lossy(std::slice::from_raw_parts(text, length as usize)).trim_end_matches('\0').to_string());
        LocalFree(text as *mut c_void);
        LocalFree(descriptor);
        rules
    }
}

/// Copies a downloaded archive only if its size and SHA-256 are the known ones.
/// The check is done in memory, so a file that fails it is never written anywhere.
pub(crate) fn copy_verified(source: &Path, target: &Path, size: u64, sha256: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(source)
        .and_then(|file| file.take(size + 1).read_to_end(&mut data))
        .map_err(|_| "Download the tool first.".to_string())?;
    let digest: String = Sha256::digest(&data).iter().map(|byte| format!("{byte:02x}")).collect();
    if data.len() as u64 != size || digest != sha256 {
        return Err("The downloaded tool does not match the known copy.".to_string());
    }
    std::fs::write(target, data).map_err(|_| "The tool could not be unpacked.".to_string())
}

/// Extracts only the program and its libraries. Everything else in the archive is skipped.
pub(crate) fn unpack(archive: &Path, tool: &RunTool, dir: &Path) -> Result<(), String> {
    let failed = |_| "The tool could not be unpacked.".to_string();
    let mut found = 0;
    let mut open = unrar::Archive::new(archive).open_for_processing().map_err(failed)?;
    while let Some(header) = open.read_header().map_err(failed)? {
        let entry = header.entry();
        let name = entry.filename.to_str().and_then(|name| tool.programs().find(|want| want.eq_ignore_ascii_case(name)));
        open = match name {
            Some(name) if entry.is_file() && entry.unpacked_size <= PROGRAM_LIMIT && !dir.join(name).exists() => {
                found += 1;
                header.extract_to(dir.join(name)).map_err(failed)?
            }
            _ => header.skip().map_err(failed)?,
        };
    }
    if found != tool.programs().count() {
        return Err("The tool's archive is missing a file.".to_string());
    }
    Ok(())
}

/// Runs the tool once and waits for it. It is never stopped early, because that could leave
/// the drive's controller in an unknown state. The exit code is ignored: good runs return 1.
pub(crate) fn launch(tool: &RunTool, dir: &Path, disk_number: u64) -> Result<(), String> {
    let failed = |_| "The tool could not be started.".to_string();
    let console = std::fs::File::create_new(dir.join(CONSOLE_FILE)).map_err(failed)?;
    let errors = console.try_clone().map_err(failed)?;
    Command::new(dir.join(tool.exe))
        // "y" turns off the tool's closing "press any key" prompt.
        .arg(format!("{disk_number}y"))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(console)
        .stderr(errors)
        .creation_flags(0x0800_0000)
        .status()
        .map_err(failed)?;
    Ok(())
}

/// Reads the files a run left behind and checks that they describe the chosen drive.
pub(crate) fn collect(tool: &RunTool, dir: &Path, model: &str, identify: &[u8]) -> Result<Vec<Value>, String> {
    let unreadable = |_| "The tool's files could not be read.".to_string();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let meta = entry.metadata().map_err(unreadable)?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let ours = name == CONSOLE_FILE || tool.programs().any(|program| program.eq_ignore_ascii_case(&name));
        if ours || !meta.is_file() || meta.len() == 0 || meta.len() > FILE_LIMIT {
            continue;
        }
        files.push((name, std::fs::read(entry.path()).map_err(unreadable)?));
    }
    if files.is_empty() {
        return Err("The tool saved no results for this drive.".to_string());
    }
    // Bytes 4 to 71 of the identify page hold the serial number, model and firmware.
    let same_drive = if tool.saves_identify {
        let saved = files.iter().find(|(name, _)| name.eq_ignore_ascii_case("nvme_id.bin"));
        saved.is_some_and(|(_, page)| page.len() >= 72 && identify.len() >= 72 && page[4..72] == identify[4..72])
    } else {
        // USB tools print the adapter's maker and product with other spacing, so only letters and digits count.
        let plain = |text: &[u8]| text.iter().filter(|byte| byte.is_ascii_alphanumeric()).map(u8::to_ascii_lowercase).collect::<Vec<u8>>();
        let model = plain(model.as_bytes());
        model.len() >= 4 && files.iter().any(|(_, data)| {
            data.split(|byte| *byte == b'\n').any(|line| plain(line).windows(model.len()).any(|part| part == model))
        })
    };
    if !same_drive {
        return Err("The tool's results could not be matched to this drive, so they are not shown.".to_string());
    }
    files.sort();
    Ok(files.into_iter().map(|(name, data)| json!({"name": name, "data": data})).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("ssid-tool-run-{}-{name}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            Folder(path)
        }
        fn put(&self, name: &str, data: &[u8]) {
            std::fs::write(self.0.join(name), data).unwrap();
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn identify(serial: u8) -> Vec<u8> {
        let mut page = vec![b' '; 4096];
        page[4..24].fill(serial);
        page
    }

    #[test]
    fn only_reading_tools_can_run() {
        for key in ["nvme-se", "s11-flasher", "repairs10", "smi_nvme_drv", "rr140209", ""] {
            assert!(find(key).is_none(), "{key}");
        }
        assert!(find("phison_nvme_flash_id2").is_some());
    }

    #[test]
    fn a_run_uses_its_own_folder_and_only_the_disk_number() {
        // cmd.exe stands in for the tool: "7y" is not a switch, so it reads the empty input and ends.
        let folder = Folder::new("launch");
        let root = std::env::var("SystemRoot").unwrap();
        std::fs::copy(Path::new(&root).join(r"System32\cmd.exe"), folder.0.join("stand-in.exe")).unwrap();
        let tool = single("stand-in", "stand-in.exe", NVME);
        launch(&tool, &folder.0, 7).unwrap();
        let shown = String::from_utf8_lossy(&std::fs::read(folder.0.join(CONSOLE_FILE)).unwrap()).to_lowercase();
        assert!(shown.contains(&folder.0.file_name().unwrap().to_str().unwrap().to_lowercase()), "{shown}");
        assert!(launch(&tool, &folder.0, 7).is_err(), "a used folder must be refused");
    }

    #[test]
    fn results_from_another_drive_are_refused() {
        let folder = Folder::new("drive");
        let tool = find("phison_nvme_flash_id2").unwrap();
        folder.put("phison_nvme_flash_id2.exe", b"program");
        folder.put(CONSOLE_FILE, b"text");
        folder.put("phison_nvme_flash_id.txt", b"");
        assert!(collect(tool, &folder.0, "", &identify(b'A')).unwrap_err().contains("no results"));
        folder.put("e12_sysinfo.bin", b"page");
        assert!(collect(tool, &folder.0, "", &identify(b'A')).is_err(), "no identify page");
        folder.put("nvme_id.bin", &identify(b'A'));
        assert!(collect(tool, &folder.0, "", &identify(b'B')).is_err());
        let files = collect(tool, &folder.0, "", &identify(b'A')).unwrap();
        let names: Vec<_> = files.iter().map(|file| file["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["e12_sysinfo.bin", "nvme_id.bin"]);
    }

    #[test]
    fn text_reports_must_name_the_drive() {
        let folder = Folder::new("model");
        let tool = find("smi_nvme_flash_id").unwrap();
        folder.put("smi_nvme_flash_id.txt", b"Model     : INTEL SSD   \r\n");
        assert!(collect(tool, &folder.0, "OTHER SSD", &[]).is_err());
        assert!(collect(tool, &folder.0, " ", &[]).is_err());
        assert_eq!(collect(tool, &folder.0, "INTEL SSD", &[]).unwrap().len(), 1);
        folder.put("smi_nvme_flash_id.txt", b"Model(usb) : SP      /DS72            \r\n");
        assert_eq!(collect(tool, &folder.0, "SP DS72", &[]).unwrap().len(), 1);
        assert!(collect(tool, &folder.0, "SP DS75", &[]).is_err());
    }

    #[test]
    fn each_tool_reads_only_its_own_connections() {
        let reads = |key: &str, bus: &str| find(key).unwrap().reads(bus);
        assert!(reads("smi_nvme_flash_id", "NVMe") && !reads("smi_nvme_flash_id", "USB"));
        assert!(reads("phison_flash_id", "SATA") && reads("phison_flash_id", "USB") && !reads("phison_flash_id", "NVMe"));
        assert!(reads("smi_pssd_flash_id", "USB") && !reads("smi_pssd_flash_id", "SATA"));
        assert!(reads("jm_id", "SATA") && reads("jm_id", "USB") && !reads("jm_id", "NVMe"));
        assert!(find("jm_fid").is_none(), "it loads a program into the drive");
        assert!(find("mv1120_flash_id").is_none(), "it unlocks the drive");
        let sata = find("phison_flash_id").unwrap();
        assert!(sata.suits("SAFM01.3") && sata.suits("S9FM02.1") && !sata.suits("SBFM61.2") && !sata.suits(" sbfk71e0"));
        assert!(!sata.suits("") && !sata.suits("0"), "a USB adapter can hide an S11");
        assert!(find("jm_id").unwrap().suits("SBFM61.2"));
    }

    #[test]
    fn only_the_known_archive_is_copied() {
        let folder = Folder::new("copy");
        let (from, to) = (folder.0.join("a.rar"), folder.0.join("b.rar"));
        let known = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(copy_verified(&from, &to, 3, known).is_err());
        for bad in ["abd", "ab", "abcd"] {
            folder.put("a.rar", bad.as_bytes());
            assert!(copy_verified(&from, &to, 3, known).is_err(), "{bad}");
            assert!(!to.exists());
        }
        folder.put("a.rar", b"abc");
        copy_verified(&from, &to, 3, known).unwrap();
        assert_eq!(std::fs::read(to).unwrap(), b"abc");
    }

    #[test]
    #[ignore = "needs administrator rights"]
    fn run_folder_is_locked() {
        let base = Folder::new("locked");
        let dir = base.0.join("run");
        // Reached through a link, which is then pointed at another folder.
        let (link, other) = (base.0.join("link"), base.0.join("other"));
        std::fs::create_dir(&other).unwrap();
        let point = |to: &Path| {
            let _ = std::fs::remove_dir(&link);
            assert!(Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(&link).arg(to).output().unwrap().status.success());
        };
        point(&base.0);
        let (lock, real) = locked_folder(&link.join("run")).unwrap();
        point(&other);
        assert!(!link.join("run").exists());
        assert_eq!(real.canonicalize().unwrap(), dir.canonicalize().unwrap());
        assert!(!real.to_string_lossy().contains("link"));
        let dir = real;
        // A folder administrators own but others may change, as many installers leave behind.
        let loose = base.0.join("loose");
        std::fs::create_dir(&loose).unwrap();
        assert!(Command::new("icacls").arg(&loose).args(["/setowner", "*S-1-5-32-544"]).output().unwrap().status.success());
        assert!(open_locked_folder(&loose).is_err(), "loose permissions must be refused");
        let root = std::env::var("SystemRoot").unwrap();
        let rules = Command::new(Path::new(&root).join(r"System32\icacls.exe")).arg(&dir).output().unwrap();
        println!("{}", String::from_utf8_lossy(&rules.stdout));
        std::fs::copy(Path::new(&root).join(r"System32\cmd.exe"), dir.join("stand-in.exe")).unwrap();
        launch(&single("stand-in", "stand-in.exe", NVME), &dir, 7).unwrap();
        assert!(dir.join(CONSOLE_FILE).exists());
        // A program without administrator rights must not be able to add or change files.
        std::fs::write(std::env::temp_dir().join("ssid-locked-path.txt"), dir.to_str().unwrap()).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(12));
        assert!(!dir.join("planted.dll").exists());
        drop(lock);
    }

    /// Compares every runnable tool with a copy unpacked by another program.
    /// Set SSID_VLO_RAR to the folder of archives and SSID_VLO_UNPACKED to the unpacked folders.
    #[test]
    #[ignore = "needs the downloaded archives"]
    fn unpacked_programs_match_a_second_unpacker() {
        let (rar, unpacked) = (std::env::var("SSID_VLO_RAR").unwrap(), std::env::var("SSID_VLO_UNPACKED").unwrap());
        for tool in &RUN_TOOLS {
            let folder = Folder::new(tool.key);
            unpack(&Path::new(&rar).join(format!("{}.rar", tool.key)), tool, &folder.0).unwrap();
            let wanted: Vec<_> = tool.programs().collect();
            assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), wanted.len());
            for name in wanted {
                let copy = std::fs::read(Path::new(&unpacked).join(tool.key).join(name)).unwrap();
                assert!(std::fs::read(folder.0.join(name)).unwrap() == copy, "{name}");
            }
        }
    }
}
