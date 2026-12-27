//! SandForce SATA controllers. The maker's command channel is a SMART log the drive is asked to write: a request of 512 bytes
//! goes into log E0h (SMART WRITE LOG) and the answer is read back from log E1h (SMART READ LOG). Taken from sf_info 0.431
//! and sf_flash_id 0.33.
//!
//! A locked drive answers only little. VLO's tools open it with a key they carry inside. SSID holds no such key, sends no
//! request to unlock, and reads from a locked drive what it gives anyway.
use crate::{is_id, text, u16_at, u32_at, Ata, Bus, Command, Data, Found, Recipe, Session};

const CHIPS: &str = "SF-1000, SF-2000 (SF-3500, SF-3700 and SF-4500 are named, their other values are not certain)";

pub const INFO: Recipe = Recipe {
    id: "sandforce-sata",
    maker: "SandForce",
    chips: CHIPS,
    bus: Bus::Sata,
    sends: "SandForce's own command channel is a SMART log that the drive is asked to write: SSID writes requests of 512 bytes into log E0h, reads the answers back, and turns SMART on. It does not unlock a locked drive and writes nothing to your files. Experimental: never tried on a real drive.",
    fits: |_| false,
    allows: |command| is_smart(command) || is_info_request(command) || is_answer(command) || is_long_log(command),
    read: |session| info(session, false, None),
};

pub const DUMPS: Recipe = Recipe {
    id: "sandforce-sata-dumps",
    maker: "SandForce",
    chips: "SF-1000, SF-2000 (with the whole crash records)",
    bus: Bus::Sata,
    sends: "Like the SandForce read, with requests of 512 bytes written into SMART log E0h, and then every crash record the drive keeps is read out whole, up to 8 MB each. It does not unlock a locked drive and erases no record. Experimental: never tried on a real drive.",
    fits: |_| false,
    allows: |command| is_smart(command) || is_info_request(command) || is_answer(command) || is_long_log(command),
    read: |session| info(session, true, None),
};

pub const FLASH_ID: Recipe = Recipe {
    id: "sandforce-flash-id",
    maker: "SandForce",
    chips: "SF-1000, SF-2000 (flash IDs only)",
    bus: Bus::Sata,
    sends: "SandForce's own command channel is a SMART log that the drive is asked to write: SSID writes two requests of 512 bytes into log E0h and reads the answers back. It does not unlock a locked drive. Experimental: never tried on a real drive.",
    fits: |_| false,
    allows: |command| is_flash_request(command) || is_answer(command),
    read: flash_id,
};

/// The requests, as the bytes before the zeros that fill the rest of 512.
const UNLOCK_STATE: &[u8] = &[0x00, 0xC0];
const FIRMWARE: &[u8] = &[0x02, 0xC0];
const FORMAT: &[u8] = &[0x03, 0xC0];
const FLASH: &[u8] = &[0x34, 0xC0];
const CONFIGURATION: &[u8] = &[0x08, 0xC0];
const FACTORY_COUNT: &[u8] = &[0x23, 0xC0];
const FACTORY_LIST: &[u8] = &[0x23, 0xC0, 0x01];
const LATER_COUNT: &[u8] = &[0x23, 0xC0, 0x00, 0x00, 0x01];
const LATER_LIST: &[u8] = &[0x23, 0xC0, 0x01, 0x00, 0x01];
const DUMP_LIST: &[u8] = &[0x01, 0xC6];

/// The request for one crash record.
fn dump_request(number: u8) -> [u8; 7] {
    [0x01, 0xC6, 0x01, 0, 0, 0, number]
}

pub(crate) fn write_log(payload: &[u8]) -> Ata {
    let mut bytes = vec![0u8; 512];
    bytes[..payload.len()].copy_from_slice(payload);
    Ata { registers: [0xD6, 1, 0xE0, 0x4F, 0xC2, 0, 0xB0], data: Data::Out(bytes), ..Ata::default() }
}

fn read_log(log: u8, sectors: u8) -> Ata {
    Ata { registers: [0xD5, sectors, log, 0x4F, 0xC2, 0, 0xB0], data: Data::In(usize::from(sectors) * 512), ..Ata::default() }
}

fn smart_enable() -> Ata {
    Ata { registers: [0xD8, 0, 0, 0x4F, 0xC2, 0x40, 0xB0], ..Ata::default() }
}

fn smart_read() -> Ata {
    Ata { registers: [0xD0, 1, 0, 0x4F, 0xC2, 0x40, 0xB0], data: Data::In(512), ..Ata::default() }
}

/// READ LOG EXT of the two logs where the maker's self test keeps its settings (F8h) and its result (F9h).
fn long_log(log: u8, sectors: u8) -> Ata {
    Ata { registers: [0, sectors, log, 0, 0, 0, 0x2F], upper: Some([0; 5]), data: Data::In(usize::from(sectors) * 512), ..Ata::default() }
}

fn is_smart(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if *ata == smart_enable() || *ata == smart_read())
}

fn is_long_log(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if *ata == long_log(0xF8, 1) || *ata == long_log(0xF9, 4))
}

fn is_answer(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if *ata == read_log(0xE0, 1) || [1, 2, 3, 4, 7, 16].iter().any(|sectors| *ata == read_log(0xE1, *sectors)))
}

fn is_info_request(command: &Command) -> bool {
    let plain = [UNLOCK_STATE, FIRMWARE, FORMAT, FLASH, CONFIGURATION, FACTORY_COUNT, FACTORY_LIST, LATER_COUNT, LATER_LIST, DUMP_LIST];
    matches!(command, Command::Ata(ata) if plain.iter().any(|payload| *ata == write_log(payload)) || (0..4).any(|number| *ata == write_log(&dump_request(number))))
}

fn is_flash_request(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if *ata == write_log(UNLOCK_STATE) || *ata == write_log(FLASH))
}

/// One request and its answer.
fn ask(session: &mut Session, payload: &[u8], sectors: u8) -> Result<Vec<u8>, String> {
    session.ata(write_log(payload))?;
    session.ata(read_log(0xE1, sectors)).map(|reply| reply.data)
}

/// A request with the state of the channel read before and after its answer, as the tools do it.
fn ask_with_state(session: &mut Session, payload: &[u8]) -> Result<Vec<u8>, String> {
    session.ata(write_log(payload))?;
    session.ata(read_log(0xE0, 1))?;
    let answer = session.ata(read_log(0xE1, 1))?.data;
    session.ata(read_log(0xE0, 1))?;
    Ok(answer)
}

fn signature(page: &[u8]) -> String {
    format!("{}-{}-{}", u16_at(page, 8), u16_at(page, 0xC), text(&page[0x10..0x15]))
}

fn flash_id(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    let state = ask_with_state(session, UNLOCK_STATE);
    let Some(state) = session.kept(&mut found, "Drive signature", state) else { return Ok(found) };
    found.fact("Signature", signature(&state));
    if state[4] == 0 {
        found.notes.push("The drive is locked. SSID holds no key to open it, so it could not ask for the flash IDs.".to_string());
        return Ok(found);
    }
    let page = ask(session, FLASH, 1);
    if let Some(page) = session.kept(&mut found, "Flash IDs", page) {
        found.fact("Flash chip enables", page[0]);
        banks(&mut found, &page, 32);
    }
    Ok(found)
}

/// Eight bytes for each chip enable, behind four bytes.
fn banks(found: &mut Found, page: &[u8], count: usize) {
    for number in 0..count.min((page.len() - 4) / 8) {
        let id = &page[4 + 8 * number..12 + 8 * number];
        if id[0] != 0 && is_id(id) {
            found.bank(format!("Bank {number}"), id);
        }
    }
}

/// What opens a locked drive. It gets the drive's signature page and returns the one the open drive gives.
pub(crate) type Open<'a> = &'a dyn Fn(&mut Session, &[u8]) -> Result<Vec<u8>, String>;

/// The request for the signature page, and the reads of its answer.
pub(crate) fn state_page(session: &mut Session) -> Result<Vec<u8>, String> {
    ask_with_state(session, UNLOCK_STATE)
}

pub(crate) fn info(session: &mut Session, dumps: bool, open: Option<Open>) -> Result<Found, String> {
    let mut found = Found::default();
    if let Err(why) = read_all(session, &mut found, dumps, open) {
        found.notes.push(format!("SSID stopped there: {why}"));
    }
    Ok(found)
}

/// Keeps a page for saving. Unlike `Session::kept`, a page of zeros is an answer here too.
fn keep(found: &mut Found, name: &str, page: &[u8]) {
    if page.iter().any(|byte| *byte != 0) {
        found.pages.push((name.to_string(), page.to_vec()));
    }
}

/// Everything in the order of sf_info. The first command that fails ends the run.
fn read_all(session: &mut Session, found: &mut Found, dumps: bool, open: Option<Open>) -> Result<(), String> {
    let mut state = state_page(session)?;
    // A drive that answers with nothing but zeros has no such channel, so nothing more is sent.
    if state.iter().all(|byte| *byte == 0) {
        return Ok(());
    }
    keep(found, "Drive signature", &state);
    let family = match state[0x2B] {
        0x00 => Some("SF-1000"),
        0x26 => Some("SF-2000"),
        0x36 => Some("SF-3700"),
        0x46 => Some("SF-3500"),
        0x56 => Some("SF-4500"),
        _ => None,
    };
    found.controller = family.map(|family| format!("SandForce {family}"));
    found.fact("Signature", signature(&state));
    let step = match (family, state[0x29]) {
        (Some("SF-2000"), 0x10) => " (A01)",
        (Some("SF-2000"), 0x20) => " (B01)",
        (Some("SF-2000"), 0x30) => " (B02)",
        (Some("SF-2000"), 0x40) => " (B02CuPd)",
        (Some("SF-2000"), 0x50) => " (B03)",
        (Some("SF-3700" | "SF-3500" | "SF-4500"), revision) => match revision >> 4 {
            1 => " (A0)",
            2 => " (A1)",
            3 => " (B0)",
            _ => "",
        },
        _ => "",
    };
    found.fact("Hardware revision", format!("{:02X}{:02X}{:02X}{:02X}{step}", state[0x29], state[0x28], state[0x2B], state[0x2A]));
    if let Some(open) = open {
        state = open(session, &state)?;
    }
    // Without the signature in the configuration block, VLO's tool takes the storage driver for faulty and reads less.
    let mut complete = true;
    if state[4] == 0 {
        found.notes.push("The drive is locked. SSID holds no key to open it, so only the crash records, SMART and the self test were read.".to_string());
    } else {
        complete = opened(session, found, &state, family == Some("SF-2000"))?;
    }
    crash_records(session, found, dumps, complete)?;
    session.ata(smart_enable())?;
    let data = session.ata(smart_read())?.data;
    if data.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0 || data.iter().all(|byte| *byte == 0) {
        found.notes.push("The checksum of the SMART data is wrong.".to_string());
    }
    keep(found, "SMART data", &data);
    let settings = session.ata(long_log(0xF8, 1))?.data;
    keep(found, "Self test settings", &settings);
    self_test_settings(found, &settings);
    let result = session.ata(long_log(0xF9, 4))?.data;
    keep(found, "Self test result", &result);
    self_test_result(found, &result);
    Ok(())
}

/// Text stored with the two bytes of every pair swapped.
fn swapped(bytes: &[u8]) -> String {
    let plain: Vec<u8> = bytes.chunks_exact(2).flat_map(|pair| [pair[1], pair[0]]).collect();
    text(&plain)
}

fn on(flags: u32, bit: u32) -> &'static str {
    if flags & bit != 0 { "Enable" } else { "Disable" }
}

/// What only an unlocked drive gives. False when the configuration block shows a faulty driver.
fn opened(session: &mut Session, found: &mut Found, state: &[u8], sf2000: bool) -> Result<bool, String> {
    let page = ask_with_state(session, FIRMWARE)?;
    keep(found, "Firmware and flash", &page);
    found.firmware = Some(swapped(&page[..0x10])).filter(|text| !text.is_empty());
    found.fact("Firmware", swapped(&page[..0x10]));
    found.fact("Firmware text", swapped(&page[0x5A..0xAA]));
    found.fact("Configuration file", swapped(&page[0xAA..0xFA]));
    found.fact("ROM version", swapped(&page[0x20..0x30]));
    found.fact("Flash ID the firmware was set up for", page[0x48..0x50].iter().map(|byte| format!("0x{byte:x}")).collect::<Vec<_>>().join(", "));
    found.fact("Page size", u16_at(&page, 0x40));
    found.fact("Chip enables", page[0x42]);
    found.fact("Sectors per page", page[0x44]);
    found.fact("Dies per chip enable", page[0xFA]);
    found.fact("Blocks per die", u16_at(&page, 0xFC));
    found.fact("Pages per block", u16_at(&page, 0xFE));
    found.fact("Raw size", u32_at(&page, 0x100));
    found.fact("Erase cycles the flash is made for", u32_at(&page, 0x104));

    let format = ask(session, FORMAT, 1)?;
    keep(found, "Format information", &format);
    for (name, at) in [("Most erase cycles allowed", 4), ("Erase cycles used", 8)] {
        match u32_at(&format, 4) {
            0 => found.fact(name, "not reported by this firmware"),
            _ => found.fact(name, u32_at(&format, at)),
        }
    }
    let seconds = u32_at(&format, 0xC);
    match seconds {
        0 => found.fact("Life in seconds", "0 (Not Set)"),
        _ => found.fact("Life in seconds", format!("{seconds} ({} year warranty)", seconds / 31_536_000)),
    }
    found.fact("Sectors for the computer", u32_at(&format, 0x10));
    found.fact("Sector size", u16_at(&format, 0x14));
    found.fact("Sector alignment", format!("+{}", format[0x16]));
    found.fact("Flash maker and device bytes", format!("0x{:02x},0x{:02x}", format[0x18], format[0x19]));
    found.fact("Serial output", match u16_at(&format, 0x1C) {
        0 => "Default(Off)".to_string(),
        1 => "Disable Bad Block Output".to_string(),
        2 => "Enable Bad Block Output".to_string(),
        other => other.to_string(),
    });
    let flags = u32_at(&format, 0x28);
    for (name, bit) in [("Erase R block", 0x01), ("Panic handling", 0x02), ("Panic on SATA error", 0x08), ("Write throttling test mode", 0x20)] {
        found.fact(name, on(flags, bit));
    }
    found.fact("R.A.I.S.E.", if flags & 0x40 == 0 { "Enable" } else { "Disable" });

    // The first answer tells how many there are, the second is as long as they need.
    let first = ask(session, FLASH, 1)?;
    found.fact("Flash chip enables", first[0]);
    let sectors = (first[0] / 64 + 1).min(2);
    let ids = ask(session, FLASH, sectors)?;
    keep(found, "Flash IDs", &ids);
    banks(found, &ids, usize::from(ids[0]));

    let configuration = ask(session, CONFIGURATION, if sf2000 { 7 } else { 4 })?;
    keep(found, "Configuration block", &configuration);
    let complete = configuration[0x610..0x615] == state[0x10..0x15];
    if complete {
        if sf2000 {
            settings(found, &configuration);
        }
        smart_attributes(found, &configuration);
    } else {
        found.notes.push("The configuration block does not carry the drive's signature where it should. VLO's tool takes this for a faulty storage driver: the settings are not shown, and the defect lists are read only in part.".to_string());
    }

    defects(session, found, [FACTORY_COUNT, FACTORY_LIST], 4, "Factory", complete)?;
    defects(session, found, [LATER_COUNT, LATER_LIST], 1, "Later", complete)?;
    Ok(complete)
}

/// A count in the first byte, then entries of eight bytes, up to 64 in each sector, that end at bus FFh.
fn defects(session: &mut Session, found: &mut Found, requests: [&[u8]; 2], sectors: u8, kind: &str, complete: bool) -> Result<(), String> {
    let count = ask(session, requests[0], sectors)?[0];
    found.fact(&format!("{kind} defect list entries"), count);
    if count == 0 {
        return Ok(());
    }
    let sectors = if complete { count.div_ceil(64) } else { 1 };
    let list = ask(session, requests[1], sectors)?;
    keep(found, &format!("{kind} defect list"), &list);
    let mut total = 0;
    let rows = list
        .chunks_exact(8)
        .take_while(|entry| entry[0] != 0xFF)
        .enumerate()
        .map(|(number, entry)| {
            total += entry[6].count_ones();
            let lanes: String = (0..4).rev().map(|lane| if entry[6] >> lane & 1 != 0 { 'B' } else { '_' }).collect();
            let mut row: Vec<String> = vec![number.to_string()];
            row.extend(entry[..4].iter().map(|byte| byte.to_string()));
            row.extend([u16_at(entry, 4).to_string(), lanes, entry[6].count_ones().to_string()]);
            row
        })
        .collect();
    found.fact(&format!("{kind} defects"), total);
    found.table(&format!("{kind} defects"), &["Entry", "Bus", "CE", "Die", "Plane", "Block", "Lanes 3210", "Defects"], rows);
    Ok(())
}

/// Thirty entries of four bytes: attribute, inner number, threshold, flags.
pub(crate) fn smart_attributes(found: &mut Found, configuration: &[u8]) {
    let rows: Vec<Vec<String>> = configuration[0x704..0x704 + 30 * 4]
        .chunks_exact(4)
        .enumerate()
        .filter(|(_, entry)| entry.iter().any(|byte| *byte != 0))
        .map(|(number, entry)| vec![format!("{number:02}"), format!("0x{:02x}", entry[0]), format!("0x{:02x}", entry[1]), entry[2].to_string(), format!("0x{:02x}", entry[3])])
        .collect();
    if rows.is_empty() {
        found.fact("SMART attributes in the settings", "default");
    } else {
        found.fact("SMART attributes in the settings", rows.len());
    }
    found.table("SMART attributes set up in the drive", &["Entry", "Attribute", "Inner number", "Threshold", "Flags"], rows);
}

/// One line of the configuration block: `width` bits from bit `shift` of byte `at`, and the tool's words for its values.
pub(crate) struct Setting {
    pub(crate) group: &'static str,
    pub(crate) name: &'static str,
    pub(crate) at: usize,
    pub(crate) shift: u32,
    pub(crate) width: u32,
    /// The power management version that has this line.
    pub(crate) version: Option<u8>,
    words: &'static [(u32, &'static str)],
}

const WORDS_1: &[(u32, &str)] = &[(0, "(Default)"), (1, "(Not Supported)"), (2, "(Supported)")];
const WORDS_2: &[(u32, &str)] = &[(0, "(Default)"), (1, "(PHY Active)"), (2, "(PHY Partial)"), (3, "(PHY Partial to Slumber)"), (4, "(PHY Slumber)")];
const WORDS_3: &[(u32, &str)] = &[(0, "(Default)"), (1, "(PS0)"), (2, "(PS4)"), (3, "(PS3)"), (4, "(PS6)")];
const WORDS_4: &[(u32, &str)] = &[(0, "(Default)"), (1, "(LM75 or TMP102)"), (2, "(LM73)"), (255, "(Disabled)")];
const WORDS_5: &[(u32, &str)] = &[(0, "(Default)"), (1, "(Off)"), (2, "(Temperature Threshold Event Log)"), (3, "(Temperature Threshold Event Log, Light Write Speed SATA Throttling)"), (5, "(Temperature Threshold Event Log, Heavy Write Speed SATA Throttling)"), (7, "(Temperature Threshold Event Log, Data Harden & Shutdown)"), (8, "(Temperature Threshold Event Log, PLL/2)"), (9, "(Temperature Threshold Event Log, PLL/4)"), (10, "(Temperature Threshold Event Log, PLL/2 and Heavy Write Speed SATA Throttling)"), (11, "(Temperature Threshold Event Log, PLL/4 and Heavy Write Speed SATA Throttling)")];
const WORDS_6: &[(u32, &str)] = &[(0, "(Default)"), (1, "(Off)"), (2, "(Temperature Threshold Event Log)"), (7, "(Temperature Threshold Event Log, Data Harden & Shutdown)")];
const WORDS_7: &[(u32, &str)] = &[(0, "(Default)"), (1, "(Enabled (default))"), (2, "(Disabled)")];

pub(crate) const SETTINGS: &[Setting] = &[
    Setting { group: "General", name: "UART freq", at: 0x600, shift: 0, width: 32, version: None, words: &[] },
    Setting { group: "General", name: "SATA Status Coalescing", at: 0x604, shift: 0, width: 16, version: None, words: &[] },
    Setting { group: "General", name: "Compressible data performance tuning option", at: 0x604, shift: 1, width: 2, version: None, words: &[(0, "(no tuning for compr. data)"), (1, "(tuning opt1 for compr. data)")] },
    Setting { group: "General", name: "Serial Output Control", at: 0x604, shift: 3, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Conditional serial output)"), (2, "(Unconditional serial output)")] },
    Setting { group: "General", name: "Write Speed Limit", at: 0x63E, shift: 0, width: 16, version: None, words: &[(0, "(Off)")] },
    Setting { group: "Led Settings", name: "Activity LED Polarity", at: 0x606, shift: 0, width: 1, version: None, words: &[(0, "(Normal)"), (1, "(Inverted)")] },
    Setting { group: "Led Settings", name: "Fault LED Polarity", at: 0x606, shift: 1, width: 1, version: None, words: &[(0, "(Normal)"), (1, "(Inverted)")] },
    Setting { group: "Led Settings", name: "LED Blink Rate", at: 0x606, shift: 4, width: 2, version: None, words: &[(0, "(250ms)"), (1, "(500ms)")] },
    Setting { group: "Power Management Settings", name: "Power Management Version", at: 0x68E, shift: 0, width: 4, version: None, words: &[(0, "(SF1)"), (1, "(B02)"), (2, "(B01)")] },
    Setting { group: "Power Management Settings", name: "Sleep command mode", at: 0x680, shift: 0, width: 4, version: Some(0), words: &[(0, "(Default)"), (1, "(Most power saved: core power off)"), (2, "(Least power saved: core power on)")] },
    Setting { group: "Power Management Settings", name: "IDLE command mode", at: 0x680, shift: 4, width: 4, version: Some(0), words: &[(0, "(Default)"), (1, "(Most power saved: phy slumber, pll bypass)"), (2, "(Middle power saved: phy slumber)"), (3, "(Least power saved: phy partial)")] },
    Setting { group: "Power Management Settings", name: "PS1 Support", at: 0x680, shift: 0, width: 4, version: Some(1), words: &[(0, "(Default)"), (1, "(Yes)"), (2, "(No)")] },
    Setting { group: "Power Management Settings", name: "HIPM Support", at: 0x681, shift: 0, width: 4, version: Some(1), words: &[(0, "(Default)"), (1, "(NACK/Off)"), (2, "(ACK/On)")] },
    Setting { group: "Power Management Settings", name: "DIPM Support", at: 0x681, shift: 4, width: 4, version: Some(1), words: WORDS_1 },
    Setting { group: "Power Management Settings", name: "Auto-Partial to Slumber Timer for Active PS0 State", at: 0x682, shift: 0, width: 8, version: Some(1), words: &[(0, "(Default (10 ms))"), (1, "(0.5 ms)"), (2, "(2 ms)"), (3, "(5 ms)"), (4, "(10 ms)"), (5, "(15 ms)"), (6, "(25 ms)")] },
    Setting { group: "Power Management Settings", name: "Auto-Partial to Slumber Timer PS States other than PS0", at: 0x683, shift: 0, width: 8, version: Some(1), words: &[(0, "(Default (0 ms))"), (1, "(0.5 ms)"), (2, "(1 ms)"), (3, "(5 ms)"), (4, "(10 ms)")] },
    Setting { group: "Power Management Settings", name: "HIPM Auto-Partial Slumber Behavior", at: 0x684, shift: 0, width: 4, version: Some(1), words: &[(0, "(Default)"), (1, "(Require Set Features Enable)"), (2, "(Always Support Auto-Partial to Slumber)")] },
    Setting { group: "Power Management Settings", name: "w76b9 Supports Partial and Slumber IPM States (HIPM)", at: 0x686, shift: 0, width: 2, version: Some(1), words: WORDS_1 },
    Setting { group: "Power Management Settings", name: "w76b13 Supports Host Automatic Partial to Slumber Transitions (HIPM)", at: 0x686, shift: 2, width: 2, version: Some(1), words: WORDS_1 },
    Setting { group: "Power Management Settings", name: "w76b14 Supports Device Automatic Partial to Slumber Transitions (DIPM)", at: 0x686, shift: 4, width: 2, version: Some(1), words: WORDS_1 },
    Setting { group: "Power Management Settings", name: "w78b3 Supports Device Initiating Interface Power Management Request", at: 0x686, shift: 6, width: 2, version: Some(1), words: WORDS_1 },
    Setting { group: "Power Management Settings", name: "Auto Quick Idle Timer", at: 0x685, shift: 0, width: 4, version: Some(1), words: &[(0, "(Default (50ms))"), (1, "(20 ms)"), (2, "(30 ms)"), (3, "(40 ms)"), (4, "(50 ms)"), (5, "(60 ms)"), (6, "(70 ms)"), (7, "(80 ms)"), (8, "(90 ms)"), (9, "(100 ms)"), (10, "(110 ms)"), (11, "(120 ms)"), (12, "(130 ms)"), (13, "(140 ms)"), (14, "(150 ms)"), (15, "(Disable(will stay in PS0 for 750 ms))")] },
    Setting { group: "Power Management Settings", name: "DIPM Slumber COMWAKE", at: 0x684, shift: 4, width: 4, version: Some(1), words: &[(0, "(Default (Disabled))"), (1, "(Disabled)"), (2, "(Enabled)")] },
    Setting { group: "Power Management Settings", name: "w79b7 Supports Device APS Software Settings Preservation (SSP)", at: 0x687, shift: 2, width: 2, version: Some(1), words: WORDS_1 },
    Setting { group: "Power Management Settings", name: "w78b10 Supports DIPM Software Settings Preservation (SSP)", at: 0x687, shift: 0, width: 2, version: Some(1), words: WORDS_1 },
    Setting { group: "Power Management Settings", name: "Auto PS1", at: 0x685, shift: 4, width: 4, version: Some(1), words: &[(0, "(Default (750ms))"), (1, "(750 ms)"), (2, "(2 s)"), (3, "(1.5 s)"), (4, "(1 s)"), (5, "(600 ms)"), (6, "(450 ms)"), (7, "(300 ms)")] },
    Setting { group: "DevSleep Settings", name: "DevSleep Support", at: 0x688, shift: 0, width: 2, version: Some(1), words: WORDS_1 },
    Setting { group: "DevSleep Settings", name: "DevSleep Wakeup with COMWAKE", at: 0x688, shift: 4, width: 2, version: Some(1), words: WORDS_1 },
    Setting { group: "Power Management Settings", name: "Active State Power Mode", at: 0x680, shift: 0, width: 4, version: Some(2), words: &[(0, "(Default)"), (1, "(PS0)")] },
    Setting { group: "Power Management Settings", name: "DIPM Behavior in Active State", at: 0x680, shift: 4, width: 4, version: Some(2), words: WORDS_2 },
    Setting { group: "Power Management Settings", name: "HIPM Behavior in Active State", at: 0x681, shift: 0, width: 4, version: Some(2), words: &[(0, "(Default)"), (1, "(HIPM ACK)"), (2, "(HIPM NAK)")] },
    Setting { group: "Power Management Settings", name: "Auto Idle Enable", at: 0x681, shift: 4, width: 2, version: Some(2), words: &[(0, "(Default)"), (1, "(Enable)"), (2, "(Disable)")] },
    Setting { group: "Power Management Settings", name: "Idle State Power Mode", at: 0x682, shift: 0, width: 4, version: Some(2), words: WORDS_3 },
    Setting { group: "Power Management Settings", name: "DIPM Behavior in Idle State", at: 0x682, shift: 4, width: 4, version: Some(2), words: WORDS_2 },
    Setting { group: "Power Management Settings", name: "HIPM Behavior in Idle State", at: 0x683, shift: 0, width: 4, version: Some(2), words: &[(0, "(Default)"), (1, "(HIPM ACK)"), (2, "(HIPM NAK)")] },
    Setting { group: "Power Management Settings", name: "Standby State Power Mode", at: 0x684, shift: 0, width: 4, version: Some(2), words: WORDS_3 },
    Setting { group: "Power Management Settings", name: "DIPM Behavior in Standby State", at: 0x684, shift: 4, width: 4, version: Some(2), words: WORDS_2 },
    Setting { group: "Power Management Settings", name: "HIPM Behavior in Standby State", at: 0x685, shift: 0, width: 4, version: Some(2), words: &[(0, "(Default)"), (1, "(HIPM ACK)"), (2, "(HIPM NAK)")] },
    Setting { group: "Power Management Settings", name: "Sleep State Power Mode", at: 0x686, shift: 0, width: 4, version: Some(2), words: &[(0, "(Default)"), (1, "(PS0)"), (2, "(PS4)"), (3, "(PS3)"), (4, "(PS6)"), (5, "(PS1)")] },
    Setting { group: "Power Management Settings", name: "DIPM Behavior in Sleep State", at: 0x686, shift: 4, width: 4, version: Some(2), words: WORDS_2 },
    Setting { group: "Power Management Settings", name: "HIPM Behavior in Sleep State", at: 0x687, shift: 0, width: 4, version: Some(2), words: &[(0, "(Default)"), (1, "(HIPM ACK)"), (2, "(HIPM NAK)")] },
    Setting { group: "Power Management Settings", name: "Auto slumber timer", at: 0x688, shift: 0, width: 8, version: Some(2), words: &[] },
    Setting { group: "Power Management Settings", name: "CMU power down", at: 0x68A, shift: 0, width: 4, version: Some(2), words: &[(0, "(Default)"), (1, "(Enable)"), (2, "(Disable)")] },
    Setting { group: "Power Management Settings", name: "Dual-align BIST Feature", at: 0x644, shift: 0, width: 2, version: Some(2), words: &[(0, "(Default)"), (1, "(Disable Dual-align BIST Feature (default))")] },
    Setting { group: "Sensor 1:", name: "Device ID", at: 0x690, shift: 0, width: 8, version: None, words: WORDS_4 },
    Setting { group: "Sensor 1:", name: "Device Address", at: 0x691, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Sensor 1:", name: "Max Temperature Threshold Level 1 Entry Point (MT1)", at: 0x692, shift: 0, width: 8, version: None, words: &[(0, "(Default - 65C)")] },
    Setting { group: "Sensor 1:", name: "Max Temperature Threshold Level 2 Entry Point (MT2)", at: 0x693, shift: 0, width: 8, version: None, words: &[(0, "(Default - 70C)")] },
    Setting { group: "Sensor 1:", name: "Min Temperature Threshold (LT1)", at: 0x694, shift: 0, width: 8, version: None, words: &[(0, "(Default - 0C)")] },
    Setting { group: "Sensor 1:", name: "Max Temperature Threshold Behavior for MT1 (MT1B)", at: 0x695, shift: 0, width: 4, version: None, words: WORDS_5 },
    Setting { group: "Sensor 1:", name: "Max Temperature Threshold Behavior for MT2 (MT2B)", at: 0x695, shift: 4, width: 4, version: None, words: WORDS_5 },
    Setting { group: "Sensor 1:", name: "Min Temperature Threshold Behavior (LT1B)", at: 0x696, shift: 0, width: 8, version: None, words: WORDS_6 },
    Setting { group: "Sensor 1:", name: "Max Temperature Threshold Level 1 Return Point (MTR1)", at: 0x697, shift: 0, width: 8, version: None, words: &[(0, "(Default - MT1)")] },
    Setting { group: "Sensor 2:", name: "Device ID", at: 0x698, shift: 0, width: 8, version: None, words: WORDS_4 },
    Setting { group: "Sensor 2:", name: "Device Address", at: 0x699, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Sensor 2:", name: "Max Temperature Threshold Level 1 Entry Point (MT1)", at: 0x69A, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Sensor 2:", name: "Max Temperature Threshold Level 2 Entry Point (MT2)", at: 0x69B, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Sensor 2:", name: "Min Temperature Threshold (LT1)", at: 0x69C, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Sensor 2:", name: "Max Temperature Threshold Behavior for MT1 (MT1B)", at: 0x69D, shift: 0, width: 4, version: None, words: WORDS_5 },
    Setting { group: "Sensor 2:", name: "Max Temperature Threshold Behavior for MT2 (MT2B)", at: 0x69D, shift: 4, width: 4, version: None, words: WORDS_5 },
    Setting { group: "Sensor 2:", name: "Min Temperature Threshold Behavior (LT1B)", at: 0x69E, shift: 0, width: 8, version: None, words: WORDS_6 },
    Setting { group: "Sensor 2:", name: "Max Temperature Threshold Level 1 Return Point (MTR1)", at: 0x69F, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Security Erase Options", name: "Security Erase Behavior", at: 0x6A2, shift: 0, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Standard)"), (2, "(Expanded)")] },
    Setting { group: "Security Erase Options", name: "Enhanced Security Erase Behavior (Military Erase)", at: 0x6A3, shift: 0, width: 4, version: None, words: &[(0, "(Default)"), (1, "(NSA/CSS 9-12)"), (2, "(NSA/CSS 130-2)"), (3, "(DoD 5220.22-M NISPOM)"), (4, "(DoD 5220.22-M NISPOM Sup 1)"), (5, "(US Army 380-9)"), (6, "(Navy NAVSO P-5239-26)"), (7, "(Air Force AFSSI 5020)"), (8, "(IRIG 106-2007)"), (9, "(Custom Erase)"), (10, "Expanded Security Erase unit)"), (11, "Crypto erase only)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Flush Cache Behavior", at: 0x6A4, shift: 0, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Enable Checkpoint)"), (2, "(Disable Checkpoint)")] },
    Setting { group: "SATA Command and Firmware Options", name: "ATA Security Set Enable", at: 0x6A4, shift: 2, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Off)"), (2, "(On)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Spread Spectrum Clocking Enable", at: 0x6A4, shift: 4, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Off)"), (2, "(On)")] },
    Setting { group: "SATA Command and Firmware Options", name: "SATA Link Handling on Reboot", at: 0x6A4, shift: 6, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Maintain SATA Link)"), (2, "(Drop SATA Link)")] },
    Setting { group: "SATA Command and Firmware Options", name: "ACS2 Support", at: 0x647, shift: 6, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Disabled)"), (2, "(Enabled)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Failed Secure Unlock Delay Enable", at: 0x6A5, shift: 2, width: 2, version: None, words: &[(0, "(Default(No delay))"), (1, "(Enable 2 Sec delay after a failed try)"), (2, "(Disable 2 Sec delay after a failed try)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Seek Complete in Error Status", at: 0x643, shift: 2, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Set seek complete in error status (0x51 will be sent on cmd abort))"), (2, "(Reset seek complete in error status (0x41 will be sent on cmd abort))")] },
    Setting { group: "SATA Command and Firmware Options", name: "Read Long with Retry and without Retry", at: 0x664, shift: 0, width: 2, version: None, words: WORDS_7 },
    Setting { group: "SATA Command and Firmware Options", name: "Read Sectors without Retry", at: 0x644, shift: 2, width: 2, version: None, words: WORDS_7 },
    Setting { group: "SATA Command and Firmware Options", name: "Write DMA without Retry", at: 0x644, shift: 4, width: 2, version: None, words: WORDS_7 },
    Setting { group: "SATA Command and Firmware Options", name: "Write Long with Retry and without Retry", at: 0x644, shift: 6, width: 2, version: None, words: WORDS_7 },
    Setting { group: "SATA Command and Firmware Options", name: "Max SATA Link Rate", at: 0x641, shift: 0, width: 8, version: None, words: &[(0, "(Default)"), (1, "(1.5 GBs)"), (2, "(3 GBs)"), (3, "(6 GBs)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Deterministic Trim Setting", at: 0x640, shift: 0, width: 8, version: None, words: &[(0, "(Default)"), (1, "(Disable)"), (2, "(Enable)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Controller Drive Strength Rate", at: 0x66A, shift: 0, width: 4, version: None, words: &[(0, "(Default)"), (1, "(-5)"), (2, "(-4)"), (3, "(-3)"), (4, "(-2)"), (5, "(-1)"), (6, "(Firmware setting based on die per lane (default))"), (7, "(+1)"), (8, "(+2)"), (9, "(+3)"), (10, "(+4)"), (11, "(+5)")] },
    Setting { group: "SATA Command and Firmware Options", name: "PHY Setting", at: 0x671, shift: 0, width: 8, version: None, words: &[(0, "(Default)"), (1, "(5.0.2 Settings)"), (2, "(5.0.3 Settings)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Controller Slew Rate", at: 0x66A, shift: 4, width: 4, version: None, words: &[(0, "(Default)"), (1, "(High(default))"), (2, "(Low)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Put SIG FIS Delay", at: 0x6A5, shift: 0, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Enable)"), (2, "(Disable)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Set Multiple Handling", at: 0x643, shift: 4, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Abort)"), (2, "(Complete)")] },
    Setting { group: "SATA Command and Firmware Options", name: "TRIM Timer Abort", at: 0x6A6, shift: 0, width: 1, version: None, words: &[(0, "(Enable(Default))"), (1, "(Disable)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Trim Support/Setting Word 169 Bit 0", at: 0x552, shift: 0, width: 1, version: None, words: &[(0, "(Default(Firmware default setting))"), (1, "(Disable)")] },
    Setting { group: "SATA Command and Firmware Options", name: "RDD1 Optimization", at: 0x665, shift: 5, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Enable(Default))"), (2, "(Disable)")] },
    Setting { group: "SATA Command and Firmware Options", name: "Security Unlock Drive", at: 0x676, shift: 0, width: 2, version: None, words: &[(0, "(Default(Compare Master Password))"), (1, "(Compare Master Password)"), (2, "(Return Success)"), (3, "(Abort Command)")] },
    Setting { group: "Power Throttling Options", name: "Average Power Level 0-100", at: 0x649, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Power Throttling Options", name: "Maximum Power Level 0-100", at: 0x648, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Power Throttling Options", name: "Power Throttling Upon Unsafe Shutdown", at: 0x667, shift: 2, width: 2, version: None, words: &[(0, "(Default)"), (1, "(Enabled)"), (2, "(Disabled (default))")] },
    Setting { group: "Dynamic Read Scrub", name: "Read Scrub Enabled", at: 0x658, shift: 0, width: 8, version: None, words: &[(0, "(Default (Enabled))"), (1, "(Enabled (Only Normal Read Scrub enabled))"), (2, "(Disabled (Both Normal Read Scrub and Dynamic Read Scrub disabled))")] },
    Setting { group: "Dynamic Read Scrub", name: "Dynamic Read Scrub End Range1", at: 0x65A, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Dynamic Read Scrub", name: "Dynamic Read Scrub Rate Range1", at: 0x65B, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Dynamic Read Scrub", name: "Dynamic Read Scrub End Range2", at: 0x65C, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Dynamic Read Scrub", name: "Dynamic Read Scrub Rate Range2", at: 0x65D, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Dynamic Read Scrub", name: "Dynamic Read Scrub End Range3", at: 0x65E, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Dynamic Read Scrub", name: "Dynamic Read Scrub Rate Range3", at: 0x65F, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Dynamic Read Scrub", name: "Dynamic Read Scrub End Range4", at: 0x660, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Dynamic Read Scrub", name: "Dynamic Read Scrub Rate Range4", at: 0x661, shift: 0, width: 8, version: None, words: &[] },
    Setting { group: "Low Level Format Settings", name: "Number of entries in Max LBA Setting", at: 0x6AE, shift: 0, width: 16, version: None, words: &[] },
    Setting { group: "Host Protected Area", name: "Host Protected Access", at: 0x909, shift: 2, width: 1, version: None, words: &[(0, "(Always Reset HPA State On COMRESET)"), (1, "(Reset only if SSP is disabled)")] },
    Setting { group: "End of Life Behavior", name: "Enable End of Life", at: 0x90C, shift: 0, width: 8, version: None, words: &[(0, "(Default (EOL Enabled))"), (1, "(EOL Enabled)"), (2, "(EOL Disabled)")] },
    Setting { group: "End of Life Behavior", name: "EOL Threshold 1 Type", at: 0x90E, shift: 0, width: 4, version: None, words: &[(0, "(Default (SSD Life Left))"), (1, "(SSD Life Left)")] },
    Setting { group: "End of Life Behavior", name: "EOL Threshold 1 Percentage", at: 0x90E, shift: 4, width: 4, version: None, words: &[] },
    Setting { group: "End of Life Behavior", name: "EOL Threshold 1 Behavior", at: 0x90F, shift: 4, width: 4, version: None, words: &[(0, "(Default (Light Write Throttling))"), (1, "(Light Write Throttling)"), (2, "(Heavy Write Throttling)")] },
    Setting { group: "End of Life Behavior", name: "EOL Threshold 2 Type", at: 0x910, shift: 0, width: 4, version: None, words: &[(0, "(Default (SSD Life Left))"), (1, "(SSD Life Left)")] },
    Setting { group: "End of Life Behavior", name: "EOL Threshold 1 Percentage", at: 0x910, shift: 4, width: 4, version: None, words: &[] },
    Setting { group: "End of Life Behavior", name: "EOL Threshold 1 Behavior", at: 0x911, shift: 4, width: 4, version: None, words: &[(0, "(Default (Heavy Write Throttling))"), (1, "(Heavy Write Throttling)")] },
];

/// How a value is read where it is not a plain number.
pub(crate) fn shown(setting: &Setting, raw: u32) -> String {
    let number = match (setting.at, setting.width) {
        (0x600, 32) => (raw as i32).to_string(),
        (0x694, 8) => (raw as u8 as i8).to_string(),
        _ => raw.to_string(),
    };
    let words = if setting.at == 0x604 && setting.width == 16 {
        if raw & 1 == 1 { "(Enabled)" } else { "" }
    } else {
        setting.words.iter().find(|(value, _)| *value == raw).map_or("", |(_, words)| words)
    };
    format!("{number} {words}").trim_end().to_string()
}

fn settings(found: &mut Found, block: &[u8]) {
    let version = block[0x68E] & 0x0F;
    let mut rows = Vec::new();
    for setting in SETTINGS.iter().filter(|setting| setting.version.is_none_or(|wanted| wanted == version)) {
        let raw = (u32_at(block, setting.at) >> setting.shift) & (u32::MAX >> (32 - setting.width));
        rows.push(vec![setting.group.to_string(), setting.name.to_string(), shown(setting, raw)]);
        if setting.at == 0x6AE {
            // One entry for each size a drive can be formatted to, at most ten.
            for entry in 0..usize::from(u16_at(block, 0x6AE).min(10)) {
                for (name, value) in [
                    ("Sub-Sector Size", u32::from(u16_at(block, 0x6B0 + 16 * entry))),
                    ("Pattern Size", u32::from(block[0x6B1 + 8 * entry])),
                    ("Sub-Sector and Patterns per sector", u32::from(block[0x6B2 + 8 * entry])),
                    ("Max LBA Count", u32_at(block, 0x6B4 + 8 * entry)),
                ] {
                    rows.push(vec![setting.group.to_string(), format!("{name} [{entry}]"), (value as i32).to_string()]);
                }
            }
        }
    }
    found.table("Settings", &["Group", "Setting", "Value"], rows);
}

/// Four entries of 36 bytes. Each record that is there is asked for, and its first 8 KB hold the times.
fn crash_records(session: &mut Session, found: &mut Found, dumps: bool, complete: bool) -> Result<(), String> {
    let list = ask(session, DUMP_LIST, 1)?;
    keep(found, "Crash record list", &list);
    let entry = |number: usize| &list[36 * number..36 * number + 36];
    let count = (0..4).filter(|number| entry(*number).starts_with(b"PANIDUMP") && entry(*number)[0x20] & 1 != 0 && entry(*number)[0x22] & 1 != 0).count();
    found.fact("Crash records (panic dumps)", count);
    let rows = (0..4)
        .map(|number| {
            let bytes = entry(number);
            vec![
                number.to_string(),
                (u32_at(bytes, 0x08) as i32).to_string(),
                format!("0x{:08x}", u32_at(bytes, 0x0C)),
                format!("0x{:08x}", u32_at(bytes, 0x10)),
                (u32_at(bytes, 0x14) as i32).to_string(),
                (u32_at(bytes, 0x18) as i32).to_string(),
                format!("0x{:08x}", u32_at(bytes, 0x1C)),
                format!("0x{:04x}", u16_at(bytes, 0x20)),
                format!("0x{:04x}", u16_at(bytes, 0x22)),
            ]
        })
        .collect();
    found.table("Crash record list", &["Entry", "Accurev", "SyncCode", "UnlockLevel", "Size", "DataSize", "EPA", "Log Ok", "CRC Ok"], rows);
    if count == 0 || !complete {
        return Ok(());
    }
    for number in (0..4u8).filter(|number| u16_at(entry(usize::from(*number)), 0x20) != 0) {
        session.ata(write_log(&dump_request(number)))?;
        let size = u32_at(entry(usize::from(number)), 0x18);
        // A record is at most 8 MB here, whatever the drive claims.
        let parts = size.div_ceil(0x2000).min(if dumps { 1024 } else { 1 });
        let mut record = Vec::new();
        for _ in 0..parts {
            record.extend(session.ata(read_log(0xE1, 16))?.data);
        }
        if record.is_empty() {
            continue;
        }
        for (name, at) in [("accumulative time", 0x64), ("total up time", 0x68)] {
            let seconds = u32_at(&record, at);
            if seconds != 0 {
                found.fact(&format!("Crash record {number}, {name}"), format!("{} days {}:{:02}:{:02}", seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60, seconds % 60));
            }
        }
        if dumps {
            found.pages.push((format!("Crash record {number}"), record));
        }
    }
    Ok(())
}

/// The settings of the maker's self test: a test number, how many values follow, then pairs of a setting and its value.
fn self_test_settings(found: &mut Found, page: &[u8]) {
    let word = |at: usize| u32_at(page, 4 * at);
    let mut rows = Vec::new();
    let mut at = 0;
    while at + 1 < page.len() / 4 {
        let (test, count) = (word(at), word(at + 1) as usize);
        let name = match test {
            0x1001 => "Write",
            0x1002 => "Erase",
            0x1003 => "PhyBurnIn",
            0x1004 => "Delay",
            0x1005 => "Stress Mode",
            _ => break,
        };
        // The tool shows no values for an erase step.
        let shown = if test == 0x1002 { 0 } else { count };
        for pair in (0..shown).map(|pair| at + 2 + 2 * pair).take_while(|pair| pair + 1 < page.len() / 4) {
            let (setting, value) = (word(pair), word(pair + 1));
            let label = match (test, setting) {
                (0x1001 | 0x1005, 1) => "Number of Iterations",
                (0x1001, 2) | (0x1003, 2) => "Number of Seconds To Run",
                (0x1001, 3) => "Pattern to Write",
                (0x1001, 5) => "Skip Blocks",
                (0x1001, 6) | (0x1003, 6) => "Remain in MST Mode",
                (0x1001, 7) | (0x1003, 7) | (0x1005, 7) => "Blink Fault LED",
                (0x1001, 8) | (0x1003, 1) => "PHY Speed",
                (0x1001, 9) | (0x1005, 6) => "Cycle Timeout Seconds",
                (0x1001, 10) => "Bit Error Threshold",
                (0x1001, 11) | (0x1005, 3) => "Pick Random Blocks",
                (0x1001, 12) | (0x1005, 10) => "Do Not Erase Drive",
                (0x1001, 13) => "Record Cycle Start Time",
                (0x1001, 14) | (0x1003, 14) | (0x1005, 9) => "GPIO Pin Selection",
                (0x1001, 15) => "Disable Read Retry",
                (0x1001, 16) => "Enable Idle Write",
                (0x1004, 1) => "Delay interval in seconds",
                (0x1005, 2) => "Add Program Failures",
                (0x1005, 4) => "Data Pattern (lower pages)",
                (0x1005, 5) => "Data Pattern (upper pages)",
                (0x1005, 8) => "Record Cycle Write Time",
                _ => "",
            };
            let value = match label {
                "Pattern to Write" | "Data Pattern (lower pages)" | "Data Pattern (upper pages)" => format!("0x{value:04X}"),
                "PHY Speed" => format!("{value} {}", ["", "(1.5Gbps)", "(3Gbps)", "(6Gbps)"].get(value as usize).copied().unwrap_or("")).trim_end().to_string(),
                _ => value.to_string(),
            };
            rows.push(vec![name.to_string(), setting.to_string(), label.to_string(), value]);
        }
        at = count.saturating_mul(2).saturating_add(at + 2);
    }
    found.table("Self test settings", &["Test", "Number", "Setting", "Value"], rows);
}

/// The result of the maker's self test. Format 4 and later keep most values twelve bytes further forward.
fn self_test_result(found: &mut Found, page: &[u8]) {
    if page[..512].iter().all(|byte| *byte == 0) {
        return;
    }
    let word = |at: usize| u32_at(page, at);
    let version = word(0x08);
    found.fact("Self test, result format", version);
    found.fact("Self test, state", match word(0x10) {
        0 => "Not Activated".to_string(),
        1 => "Activated".to_string(),
        2 => "Running".to_string(),
        3 => "Waiting for Complete".to_string(),
        4 => "No Error".to_string(),
        8 => "Aborted".to_string(),
        9 => "Invalid Input".to_string(),
        10 => "Cycle Timed Out".to_string(),
        11 => "Log Read Failed".to_string(),
        other => other.to_string(),
    });
    let newer = version >= 4;
    let at = |old: usize, new: usize| if newer { new } else { old };
    found.fact("Self test, input offset", word(at(0x80, 0x74)));
    found.fact("Self test, current command", match word(at(0x84, 0x78)) {
        0x1001 => "Write".to_string(),
        0x1002 => "Erase".to_string(),
        0x1003 => "Phy BurnIn".to_string(),
        0x1004 => "Delay".to_string(),
        0x1005 => "Stress".to_string(),
        other => format!("0x{other:04x}"),
    });
    for (name, place) in [
        ("Self test, cycles required", at(0x88, 0x7C)),
        ("Self test, cycles complete", at(0x8C, 0x80)),
        ("Self test, elapsed time", at(0x98, 0x8C)),
        ("Self test, temperature at the start", at(0x9C, 0x90)),
        ("Self test, highest temperature", at(0xA0, 0x94)),
        ("Self test, grown bad blocks", 0xB4),
        ("Self test, program errors", at(0xAC, 0xA0)),
        ("Self test, errors RAISE could correct", at(0xA4, 0x98)),
        ("Self test, errors RAISE could not correct", at(0xA8, 0x9C)),
        ("Self test, erase errors", at(0xB0, 0xAC)),
    ] {
        found.fact(name, word(place));
    }
    if newer {
        for (name, place) in [("Self test, unintended erases", 0xB0), ("Self test, upper page program errors", 0xA4), ("Self test, lower page program errors", 0xA8)] {
            found.fact(name, word(place));
        }
    }
    // Reads by the number of wrong bits, for 0 to 31 bits. The first eight counts have an upper half of their own.
    let count = |bits: usize| u64::from(word(0xBC + 4 * bits)) + if bits < 8 { u64::from(word(0x13C + 4 * bits)) << 32 } else { 0 };
    let last = (1..32).rev().find(|bits| word(0xBC + 4 * bits) != 0).unwrap_or(31);
    let total: u64 = (0..=last).map(count).fold(0, u64::wrapping_add);
    let rows = (0..=last)
        .map(|bits| {
            let share = if total == 0 { 0.0 } else { count(bits) as f64 * 100.0 / total as f64 };
            let share = if share >= 0.01 { format!("{share:.2}%") } else { String::new() };
            vec![bits.to_string(), count(bits).to_string(), share]
        })
        .collect();
    found.table("Self test, reads by wrong bits", &["Bits", "Reads", "Share"], rows);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    #[test]
    fn a_drive_that_answers_with_zeros_gets_no_more_requests() {
        struct Zeros;
        impl crate::Wire for Zeros {
            fn send(&mut self, command: &Command) -> Result<crate::Reply, crate::Fault> {
                let length = match command { Command::Ata(Ata { data: Data::In(length), .. }) => *length, _ => 0 };
                Ok(crate::Reply { data: vec![0; length], ..crate::Reply::default() })
            }
        }
        for recipe in [&INFO, &DUMPS] {
            let (found, sent) = crate::run_alone(recipe, &crate::Drive::default(), &mut Zeros);
            assert!(found.is_err(), "{}", recipe.id);
            assert_eq!(sent, 4, "{}", recipe.id);
        }
    }

    #[test]
    fn no_request_starts_an_unlock() {
        // The unlock request has 1 in its first byte and C0h in its second.
        let mut payload = [0u8; 3];
        payload[..3].copy_from_slice(&[0x01, 0xC0, 0x01]);
        for recipe in [&INFO, &DUMPS, &FLASH_ID] {
            assert!(!(recipe.allows)(&Command::Ata(write_log(&payload))), "{} {}", recipe.id, hex(&payload));
        }
    }
}
