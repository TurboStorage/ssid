//! The buttons for what each controller maker keeps for itself: flash IDs, erase counts, bad blocks and more. The commands and
//! what they mean are in the crate `maker-reads`. This file knows which drive they go to and how each system sends them. A check
//! never starts one of these reads, and one press starts one run.
use crate::{press, CachedIdentity};
use maker_reads::{Ata, Bus, Command, Data, Drive, Fault, Nvme, Recipe, Reply, Wire, RECIPES};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::HashMap;
use std::io::Write;
use std::sync::Mutex;

/// The name of a run for the helper with administrator rights.
pub const ASKED: &str = "maker:";
/// The question which runs there are for a drive.
pub const LIST: &str = "maker-reads";
/// Stands behind that name when the drive does not look like one of this maker, and the person said yes to that.
pub const SURE: &str = ":sure";

/// The raw pages of the last run of each kind for each drive. They can name the drive's serial number, so the page never gets them.
static PAGES: Mutex<Option<HashMap<(String, String), Kept>>> = Mutex::new(None);

#[derive(Clone, Default)]
struct Kept {
    controller: String,
    pages: Vec<(String, Vec<u8>)>,
}

fn suits(recipe: &Recipe, identity: &CachedIdentity) -> bool {
    match recipe.bus {
        Bus::Nvme => identity.sees_controller(),
        // A SATA drive can also sit in a USB adapter.
        Bus::Sata => !identity.sees_controller(),
        // An adapter can be asked whatever is in it. One that is known to be of another maker takes these commands for others.
        Bus::Usb if recipe.asks_adapter() => identity.bus == "USB" && identity.adapter.is_none_or(|maker| maker == recipe.maker),
        Bus::Usb => identity.bus == "USB" && identity.inner.is_none(),
    }
}

/// Whether the drive, or the adapter for a read that asks it, is known to be of this maker.
fn made_for(recipe: &Recipe, identity: &CachedIdentity, drive: &Drive) -> bool {
    if recipe.asks_adapter() { identity.adapter == Some(recipe.maker) } else { (recipe.fits)(drive) }
}

fn known(identity: &CachedIdentity) -> Drive {
    let pci = identity.inner.as_ref().map(|inner| (inner.vendor, 0)).or_else(|| crate::valid_pci(&identity.pci_controller)).unwrap_or_default();
    Drive { pci, model: identity.model.trim().to_string(), firmware: identity.firmware.trim().to_string(), ..Drive::default() }
}

/// Every run that can be chosen for a drive, those made for its controller first.
pub fn offers(identity: &CachedIdentity) -> Vec<Value> {
    let drive = known(identity);
    let mut offers: Vec<(bool, Value)> = RECIPES.iter().filter(|recipe| suits(recipe, identity)).map(|recipe| {
        let fits = made_for(recipe, identity, &drive);
        (fits, json!({"found": (!fits).then(|| found_controller(recipe, identity, &drive)), "id": recipe.id, "maker": recipe.maker, "chips": recipe.chips, "sends": recipe.line(), "fits": fits}))
    }).collect();
    offers.sort_by_key(|(fits, _)| !fits);
    offers.into_iter().map(|(_, offer)| offer).collect()
}

/// What SSID knows about the controller, for a read that was not made for it.
fn found_controller(recipe: &Recipe, identity: &CachedIdentity, drive: &Drive) -> String {
    if recipe.asks_adapter() {
        return "The number of this USB adapter does not tell SSID who made its chip.".to_string();
    }
    let number = if drive.pci == (0, 0) { String::new() } else { format!(" ({:04X}:{:04X})", drive.pci.0, drive.pci.1) };
    let known = RECIPES.iter().find(|other| other.maker != "Any maker" && other.bus == recipe.bus && !other.asks_adapter() && made_for(other, identity, drive));
    match (known, ssid_service::controller_maker(drive.pci)) {
        (Some(other), _) if other.maker == recipe.maker => format!("This drive has a controller from {}{number}, but not one that this read was made for.", recipe.maker),
        (Some(other), _) => format!("This drive has a controller from {}{number}, not from {}.", other.maker, recipe.maker),
        (None, Some(maker)) => format!("This drive's controller has a number of {maker}{number}, not one of {}.", recipe.maker),
        (None, None) if !number.is_empty() => format!("SSID does not know the maker of this drive's controller{number}. It is not a number of {}.", recipe.maker),
        (None, None) => "The drive does not say which controller it has.".to_string(),
    }
}

pub fn drive_behind(token: &str) -> Result<CachedIdentity, String> {
    crate::token_cache().lock().map_err(|_| "Controller read is unavailable.".to_string())?.get(token).cloned().ok_or_else(|| "Stale or unknown controller selection.".to_string())
}

/// One run after one press. An error means that nothing of the maker's was sent. `ask` is the name of a recipe, with `SURE` behind
/// it when the person was told that the drive does not look like one with this maker's controller, and wants it anyway.
#[cfg(any(windows, target_os = "linux"))]
pub fn read(token: &str, ask: &str) -> Result<Value, String> {
    let (id, sure) = ask.strip_suffix(SURE).map_or((ask, false), |id| (id, true));
    let _guard = crate::READ_LOCK.lock().map_err(|_| "Controller read is unavailable.".to_string())?;
    let identity = drive_behind(token)?;
    let recipe = maker_reads::recipe(id).filter(|recipe| suits(recipe, &identity)).ok_or("SSID has no such read for this drive.")?;
    let out = Cell::new(false);
    let mut drive = known(&identity);
    let mut adapter;
    let mut direct;
    let way: &mut dyn Wire = if identity.inner.is_some() && recipe.bus == Bus::Nvme {
        adapter = Adapter { drive: crate::open_drive(&identity)?, out: &out };
        &mut adapter
    } else {
        direct = way::open(&identity, &out)?;
        &mut direct
    };
    if recipe.bus == Bus::Nvme {
        // The drive says once more which one it is, on the way everything else takes.
        let (_info, page) = crate::read_and_revalidate(&identity)?;
        // On Linux the controller has a name of its own. On Windows it is reached through the disk.
        #[cfg(target_os = "linux")]
        if identity.inner.is_none() {
            crate::confirm_serial(&_info, &identity)?;
        }
        drive.identify = page;
    } else {
        crate::revalidate_identity(&identity)?;
        if recipe.bus == Bus::Sata {
            drive.identify = same_sata_drive(way, &drive)?;
        }
    }
    out.set(false);
    let warnings: Vec<String> = [(!made_for(recipe, &identity, &drive)).then(|| not_this_maker(recipe, &identity, &drive)), in_use(recipe, &identity)].into_iter().flatten().collect();
    if !sure && !warnings.is_empty() {
        return Ok(json!({"ok": false, "recipe": recipe.id, "maker": recipe.maker, "needsYes": true, "error": format!("Nothing was sent. {}", warnings.join(" "))}));
    }
    let ran = maker_reads::run(recipe, &drive, way);
    let still_there = crate::revalidate_identity(&identity);
    Ok(told(recipe, ran.found, ran.sent, out.get(), still_there, crate::captured_at_unix_seconds()))
}

/// A command that reads something on one maker's controller can do anything on another's, so nothing goes out before a second yes.
#[cfg(any(windows, target_os = "linux"))]
fn not_this_maker(recipe: &Recipe, identity: &CachedIdentity, drive: &Drive) -> String {
    let (one, whose) = if recipe.asks_adapter() { ("A chip", "the drive in it") } else { ("A controller", "it") };
    format!("{} {one} of another maker can do something else with these commands, and that can cost you the data on {whose}. What would go out: {}", found_controller(recipe, identity, drive), recipe.line())
}

/// The same for a read that can disturb a drive that is in use.
#[cfg(any(windows, target_os = "linux"))]
fn in_use(recipe: &Recipe, identity: &CachedIdentity) -> Option<String> {
    if !recipe.sends_data() && !recipe.asks_adapter() {
        return None;
    }
    let list = crate::run_fixed_identity_raw().unwrap_or_default();
    let row = list["disks"].as_array().into_iter().flatten().find(|row| crate::row_matches(row, identity));
    #[cfg(windows)]
    let volumes = u32::try_from(identity.disk_number).map_or(1, drive_routes::volumes_on);
    #[cfg(not(windows))]
    let volumes = 0;
    let use_of = use_of(row, volumes)?;
    let harm = if recipe.asks_adapter() {
        "If the adapter stops over a command, everything that runs from the drive in it stops with it. Close every program that uses it first."
    } else {
        "This read sends data to the controller or changes one of its settings. If the controller stops over it, everything that runs from this drive stops with it. Close every program that uses it first."
    };
    Some(format!("{use_of} {harm}"))
}

/// Who uses a drive, by its row in the list. Without a row nobody knows, and that counts as in use.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn use_of(row: Option<&Value>, volumes: usize) -> Option<String> {
    let Some(row) = row else { return Some("SSID could not find out whether the computer uses this drive.".to_string()) };
    if row["boot"] != false || row["system"] != false {
        return Some("The computer runs from this drive, or has the files on it that it starts from.".to_string());
    }
    let places: Vec<&str> = ["driveLetters", "mountPoints", "pools"].iter().flat_map(|key| row[*key].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
    let locked = row["encryptedVolumes"].as_array().is_some_and(|volumes| !volumes.is_empty());
    match (places.is_empty(), volumes > 0 || locked) {
        (false, _) => Some(format!("The computer is using this drive ({}).", places.join(", "))),
        (true, true) => Some("This drive has volumes that the computer knows.".to_string()),
        (true, false) => None,
    }
}

/// Asks a SATA drive for its name by the standard command, and compares it with the list.
#[cfg(any(windows, target_os = "linux"))]
fn same_sata_drive(way: &mut dyn Wire, listed: &Drive) -> Result<Vec<u8>, String> {
    let ask = Ata { registers: [0, 1, 0, 0, 0, 0xA0, 0xEC], data: Data::In(512), ..Ata::default() };
    let sector = way.send(&Command::Ata(ask)).map_err(|fault| match fault {
        Fault::Lost(why) if press::no_access(&why) => why,
        Fault::Refused(why) | Fault::Lost(why) => format!("The drive did not tell its name, so nothing else was sent. {why}"),
    })?.data;
    let said = drive_routes::ata::identity(&sector).ok_or("The drive did not name itself, so nothing else was sent.")?;
    // The list can cut a long name, or put the word ATA in front of it.
    let plain = |text: &str| text.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase();
    let (name, list) = (plain(&said.model), plain(listed.model.trim_start_matches("ATA ")));
    if list.is_empty() || !(name.starts_with(&list) || list.starts_with(&name)) {
        return Err("The drive has another name than the listed one, so nothing else was sent.".to_string());
    }
    Ok(sector)
}

/// The answer for the page, with the raw pages for the program itself.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn told(recipe: &Recipe, found: Result<maker_reads::Found, String>, commands: usize, out: bool, still_there: Result<(), String>, now: u64) -> Value {
    use base64::Engine;
    let mut answer = match (found, still_there) {
        (Ok(found), Ok(())) => {
            let mut answer = found.json();
            answer["raw"] = found.pages.iter().map(|(name, bytes)| json!([name, base64::engine::general_purpose::STANDARD.encode(bytes)])).collect();
            answer["ok"] = json!(true);
            answer
        }
        (Ok(_), Err(gone)) => json!({"ok": false, "error": gone}),
        (Err(why), _) if press::no_access(&why) => json!({"ok": false, "error": "This read needs administrator access.", "needsRights": true}),
        (Err(why), _) => json!({"ok": false, "error": why}),
    };
    answer["recipe"] = json!(recipe.id);
    answer["maker"] = json!(recipe.maker);
    answer["readAt"] = json!(now);
    answer["commands"] = json!(commands);
    press::told(answer, &Cell::new(out))
}

/// Takes the raw pages out of an answer and keeps them for saving.
fn keep_pages(token: &str, id: &str, answer: &mut Value) {
    use base64::Engine;
    let Some(raw) = answer.as_object_mut().and_then(|answer| answer.remove("raw")) else { return };
    let pages: Vec<(String, Vec<u8>)> = raw.as_array().into_iter().flatten().filter_map(|page| Some((page[0].as_str()?.to_string(), base64::engine::general_purpose::STANDARD.decode(page[1].as_str()?).ok()?))).collect();
    let kept = Kept { controller: answer["controller"].as_str().or(answer["maker"].as_str()).unwrap_or("controller").to_string(), pages };
    PAGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get_or_insert_with(HashMap::new).insert((token.to_string(), id.to_string()), kept);
}

fn for_window(token: &str, id: &str, sure: bool) -> Result<Value, String> {
    let ask = format!("{id}{}", if sure { SURE } else { "" });
    let mut answer = match crate::with_rights(&format!("{ASKED}{ask}"), token) {
        Some(answer) => answer,
        #[cfg(any(windows, target_os = "linux"))]
        None => read(token, &ask),
        #[cfg(not(any(windows, target_os = "linux")))]
        None => Err("SSID has no such read for this system.".to_string()),
    }?;
    keep_pages(token, id, &mut answer);
    Ok(answer)
}

/// The runs for one drive. The program that made the list knows which drive is behind the token, and that can be the helper.
pub fn list(token: &str) -> Result<Value, String> {
    Ok(Value::Array(offers(&drive_behind(token)?)))
}

pub fn list_for_window(token: &str) -> Result<Value, String> {
    crate::with_rights(LIST, token).unwrap_or_else(|| list(token))
}

#[tauri::command]
pub async fn ssid_maker_reads(token: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || list_for_window(&token)).await.map_err(|_| "The reads for this drive could not be listed.".to_string())?
}

#[tauri::command]
pub async fn ssid_maker_read(token: String, id: String, sure: bool) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || for_window(&token, &id, sure)).await.map_err(|_| "Controller read task failed.".to_string())?
}

/// Saves the raw pages of the last run in one file, and returns its path.
#[tauri::command]
pub async fn ssid_save_maker_pages(token: String, id: String, app: tauri::AppHandle) -> Result<String, String> {
    let kept = PAGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref().and_then(|all| all.get(&(token, id))).cloned().filter(|kept| !kept.pages.is_empty()).ok_or("There are no pages to save. Read the drive first.")?;
    use tauri::Manager;
    let folder = app.path().download_dir().map_err(|_| "The folder for downloads could not be found.".to_string())?;
    let name = file_name(&kept.controller, crate::captured_at_unix_seconds());
    let packed = pack(&kept.pages).ok_or("The pages could not be packed.")?;
    let path = folder.join(name);
    std::fs::OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut file| file.write_all(&packed)).map_err(|_| "The pages could not be saved.".to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

/// What a file holds that somebody saved from a flash chip or a drive. The window sends its bytes, no drive is asked.
#[tauri::command]
pub async fn ssid_describe_file(name: String, data: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || describe(&name, &data)).await.map_err(|_| "The file could not be read.".to_string())?
}

fn describe(name: &str, data: &str) -> Result<Value, String> {
    use base64::Engine;
    // The window takes files of up to 32 MB.
    if data.len() > 45_000_000 {
        return Err("The file is too large.".to_string());
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "The file could not be read.".to_string())?;
    let found = maker_reads::files::describe(name, &bytes).ok_or("SSID does not know this kind of file. It reads VLO reports, flash parameter pages, Phison firmware files and saved SandForce settings.")?;
    let mut answer = found.json();
    answer["ok"] = json!(true);
    Ok(answer)
}

pub fn plain(text: &str) -> String {
    text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-")
}

fn file_name(controller: &str, now: u64) -> String {
    format!("SSID-pages-{}-{now}.zip", plain(controller))
}

fn pack(pages: &[(String, Vec<u8>)]) -> Option<Vec<u8>> {
    let mut file = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (at, (name, bytes)) in pages.iter().enumerate() {
        file.start_file(format!("{:02}-{}.bin", at + 1, plain(name)), zip::write::SimpleFileOptions::default()).ok()?;
        file.write_all(bytes).ok()?;
    }
    Some(file.finish().ok()?.into_inner())
}

/// ATA PASS-THROUGH (16), for Linux and for USB adapters on Windows. It asks for the drive's registers in the answer.
fn sat(ata: &Ata) -> Vec<u8> {
    let [features, count, low, mid, high, device, command] = ata.registers;
    let upper = ata.upper.unwrap_or_default();
    let (protocol, direction, length) = match (&ata.data, ata.dma) {
        (Data::None, _) => (3, 0, 0),
        (Data::In(length), false) => (4, 0x08, *length),
        (Data::In(length), true) => (10, 0x08, *length),
        (Data::Out(bytes), false) => (5, 0, bytes.len()),
        (Data::Out(bytes), true) => (11, 0, bytes.len()),
    };
    // The length is in the count register, or else it is the length of the transfer.
    let size = if length == 0 { 0 } else if usize::from(count) * 512 == length { 0x06 } else { 0x07 };
    vec![0x85, protocol << 1 | u8::from(ata.upper.is_some()), 0x20 | direction | size, upper[0], features, upper[1], count, upper[2], low, upper[3], mid, upper[4], high, device, command, 0]
}

/// The registers in the sense data of that command: error, count, LBA low, mid, high, device, status.
fn sat_registers(sense: &[u8]) -> Option<[u8; 7]> {
    match sense.first().map(|first| first & 0x7F) {
        Some(0x72 | 0x73) if sense.len() >= 22 && sense[8..10] == [0x09, 0x0C] => Some([sense[11], sense[13], sense[15], sense[17], sense[19], sense[20], sense[21]]),
        // The older form, which some adapters use: "ATA pass-through information available".
        Some(0x70 | 0x71) if sense.len() >= 14 && sense[12..14] == [0x00, 0x1D] => Some([sense[3], sense[6], sense[9], sense[10], sense[11], sense[5], sense[4]]),
        _ => None,
    }
}

/// The answer to an ATA command by its registers: the error bit or a device fault is a refusal.
fn ata_answer(data: Vec<u8>, registers: [u8; 7], whole: bool) -> Result<Reply, Fault> {
    if registers[6] & 0x21 != 0 {
        return Err(Fault::Refused(format!("The drive refused this command (error {:02X}h).", registers[0])));
    }
    if !whole {
        return Err(Fault::Refused("The drive's answer is not complete.".to_string()));
    }
    Ok(Reply { data, registers })
}

/// One command for a Phison controller, in the steps in which Windows passes it on: the block of 64 bytes, its data, and what the
/// controller says about it. A command without data has 512 zeros in the place of its data.
#[cfg_attr(not(windows), allow(dead_code))]
fn tunnel(nvme: &Nvme) -> [drive_routes::frames::Scsi; 3] {
    let step = |stage: u8, out: Option<Vec<u8>>, length: usize| {
        let bytes = out.as_ref().map_or(length, Vec::len) as u32;
        let mut cdb = vec![if out.is_some() { 0xB5 } else { 0xA2 }, 0xFE, 0, stage, 0, 0];
        cdb.extend_from_slice(&bytes.to_be_bytes());
        cdb.extend_from_slice(&[0, 0]);
        drive_routes::frames::Scsi { cdb, out, length }
    };
    let data = match &nvme.data {
        Data::None => step(0xC1, Some(vec![0; 512]), 0),
        Data::Out(bytes) => step(0xC1, Some(bytes.clone()), 0),
        Data::In(length) => step(0xC2, None, *length),
    };
    [step(0xC0, Some(maker_reads::phison_nvme::bytes_of(nvme).to_vec()), 0), data, step(0xC3, None, 16)]
}

/// The way to an NVMe drive in a USB adapter that passes complete commands on.
#[cfg(any(windows, target_os = "linux"))]
struct Adapter<'a> {
    drive: drive_routes::Drive,
    out: &'a Cell<bool>,
}

#[cfg(any(windows, target_os = "linux"))]
impl Wire for Adapter<'_> {
    fn send(&mut self, command: &Command) -> Result<Reply, Fault> {
        use drive_routes::Refusal;
        let (Command::Nvme(nvme) | Command::Phison(nvme)) = command else { return Err(Fault::Lost("SSID does not send this command.".to_string())) };
        let length = match &nvme.data {
            Data::None => 0,
            Data::In(length) if *length <= 4096 => *length,
            Data::In(_) => return Err(Fault::Refused("The USB adapter takes no more than 4096 bytes in one command.".to_string())),
            Data::Out(_) => return Err(Fault::Refused("SSID sends no data to a drive through a USB adapter.".to_string())),
        };
        self.out.set(true);
        let answer = self.drive.full(drive_routes::bridge::Full::Maker { entry: maker_reads::phison_nvme::bytes_of(nvme), length });
        answer.map(|reply| Reply { data: reply.data, ..Reply::default() }).map_err(|refusal| match refusal {
            Refusal::AdapterSilent => Fault::Lost(refusal.to_string()),
            Refusal::NeedsAdministrator { .. } => Fault::Lost("administrator-required".to_string()),
            other => Fault::Refused(other.to_string()),
        })
    }
}

const SILENT: &str = "The drive gave no answer.";

#[cfg_attr(not(windows), allow(dead_code))]
mod frames {
    use super::*;

    fn put32(buffer: &mut [u8], at: usize, value: u32) {
        buffer[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    const COMMAND: usize = 0x50;
    const DATA: usize = 0xD0;

    /// STORAGE_PROTOCOL_COMMAND with one NVMe admin command and its data.
    pub fn nvme(nvme: &Nvme) -> Vec<u8> {
        let (out, length): (&[u8], usize) = match &nvme.data { Data::None => (&[], 0), Data::In(length) => (&[], *length), Data::Out(bytes) => (bytes, bytes.len()) };
        let mut buffer = vec![0u8; DATA + length];
        for (at, value) in [(0x00, 1), (0x04, 0x54), (0x08, 3), (0x0C, 0x8000_0000), (0x18, 0x40), (0x1C, 0x40), (0x28, 10), (0x2C, 0x90), (0x38, 1)] {
            put32(&mut buffer, at, value);
        }
        // The length and the place of the data, each in the field for its direction.
        match &nvme.data {
            Data::None => {}
            Data::In(length) => { put32(&mut buffer, 0x24, *length as u32); put32(&mut buffer, 0x34, DATA as u32); }
            Data::Out(bytes) => { put32(&mut buffer, 0x20, bytes.len() as u32); put32(&mut buffer, 0x30, DATA as u32); }
        }
        put32(&mut buffer, COMMAND, u32::from(nvme.opcode) | nvme.flags << 8);
        put32(&mut buffer, COMMAND + 4, nvme.nsid);
        for (at, word) in nvme.words.into_iter().enumerate() {
            put32(&mut buffer, COMMAND + 40 + at * 4, word);
        }
        buffer[DATA..DATA + out.len()].copy_from_slice(out);
        buffer
    }

    pub fn nvme_answer(buffer: &[u8], returned: usize, length: usize) -> Result<Vec<u8>, Fault> {
        // STORAGE_PROTOCOL_STATUS_*. A driver that wrote nothing back leaves the zero of the request there.
        match if returned < 0x14 { 0 } else { word(buffer, 0x10) } {
            1 => {}
            // An error of the command, a request the driver does not take, more data than asked for, not supported.
            2 | 3 | 6 | 0xFF => return Err(Fault::Refused("The drive refused this command.".to_string())),
            other => return Err(Fault::Lost(format!("{SILENT} (status {other})"))),
        }
        if length > 0 && returned < DATA + length {
            return Err(Fault::Refused("The drive's answer is not complete.".to_string()));
        }
        Ok(buffer[DATA..DATA + length].to_vec())
    }

    fn word(buffer: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([buffer[at], buffer[at + 1], buffer[at + 2], buffer[at + 3]])
    }

    /// The kinds of data in a question to the driver: Identify and log pages.
    pub const IDENTIFY: u32 = 1;
    pub const LOG: u32 = 2;

    /// STORAGE_PROPERTY_QUERY for a page of Identify or a log page. Windows takes the two in this form only. For Identify `value`
    /// is the kind of page and `about` the namespace, for a log page `value` is its number.
    pub fn query(kind: u32, value: u32, about: u32, length: usize) -> Vec<u8> {
        let mut buffer = vec![0u8; 48 + length];
        for (at, value) in [(0, 49), (8, 3), (12, kind), (16, value), (20, about), (24, 40), (28, length as u32)] {
            put32(&mut buffer, at, value);
        }
        buffer
    }

    pub fn query_answer(buffer: &[u8], returned: usize, kind: u32, value: u32, length: usize) -> Result<Vec<u8>, Fault> {
        let word = |at: usize| word(buffer, at);
        if returned < 48 + length || word(8) != 3 || word(12) != kind || word(16) != value || word(24) != 40 || (word(28) as usize) < length {
            return Err(Fault::Refused("The drive's answer is not complete.".to_string()));
        }
        Ok(buffer[48..48 + length].to_vec())
    }

    /// ATA_PASS_THROUGH_EX on 64-bit Windows with its data behind it.
    pub fn ata(ata: &Ata) -> Vec<u8> {
        let (flags, out, length): (u16, &[u8], usize) = match &ata.data { Data::None => (0, &[], 0), Data::In(length) => (2, &[], *length), Data::Out(bytes) => (4, bytes, bytes.len()) };
        let mut buffer = vec![0u8; 48 + length];
        buffer[0] = 48;
        // Drive ready, the direction, 48-bit, DMA.
        let flags = 1 | flags | if ata.upper.is_some() { 8 } else { 0 } | if ata.dma { 0x10 } else { 0 };
        buffer[2..4].copy_from_slice(&flags.to_le_bytes());
        put32(&mut buffer, 8, length as u32);
        put32(&mut buffer, 12, 10);
        if length > 0 {
            buffer[24] = 48;
        }
        buffer[32..37].copy_from_slice(&ata.upper.unwrap_or_default());
        buffer[40..47].copy_from_slice(&ata.registers);
        buffer[48..48 + out.len()].copy_from_slice(out);
        buffer
    }
}

#[cfg(windows)]
pub mod way {
    use super::*;
    use drive_routes::frames::{scsi_reply, scsi_request, scsi_sense, Scsi};

    pub struct Way<'a> {
        file: std::fs::File,
        out: &'a Cell<bool>,
        /// A SATA drive behind a USB adapter takes ATA commands inside SCSI ones.
        usb: bool,
    }

    pub fn open<'a>(identity: &CachedIdentity, out: &'a Cell<bool>) -> Result<Way<'a>, String> {
        Ok(Way { file: crate::open_drive_for_pass_through(identity.disk_number)?, out, usb: identity.bus == "USB" })
    }

    /// Windows' error numbers. One that is not known counts like a drive that did not answer, so nothing more is sent.
    fn fault(code: i32, nvme: bool) -> Fault {
        match code {
            5 | 1314 => Fault::Lost("administrator-required".to_string()),
            // What the drivers answer for a command that the drive or they themselves do not take.
            // 1117 is an error of the device. The driver says it for an NVMe command the drive refused, but a SATA or USB drive that
            // refuses a command says so in its registers or its sense data.
            1 | 24 | 50 | 87 | 122 | 317 | 1784 => Fault::Refused(refused(code)),
            1117 if nvme => Fault::Refused(refused(code)),
            code => Fault::Lost(format!("{SILENT} (Windows error {code})")),
        }
    }

    fn refused(code: i32) -> String {
        format!("The drive or Windows' driver for it refused this command (Windows error {code}).")
    }

    impl Way<'_> {
        fn control(&mut self, code: u32, buffer: &mut [u8]) -> Result<usize, Fault> {
            let answer = crate::device_control(&self.file, code, buffer).map_err(|error| fault(error, matches!(code, 0x002D_1400 | 0x002D_D3C0)));
            if !matches!(&answer, Err(Fault::Lost(why)) if press::no_access(why)) {
                self.out.set(true);
            }
            answer
        }

        /// The data, and the sense data when the drive or adapter sent some.
        fn scsi(&mut self, scsi: &Scsi) -> Result<(Result<Vec<u8>, ()>, Vec<u8>), Fault> {
            let mut buffer = scsi_request(scsi).ok_or_else(|| Fault::Lost("SSID does not send this command.".to_string()))?;
            let returned = self.control(0x0004_D004, &mut buffer)?;
            let sense = scsi_sense(&buffer).to_vec();
            Ok((scsi_reply(&buffer, returned, scsi).map_err(|_| ()), sense))
        }
    }

    impl Wire for Way<'_> {
        fn send(&mut self, command: &Command) -> Result<Reply, Fault> {
            match command {
                Command::Phison(nvme) => {
                    let mut data = Vec::new();
                    for step in tunnel(nvme) {
                        let (answer, _) = self.scsi(&step)?;
                        let answer = answer.map_err(|()| Fault::Refused("The controller refused this command.".to_string()))?;
                        match step.cdb[3] {
                            0xC2 if answer.len() != step.length => return Err(Fault::Refused("The drive's answer is not complete.".to_string())),
                            0xC2 => data = answer,
                            0xC3 if !crate::phison::ps_completion_ok(&answer) => return Err(Fault::Refused("The controller refused this command.".to_string())),
                            _ => {}
                        }
                    }
                    Ok(Reply { data, ..Reply::default() })
                }
                Command::Nvme(nvme) => {
                    let length = if let Data::In(length) = nvme.data { length } else { 0 };
                    let id = nvme.words[0] as u8;
                    let question = match nvme.opcode {
                        0x02 if *nvme == maker_reads::log_page(id, length.max(4)) => Some((frames::LOG, u32::from(id), 0)),
                        0x06 if length == 4096 && nvme.words[1..] == [0; 5] => Some((frames::IDENTIFY, nvme.words[0], nvme.nsid)),
                        _ => None,
                    };
                    let data = if let Some((kind, value, about)) = question {
                        let mut buffer = frames::query(kind, value, about, length);
                        let returned = self.control(0x002D_1400, &mut buffer)?;
                        frames::query_answer(&buffer, returned, kind, value, length)
                    } else {
                        let mut buffer = frames::nvme(nvme);
                        let returned = self.control(0x002D_D3C0, &mut buffer)?;
                        frames::nvme_answer(&buffer, returned, length)
                    };
                    data.map(|data| Reply { data, ..Reply::default() })
                }
                Command::Ata(ata) if self.usb => {
                    let (out, length) = match &ata.data { Data::None => (None, 0), Data::In(length) => (None, *length), Data::Out(bytes) => (Some(bytes.clone()), 0) };
                    let mut request = scsi_request(&Scsi { cdb: sat(ata), out, length }).ok_or_else(|| Fault::Lost("SSID does not send this command.".to_string()))?;
                    let returned = self.control(0x0004_D004, &mut request)?;
                    let whole = returned >= if length > 0 { 88 + length } else { 56 } && u32::from_le_bytes([request[12], request[13], request[14], request[15]]) as usize >= length;
                    match (request[2], sat_registers(scsi_sense(&request))) {
                        (_, Some(registers)) => ata_answer(request[88..88 + length].to_vec(), registers, whole),
                        (0, None) => ata_answer(request[88..88 + length].to_vec(), [0; 7], whole),
                        _ => Err(Fault::Refused("The USB adapter refused this command.".to_string())),
                    }
                }
                Command::Ata(ata) => {
                    let mut buffer = frames::ata(ata);
                    let returned = self.control(0x0004_D02C, &mut buffer)?;
                    let length = if let Data::In(length) = ata.data { length } else { 0 };
                    if returned < 48 {
                        return Err(Fault::Lost(SILENT.to_string()));
                    }
                    let registers = <[u8; 7]>::try_from(&buffer[40..47]).unwrap_or_default();
                    let whole = returned >= 48 + length && u32::from_le_bytes([buffer[8], buffer[9], buffer[10], buffer[11]]) as usize >= length;
                    ata_answer(buffer[48..48 + length].to_vec(), registers, whole)
                }
                Command::Scsi(scsi) => {
                    let (out, length) = match &scsi.data { Data::None => (None, 0), Data::In(length) => (None, *length), Data::Out(bytes) => (Some(bytes.clone()), 0) };
                    let (answer, _) = self.scsi(&Scsi { cdb: scsi.cdb.clone(), out, length })?;
                    answer.map(|data| Reply { data, ..Reply::default() }).map_err(|()| Fault::Refused("The drive refused this command.".to_string()))
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub mod way {
    use super::*;
    use std::fs::File;
    use std::os::fd::AsRawFd;

    pub struct Way<'a> {
        file: File,
        out: &'a Cell<bool>,
    }

    /// An NVMe command goes to the controller, everything else to the disk itself.
    pub fn open<'a>(identity: &CachedIdentity, out: &'a Cell<bool>) -> Result<Way<'a>, String> {
        if identity.bus == "NVMe" {
            let (_, file) = crate::linux_controller(identity.disk_number)?;
            return Ok(Way { file: file.ok_or_else(|| crate::LINUX_NVME_ACCESS.to_string())?, out });
        }
        let list = crate::run_fixed_identity_raw()?;
        let row = list["disks"].as_array().into_iter().flatten().find(|row| crate::row_matches(row, identity)).ok_or("Selected controller no longer matches live inventory.")?;
        let name = row["linuxDevice"].as_str().filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric())).ok_or("Unable to open the selected drive.")?;
        let file = File::options().read(true).write(true).open(format!("/dev/{name}")).map_err(|error| if error.kind() == std::io::ErrorKind::PermissionDenied { "administrator-required".to_string() } else { "Unable to open the selected drive.".to_string() })?;
        Ok(Way { file, out })
    }

    /// struct nvme_passthru_cmd, linux/nvme_ioctl.h.
    #[repr(C)]
    #[derive(Default)]
    struct Admin {
        opcode: u8,
        flags: u8,
        reserved: u16,
        nsid: u32,
        cdw2: u32,
        cdw3: u32,
        metadata: u64,
        address: u64,
        metadata_length: u32,
        length: u32,
        words: [u32; 6],
        timeout_ms: u32,
        result: u32,
    }

    /// struct sg_io_hdr, scsi/sg.h.
    #[repr(C)]
    struct Sg {
        interface: i32,
        direction: i32,
        cdb_length: u8,
        sense_length: u8,
        iovec_count: u16,
        transfer: u32,
        data: *mut libc::c_void,
        cdb: *const u8,
        sense: *mut u8,
        timeout_ms: u32,
        flags: u32,
        pack_id: i32,
        user: *mut libc::c_void,
        status: u8,
        masked: u8,
        message: u8,
        sense_written: u8,
        host: u16,
        driver: u16,
        residual: i32,
        duration: u32,
        info: u32,
    }

    const NVME_ADMIN: u64 = 0xC048_4E41;
    const SG_IO: u64 = 0x2285;

    fn system_fault(error: std::io::Error) -> Fault {
        match error.raw_os_error() {
            Some(libc::EPERM | libc::EACCES) => Fault::Lost(crate::LINUX_NVME_ACCESS.to_string()),
            Some(libc::EINVAL) => Fault::Refused("Linux does not pass this command on.".to_string()),
            _ => Fault::Lost(SILENT.to_string()),
        }
    }

    impl Way<'_> {
        fn nvme(&mut self, nvme: &Nvme) -> Result<Reply, Fault> {
            let mut data = match &nvme.data { Data::None => Vec::new(), Data::In(length) => vec![0u8; *length], Data::Out(bytes) => bytes.clone() };
            let mut admin = Admin { opcode: nvme.opcode, flags: nvme.flags as u8, reserved: (nvme.flags >> 8) as u16, nsid: nvme.nsid, length: data.len() as u32, words: nvme.words, timeout_ms: 10_000, ..Admin::default() };
            #[cfg(test)]
            {
                let mut entry = [0u8; 64];
                (entry[0], entry[1]) = (admin.opcode, admin.flags);
                entry[4..8].copy_from_slice(&admin.nsid.to_le_bytes());
                for (at, word) in admin.words.into_iter().enumerate() { entry[40 + at * 4..44 + at * 4].copy_from_slice(&word.to_le_bytes()); }
                if let Some(answer) = drive_routes::tape::admin(entry) {
                    self.out.set(true);
                    return match answer {
                        Ok((_, mut back)) => { back.resize(if let Data::In(length) = nvme.data { length } else { 0 }, 0); Ok(Reply { data: back, ..Reply::default() }) }
                        Err((kind, code)) => Err(Fault::Refused(format!("The drive refused this command (status {kind}/{code:02X}h)."))),
                    };
                }
            }
            if !data.is_empty() {
                admin.address = data.as_mut_ptr() as u64;
            }
            // SAFETY: `admin` matches the kernel's structure and points at a buffer of the length it names.
            let status = unsafe { libc::ioctl(self.file.as_raw_fd(), NVME_ADMIN as _, &mut admin) };
            match status {
                0 => {
                    self.out.set(true);
                    Ok(Reply { data: if matches!(nvme.data, Data::In(_)) { data } else { Vec::new() }, ..Reply::default() })
                }
                status if status > 0 => {
                    self.out.set(true);
                    // The kernel gave up on the command, or the controller was reset under it.
                    if status & 0x7FF == 0x371 || status & 0x7FF == 0x370 { return Err(Fault::Lost(SILENT.to_string())); }
                    Err(Fault::Refused(format!("The drive refused this command (status {}/{:02X}h).", status >> 8 & 7, status & 0xFF)))
                }
                _ => {
                    let fault = system_fault(std::io::Error::last_os_error());
                    if matches!(&fault, Fault::Lost(why) if !press::no_access(why)) { self.out.set(true); }
                    Err(fault)
                }
            }
        }

        /// The data and whether it is all there, the SCSI status and the sense data.
        fn scsi(&mut self, cdb: &[u8], data: &Data) -> Result<((Vec<u8>, bool), u8, Vec<u8>), Fault> {
            let (direction, mut buffer) = match data { Data::None => (-1, Vec::new()), Data::In(length) => (-3, vec![0u8; *length]), Data::Out(bytes) => (-2, bytes.clone()) };
            let mut sense = [0u8; 32];
            let mut header = Sg {
                interface: i32::from(b'S'), direction, cdb_length: cdb.len() as u8, sense_length: 32, iovec_count: 0, transfer: buffer.len() as u32, data: buffer.as_mut_ptr().cast(), cdb: cdb.as_ptr(), sense: sense.as_mut_ptr(),
                timeout_ms: 10_000, flags: 0, pack_id: 0, user: std::ptr::null_mut(), status: 0, masked: 0, message: 0, sense_written: 0, host: 0, driver: 0, residual: 0, duration: 0, info: 0,
            };
            // SAFETY: every pointer in the header is valid for its length until the call returns.
            let status = unsafe { libc::ioctl(self.file.as_raw_fd(), SG_IO as _, &mut header) };
            if status != 0 {
                let fault = system_fault(std::io::Error::last_os_error());
                if matches!(&fault, Fault::Lost(why) if !press::no_access(why)) { self.out.set(true); }
                return Err(fault);
            }
            self.out.set(true);
            if header.host != 0 {
                return Err(Fault::Lost(SILENT.to_string()));
            }
            let sense = sense[..usize::from(header.sense_written).min(32)].to_vec();
            Ok(((if matches!(data, Data::In(_)) { buffer } else { Vec::new() }, header.residual <= 0), header.status, sense))
        }
    }

    impl Wire for Way<'_> {
        fn send(&mut self, command: &Command) -> Result<Reply, Fault> {
            match command {
                Command::Nvme(nvme) => self.nvme(nvme),
                // A command without data has 512 zeros in the place of its data, as on Windows.
                Command::Phison(nvme) if nvme.data == Data::None => self.nvme(&Nvme { data: Data::Out(vec![0; 512]), ..nvme.clone() }),
                Command::Phison(nvme) => self.nvme(nvme),
                Command::Ata(ata) => {
                    let ((data, whole), status, sense) = self.scsi(&sat(ata), &ata.data)?;
                    match (status, sat_registers(&sense)) {
                        (_, Some(registers)) => ata_answer(data, registers, whole),
                        (0, None) => ata_answer(data, [0; 7], whole),
                        _ => Err(Fault::Refused("The drive or its adapter refused this command.".to_string())),
                    }
                }
                Command::Scsi(scsi) => {
                    let ((data, whole), status, _) = self.scsi(&scsi.cdb, &scsi.data)?;
                    if status == 0 { ata_answer(data, [0; 7], whole) } else { Err(Fault::Refused("The drive refused this command.".to_string())) }
                }
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn word(buffer: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(buffer[at..at + 4].try_into().expect("four bytes"))
    }

    #[test]
    fn an_nvme_command_lies_in_windows_request_as_the_header_says() {
        let base = Nvme { opcode: 0xC1, flags: 0, nsid: 1, words: [128, 2, 3, 4, 5, 6], data: Data::Out(vec![0xAB; 512]) };
        let out = frames::nvme(&base);
        assert_eq!(out.len(), 0xD0 + 512);
        // Version, length, protocol, flags, command length, error length, timeout, specific, result and reserved.
        assert_eq!([0, 4, 8, 12, 0x18, 0x1C, 0x28, 0x38].map(|at| word(&out, at)), [1, 0x54, 3, 0x8000_0000, 64, 64, 10, 1]);
        // Lengths and places of data out and in.
        assert_eq!([0x20, 0x24, 0x30, 0x34].map(|at| word(&out, at)), [512, 0, 0xD0, 0]);
        assert_eq!((out[0x50], word(&out, 0x54), word(&out, 0x50 + 40), word(&out, 0x50 + 60)), (0xC1, 1, 128, 6));
        assert!(out[0xD0..].iter().all(|byte| *byte == 0xAB));
        let back = frames::nvme(&Nvme { data: Data::In(4096), ..base.clone() });
        assert_eq!((back.len(), [0x20, 0x24, 0x30, 0x34].map(|at| word(&back, at))), (0xD0 + 4096, [0, 4096, 0, 0xD0]));
        let none = frames::nvme(&Nvme { data: Data::None, ..base });
        assert_eq!((none.len(), [0x20, 0x24, 0x30, 0x34].map(|at| word(&none, at))), (0xD0, [0; 4]));
    }

    #[test]
    fn an_answer_counts_only_when_it_is_whole_and_good() {
        let mut back = vec![0u8; 0xD0 + 16];
        assert!(matches!(frames::nvme_answer(&back, back.len(), 16), Err(Fault::Lost(_))), "the driver wrote nothing back");
        for (status, refused) in [(2, true), (3, true), (0xFF, true), (4, false), (5, false)] {
            back[0x10] = status;
            assert_eq!(matches!(frames::nvme_answer(&back, back.len(), 16), Err(Fault::Refused(_))), refused, "{status}");
        }
        back[0x10] = 1;
        assert_eq!(frames::nvme_answer(&back, back.len(), 16).ok().map(|data| data.len()), Some(16));
        assert!(frames::nvme_answer(&back, back.len() - 1, 16).is_err() && frames::nvme_answer(&back, 4, 0).is_err());
        let mut log = frames::query(frames::LOG, 0xD0, 0, 512);
        assert_eq!((log.len(), [0, 8, 12, 16, 24, 28].map(|at| word(&log, at))), (560, [49, 3, 2, 0xD0, 40, 512]));
        let answer = |page: &[u8], returned, kind, id| frames::query_answer(page, returned, kind, id, 512).is_ok();
        assert!(answer(&log, 560, frames::LOG, 0xD0));
        assert!(!answer(&log, 559, frames::LOG, 0xD0) && !answer(&log, 560, frames::LOG, 0xD1) && !answer(&log, 560, frames::IDENTIFY, 0xD0));
        log[28] = 1;
        log[29] = 0;
        assert!(!answer(&log, 560, frames::LOG, 0xD0));
        let name = frames::query(frames::IDENTIFY, 0, 1, 4096);
        assert_eq!((name.len(), [0, 8, 12, 16, 20, 24, 28].map(|at| word(&name, at))), (4144, [49, 3, 1, 0, 1, 40, 4096]));
    }

    #[test]
    fn an_ata_command_lies_in_both_requests_as_the_standards_say() {
        let read = Ata { registers: [0xD0, 1, 6, 0x4F, 0xC2, 0xA0, 0xB0], upper: None, dma: false, data: Data::In(512) };
        let request = frames::ata(&read);
        assert_eq!((request.len(), &request[..4], word(&request, 8), word(&request, 12), request[24]), (560, &[48u8, 0, 3, 0][..], 512, 10, 48));
        assert_eq!((&request[32..40], &request[40..48]), (&[0u8; 8][..], &[0xD0, 1, 6, 0x4F, 0xC2, 0xA0, 0xB0, 0][..]));
        // PIO in, blocks of 512 by the count register, and the registers asked back.
        assert_eq!(sat(&read), [0x85, 0x08, 0x2E, 0, 0xD0, 0, 1, 0, 6, 0, 0x4F, 0, 0xC2, 0xA0, 0xB0, 0]);
        let write = Ata { registers: [0, 0, 1, 2, 3, 0x40, 0x35], upper: Some([7, 1, 4, 5, 6]), dma: true, data: Data::Out(vec![9; 512]) };
        let request = frames::ata(&write);
        assert_eq!((request[2], &request[32..37], &request[40..47], request[48]), (1 | 4 | 8 | 0x10, &[7u8, 1, 4, 5, 6][..], &write.registers[..], 9));
        assert_eq!(sat(&write), [0x85, 11 << 1 | 1, 0x27, 7, 0, 1, 0, 4, 1, 5, 2, 6, 3, 0x40, 0x35, 0]);
        let none = Ata { registers: [0xAA, 0, 0, 0, 0, 0xA0, 0xEF], ..Ata::default() };
        assert_eq!((frames::ata(&none).len(), frames::ata(&none)[24], sat(&none)[1], sat(&none)[2]), (48, 0, 6, 0x20));
    }

    #[test]
    fn registers_say_whether_an_ata_command_was_taken() {
        let mut sense = vec![0u8; 22];
        sense[0] = 0x72;
        sense[7] = 14;
        (sense[8], sense[9], sense[11], sense[13], sense[21]) = (0x09, 0x0C, 4, 1, 0x51);
        let registers = sat_registers(&sense).expect("registers");
        assert_eq!((registers[0], registers[1], registers[6]), (4, 1, 0x51));
        assert!(matches!(ata_answer(Vec::new(), registers, true), Err(Fault::Refused(why)) if why.contains("04h")));
        assert!(ata_answer(Vec::new(), [0, 1, 0, 0, 0, 0xA0, 0x50], true).is_ok() && ata_answer(Vec::new(), [0, 1, 0, 0, 0, 0xA0, 0x50], false).is_err());
        let older = [0x70, 0, 1, 4, 0x51, 0xE0, 1, 10, 0, 7, 8, 9, 0, 0x1D, 0, 0, 0, 0];
        assert_eq!(sat_registers(&older), Some([4, 1, 7, 8, 9, 0xE0, 0x51]));
        assert!(sat_registers(&sense[..21]).is_none() && sat_registers(&[0x70; 22]).is_none());
    }

    #[test]
    fn saved_pages_have_plain_names_and_never_reach_the_window() {
        assert_eq!(file_name("SM2262G (rev. A)/..", 7), "SSID-pages-SM2262G-rev-A-7.zip");
        let mut answer = json!({"controller": "SM2262", "raw": [["Flash ID", "AQID"]]});
        keep_pages("a drive", "a read", &mut answer);
        assert!(answer.get("raw").is_none());
        let kept = PAGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref().and_then(|all| all.get(&("a drive".to_string(), "a read".to_string()))).cloned().expect("pages");
        assert_eq!((kept.controller.as_str(), &kept.pages[..]), ("SM2262", &[("Flash ID".to_string(), vec![1, 2, 3])][..]));
        let mut file = zip::ZipArchive::new(std::io::Cursor::new(pack(&kept.pages).expect("a file"))).expect("a zip");
        assert_eq!((file.len(), file.by_index(0).expect("a page").name().expect("a name").into_owned()), (1, "01-Flash-ID.bin".to_string()));
    }

    #[test]
    fn a_phison_command_goes_out_in_three_steps() {
        let Command::Phison(key) = maker_reads::phison_nvme::key() else { panic!() };
        let steps = tunnel(&key);
        let known = crate::phison::ps_steps(crate::phison::PsPage::Information);
        for (step, known) in steps.iter().zip(&known[..3]) {
            assert_eq!((step.cdb.as_slice(), &step.out), (known.cdb.as_slice(), &known.send));
        }
        let Command::Phison(page) = maker_reads::phison_nvme::information() else { panic!() };
        for (step, known) in tunnel(&page).iter().zip(&known[3..]) {
            assert_eq!((step.cdb.as_slice(), &step.out), (known.cdb.as_slice(), &known.send));
        }
        assert_eq!(steps.map(|step| step.length), [0, 0, 16]);
        let sent = Nvme { opcode: 0xD1, data: Data::Out(vec![7; 0x4000]), ..Nvme::default() };
        assert_eq!((&tunnel(&sent)[1].cdb[..], tunnel(&sent)[1].out.as_ref().map(Vec::len)), (&[0xB5, 0xFE, 0, 0xC1, 0, 0, 0, 0, 0x40, 0, 0, 0][..], Some(0x4000)));
    }

    #[test]
    fn a_drive_nobody_knows_anything_about_counts_as_in_use() {
        let row = |more: Value| { let mut row = json!({"boot": false, "system": false, "driveLetters": []}); for (key, value) in more.as_object().unwrap() { row[key] = value.clone(); } row };
        assert_eq!(use_of(Some(&row(json!({}))), 0), None);
        assert!(use_of(None, 0).unwrap().contains("could not find out"));
        for more in [json!({"boot": true}), json!({"system": true}), json!({"boot": null})] { assert!(use_of(Some(&row(more)), 0).unwrap().contains("runs from this drive")); }
        assert!(use_of(Some(&row(json!({"driveLetters": ["X"]}))), 1).unwrap().contains("(X)"));
        assert!(use_of(Some(&row(json!({"mountPoints": ["/mnt/a"], "pools": ["tank"]}))), 0).unwrap().contains("(/mnt/a, tank)"));
        for (more, volumes) in [(json!({}), 1), (json!({"encryptedVolumes": [{}]}), 0)] { assert!(use_of(Some(&row(more)), volumes).unwrap().contains("has volumes")); }
    }

    #[test]
    fn a_file_is_described_by_what_it_holds() {
        use base64::Engine;
        let code = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        assert!(describe("page.bin", &code(&[7; 4096])).unwrap_err().contains("does not know this kind of file"));
        assert!(describe("page.bin", "no base64!").is_err());
    }
}
