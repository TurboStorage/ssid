//! Phison's NVMe controllers from the E7 to the E31. Before every page the drive gets one command with no data that carries
//! Phison's fixed number, and then the page is read. The E7 has its own pages (C0h, C2h), the later ones are asked the way the
//! PS3112 is (D0h, D2h). Taken from phison_e7_flash_id 0.3a.
use crate::phison_pages::{bank_defects, erases, flash_temperatures, health, maker, plane_defects, plane_sectors, request, wish};
use crate::{cells, is_id, log_page, parameter_page, text, u16_at, u32_at, Bus, Command, Data, Drive, Found, Nvme, Recipe, Session};

pub const NVME: Recipe = Recipe {
    id: "phison-e7-nvme",
    maker: "Phison",
    chips: "PS5007 (E7), PS5008 (E8), PS5012 (E12) and the later ones up to PS5031 (E31)",
    bus: Bus::Nvme,
    sends: "SSID reads a few of the drive's logs, and for each of about 20 pages, plus one for each chip enable (up to 64), sends a command that carries Phison's fixed number, with 512 zero bytes, and then reads the page. On the E12 and later some of those pages ask the power and temperature chips on the board whether they are there. Nothing is written, loaded or unlocked. It is not known whether asking for a page changes anything. Experimental: tried on one locked E18 only, where it stops after the first page.",
    fits: |drive| rom_mode(drive).is_some() || drive.pci.0 == 0x1987,
    allows,
    read,
};

/// The same read, and on the E12, E16 and E18 a search of every address on the board for further chips.
pub const NVME_CHIPS: Recipe = Recipe {
    id: "phison-e7-nvme-chips",
    maker: "Phison",
    chips: "PS5012 (E12), PS5016 (E16) and PS5018 (E18)",
    bus: Bus::Nvme,
    sends: "Everything the plain read of this controller sends, and then 128 more requests that make the controller try every address on the board for a chip, each after the command with Phison's fixed number. It is not known what a chip on the board does when it is tried this way. Nothing is written, loaded or unlocked. Experimental: never tried on a real drive.",
    fits: |drive| rom_mode(drive).is_some() || drive.pci.0 == 0x1987,
    allows: allows_search,
    read: read_search,
};

/// The model and the start of the firmware name of a controller that runs from its ROM, and the last two digits of its number.
const ROM: &[(&str, &str, u8)] = &[
    ("PS5007(E7)", "E7RM01.0", 7), ("PS5007(E7)", "E7RM02.0", 7), ("PS5008(E8)", "E8RM01.0", 8), ("NVMe SSD", "ECRM0", 12), ("PCIe SSD", "EDRM0", 13),
    ("NVMe SSD", "EGRM0", 16), ("PCIe SSD", "EJRM0", 19), ("PCIe SSD", "ELRM0", 21), ("PCIe SSD", "ERRM0", 27), ("PCIe SSD", "EVRM0", 31),
];

fn rom_mode(drive: &Drive) -> Option<u8> {
    ROM.iter().find(|(model, firmware, _)| drive.model.starts_with(model) && drive.firmware.starts_with(firmware)).map(|(_, _, chip)| *chip)
}

/// The command with no data that goes before each page of the E7 and of a controller up to the E8 in ROM mode.
fn old_key() -> Nvme {
    Nvme { opcode: 0xC0, words: [0, 0, 0, 0xFAEF_FE6F, 0xE00E_5007, 0], ..Nvme::default() }
}

pub(crate) fn key() -> Nvme {
    Nvme { opcode: 0xD0, words: [0, 0, 0, 0xFAEF_FE6F, 0, 0xD291_0000], ..Nvme::default() }
}

/// A page of the E7: its length in bytes and the three values that name it.
fn old_page(length: usize, what: u32, size: u32, part: u32) -> Nvme {
    Nvme { opcode: 0xC2, words: [(length / 4) as u32, 0, what, size, part, 0], data: Data::In(length), ..Nvme::default() }
}

/// A page of a later controller. The request is that of the PS3112, in the command's last six words.
fn page_request(number: u32, first: u32, second: u32, sectors: u8) -> Nvme {
    let entry = wish(request(number, first, second, sectors));
    let words = [0x28, 0x2C, 0x30, 0x34, 0x38, 0x3C].map(|at| u32_at(&entry, at));
    Nvme { opcode: 0xD2, words, data: Data::In(usize::from(sectors) * 512), ..Nvme::default() }
}

const LOGS: [(u8, usize); 7] = [(0x05, 4096), (0xC0, 4096), (0xC4, 4096), (0xC5, 4096), (0xC5, 16384), (0xC6, 4096), (0x07, 512)];

fn allows(command: &Command) -> bool {
    let nvme = match command {
        Command::Nvme(nvme) if !matches!(nvme.opcode, 0xD0 | 0xD2) => nvme,
        Command::Phison(nvme) if matches!(nvme.opcode, 0xD0 | 0xD2) => nvme,
        _ => return false,
    };
    if *nvme == old_key() || *nvme == key() || LOGS.iter().any(|(id, length)| *nvme == log_page(*id, *length)) {
        return true;
    }
    match nvme.opcode {
        0xC2 => {
            let [_, _, what, size, part, _] = nvme.words;
            [(4096, 1, 0x1000, 0), (1024, 0, 0x400, 0), (1024, 4, 0x400, 1)].iter().any(|(length, a, b, c)| *nvme == old_page(*length, *a, *b, *c))
                || what == 0x400 && size % 512 == 0 && (512..=0x4000).contains(&size) && part & 0xFF00_00FF == 0 && *nvme == old_page(size as usize, what, size, part)
        }
        0xD2 => {
            let [dwords, _, number, first, second, _] = nvme.words;
            let Ok(sectors) = u8::try_from(dwords / 128) else { return false };
            let listed = match (number, first, sectors) {
                (0x80 | 0x81, 0, 8) | (0xB1, 0, 8 | 12) | (0x90, 0 | 1, 1) | (0x190, 0 | 1, 1) | (0x290 | 0x390 | 0x490 | 0x590 | 0x690, 1, 1) => second == 0,
                (0x88, 0, 1 | 3) | (0x188, 0, 1 | 2) | (0x1081, 0, 64) | (0x1181, 0, 8) | (0x8081, 0, 1) | (0xF2, 0x1B00 | 0x3B00 | 0x6E00 | 0x4800, 1) | (0x3281, 0, 1..=127) => second == 0,
                (0x616, 0, 1) => second == 0x4000_0000,
                (0x1088, 0, 1..=127) => second & 0x00FF_FFFF == 0 && second >> 24 < 64,
                _ => false,
            };
            listed && *nvme == page_request(number, first, second, sectors)
        }
        _ => false,
    }
}

/// The plain list, and one request for each address on the board.
fn allows_search(command: &Command) -> bool {
    allows(command) || matches!(command, Command::Phison(nvme) if (0..128).any(|address| *nvme == page_request(0xF2, address << 8, 0, 1)))
}

/// The fixed number and then one page. Without an answer to the first the second is not sent.
fn fetch(session: &mut Session, page: Nvme) -> Result<Vec<u8>, String> {
    if page.opcode == 0xC2 {
        session.nvme(old_key())?;
        return session.nvme(page);
    }
    session.send(Command::Phison(key()))?;
    session.send(Command::Phison(page)).map(|reply| reply.data)
}

/// Asks for a page and keeps it. After a failure nothing more is asked.
fn keep(session: &mut Session, found: &mut Found, name: &str, page: Nvme) -> Result<Vec<u8>, String> {
    let answer = fetch(session, page)?;
    session.kept(found, name, Ok(answer.clone()));
    Ok(answer)
}

fn log(session: &mut Session, found: &mut Found, name: &str, id: u8, length: usize) -> Option<Vec<u8>> {
    let answer = session.log(id, length);
    session.kept(found, name, answer)
}

fn read(session: &mut Session) -> Result<Found, String> {
    read_all(session, false)
}

fn read_search(session: &mut Session) -> Result<Found, String> {
    read_all(session, true)
}

fn read_all(session: &mut Session, search: bool) -> Result<Found, String> {
    let mut found = Found::default();
    let rom = rom_mode(session.drive);
    if rom != Some(7) {
        if let Some(list) = log(session, &mut found, "Commands the drive lists", 5, 4096) {
            for (name, at) in [("Admin commands the drive lists", 0), ("Read and write commands the drive lists", 0x400)] {
                let numbers: Vec<String> = (0..256).filter(|number| list[at + number * 4] & 1 != 0).map(|number| format!("0x{number:02X}")).collect();
                found.fact(name, numbers.join(" "));
            }
        }
    }
    let result = match rom {
        Some(chip) => from_rom(session, &mut found, chip),
        None => normal(session, &mut found, search),
    };
    if let Err(why) = result {
        found.notes.push(format!("SSID stopped there: {why}"));
    }
    Ok(found)
}

fn name_of(chip: u8) -> String {
    format!("Phison PS50{chip:02}-E{chip}")
}

/// The flash IDs of an E7: 16 bytes for each chip enable, with its channel and number.
fn old_banks(found: &mut Found, page: &[u8], enables: usize) {
    for entry in page.chunks_exact(16).take(enables) {
        if is_id(&entry[8..]) {
            found.bank(format!("Channel {}, chip enable {}", entry[0], entry[1]), &entry[8..]);
        }
    }
}

/// Flash IDs in entries of 8 bytes.
fn banks(page: &[u8]) -> Vec<usize> {
    (0..(page.len() / 8).min(64)).filter(|bank| {
        let id = &page[bank * 8..][..8];
        is_id(id) && id[0] != 0xFF && id[1] != 0xFF
    }).collect()
}

fn add_banks(found: &mut Found, page: &[u8]) -> Vec<usize> {
    let used = banks(page);
    for bank in &used {
        found.bank(format!("Bank {bank}"), &page[bank * 8..][..8]);
    }
    used
}

/// A controller that runs from its ROM gives its flash IDs and little else.
fn from_rom(session: &mut Session, found: &mut Found, chip: u8) -> Result<(), String> {
    found.controller = Some(format!("{}, running from its built-in program", name_of(chip)));
    match chip {
        7 => {
            let ids = keep(session, found, "Flash ID page", old_page(1024, 4, 0x400, 1))?;
            keep(session, found, "Controller details", old_page(4096, 1, 0x1000, 0))?;
            old_banks(found, &ids, 64);
        }
        8 => {
            let ids = keep(session, found, "Flash ID page", old_page(1024, 4, 0x400, 1))?;
            add_banks(found, &ids);
        }
        12 | 16 => {
            for (number, first) in [(0x80, 0), (0x90, 0), (0x90, 1), (0x190, 0), (0x190, 1), (0x80, 0)] {
                keep(session, found, &format!("ROM page {number:X}h, {first}"), page_request(number, first, 0, if number == 0x80 { 8 } else { 1 }))?;
            }
            found.notes.push("The flash IDs of this controller in ROM mode are only kept as raw pages.".to_string());
        }
        _ => {
            keep(session, found, "Controller details", page_request(0x80, 0, 0, 8))?;
            keep(session, found, "Flash ID page", page_request(0x90, 1, 0, 1))?;
            keep(session, found, "Flash ID page, second form", page_request(0x190, 1, 0, 1))?;
            let ids = keep(session, found, "Flash ID page, third form", page_request(0x90, 0, 0, 1))?;
            add_banks(found, &ids);
            found.notes.push("The list of flash IDs of a controller in ROM mode may not be right.".to_string());
        }
    }
    Ok(())
}

fn normal(session: &mut Session, found: &mut Found, search: bool) -> Result<(), String> {
    // An E7 does not know this request and is asked its own way afterwards.
    let system = fetch(session, page_request(0x80, 0, 0, 8));
    if session.lost().is_some() {
        return Err(system.err().unwrap_or_default());
    }
    if let Ok(system) = system {
        let chip = [8, 12, 13, 15, 16, 17, 18, 19, 21, 25, 26, 27, 28, 31].into_iter().find(|chip| system[0x190..0x196] == *format!("PS50{chip:02}").as_bytes());
        if let Some(chip) = chip {
            session.kept(found, "Controller details", Ok(system.clone()));
            return later(session, found, chip, &system, search);
        }
    }
    seven(session, found)
}

fn seven(session: &mut Session, found: &mut Found) -> Result<(), String> {
    let system = fetch(session, old_page(4096, 1, 0x1000, 0))?;
    if system[0xF78..0xF7C] != *b"E7FM" && system[0xFF0..0xFF8] != *b"PS5007AA" && system[0xF45..0xF4F] != *b"NORMAL_REL" && system[0xF46..0xF50] != *b"NORMAL_REL" {
        found.notes.push("The drive names none of the controllers SSID knows, so nothing more was asked for.".to_string());
        return Ok(());
    }
    session.kept(found, "Controller details", Ok(system.clone()));
    found.controller = Some("Phison PS5007-E7".to_string());
    for (name, at, length) in [("Part number", 0x184, 16), ("Firmware name", 0x194, 8), ("Firmware version", 0xF78, 12), ("Firmware date", 0xF54, 36), ("Firmware release", 0xF40, 24)] {
        let value = text(&system[at..at + length]);
        if !value.is_empty() {
            found.fact(name, value);
        }
    }
    found.fact("Chip enables", system[0x38]);
    found.fact("Channels", system[0x30]);
    found.fact("Interleave", system[0x39]);
    found.fact("Blocks per chip enable", u16_at(&system, 0xE0));
    found.fact("DRAM, bytes", u32_at(&system, 0x800));
    keep(session, found, "Firmware information block", old_page(1024, 0, 0x400, 0))?;
    let ids = keep(session, found, "Flash ID page", old_page(1024, 4, 0x400, 1))?;
    old_banks(found, &ids, usize::from(system[0x38]).min(64));
    if let Some(values) = log(session, found, "Extended health log", 0xC0, 4096) {
        extended_health(found, &values);
    }
    // One list for each chip enable, a byte for each block in whole sectors.
    let blocks = usize::from(u16_at(&system, 0xE0));
    let length = (blocks.div_ceil(512) * 512).min(0x4000);
    // The chip enables are spread evenly over the channels.
    let per_channel = (u32::from(system[0x38]) / u32::from(system[0x30].max(1))).max(1);
    let (mut counts, mut lists) = (Vec::new(), Vec::new());
    for enable in (0..u32::from(system[0x38].min(64))).filter(|_| length != 0) {
        let part = (enable / per_channel) << 8 | (enable % per_channel) << 16;
        let list = keep(session, found, &format!("Bad block list of chip enable {enable}"), old_page(length, 0x400, length as u32, part))?;
        let name = format!("Channel {}, chip enable {}", enable / per_channel, enable % per_channel);
        // The top three bits of a block's byte say when it was found to be bad.
        let of_kind = |kind: u8| (0..blocks.min(list.len())).filter(|block| list[*block] >> 5 == kind).collect::<Vec<usize>>();
        let mut row = vec![name.clone()];
        row.extend((4..8).map(|kind| of_kind(kind).len().to_string()));
        counts.push(row);
        for (when, kind) in [("Early", 4), ("While in use", 7)] {
            let bad = of_kind(kind);
            if !bad.is_empty() {
                lists.push(vec![name.clone(), when.to_string(), bad.iter().map(usize::to_string).collect::<Vec<_>>().join(" ")]);
            }
        }
    }
    found.table("Defects of each chip enable", &["Chip enable", "Early", "Factory test", "Before format", "While in use"], counts);
    found.table("Defective blocks", &["Chip enable", "Found", "Blocks"], lists);
    Ok(())
}

/// The E7's own health log: the name, the place and the length in bytes of each value.
const EXTENDED: &[(&str, usize, usize)] = &[
    ("Version", 0x000, 4),
    ("DeviceCapacity", 0x138, 4),
    ("UserCapacity", 0x13C, 4),
    ("FlashReadSector", 0x140, 8),
    ("FlashWriteSector", 0x148, 8),
    ("FlashEraseSector", 0x150, 8),
    ("SSDLifeUsedPct", 0x158, 1),
    ("SSDLifeRemain", 0x159, 1),
    ("WPWaterMark", 0x15A, 1),
    ("UnexpectedPowerLoss", 0x15D, 4),
    ("CPUResetCnt", 0x161, 4),
    ("PS8SaveCnt", 0x165, 4),
    ("PS11SaveCnt", 0x169, 4),
    ("UNCError", 0x16D, 4),
    ("E3DError", 0x171, 4),
    ("ReadCRCError", 0x175, 4),
    ("WriteCRCError", 0x179, 4),
    ("CRCError", 0x17D, 4),
    ("PhyError", 0x181, 4),
    ("AllBadBlockCnt", 0x185, 2),
    ("EarlyBadBlockCnt", 0x187, 2),
    ("LaterBadBlockCnt", 0x189, 2),
    ("ReadLaterBBCnt", 0x18B, 2),
    ("ProgLaterBBCnt", 0x18D, 2),
    ("EraseLaterBBCnt", 0x18F, 2),
    ("CopyECCError", 0x191, 4),
    ("ReallocateError", 0x195, 4),
    ("FgReadRetryCnt", 0x199, 4),
    ("BgReadRetryCnt", 0x19D, 4),
    ("FgEraseFailCnt", 0x1A1, 4),
    ("BgEraseFailCnt", 0x1A5, 4),
    ("FgProgFailCnt", 0x1A9, 4),
    ("BgProgFailCnt", 0x1AD, 4),
    ("FgRSDecPass", 0x1B1, 4),
    ("BgRSDecPass", 0x1B5, 4),
    ("FgRSDecFail", 0x1B9, 4),
    ("BgRSDecFail", 0x1BD, 4),
    ("FgUECCError", 0x1C1, 4),
    ("BgUECCError", 0x1C5, 4),
    ("TotDevEraseCnt", 0x1C9, 8),
    ("TotUserEraseCnt", 0x1D1, 8),
    ("TotTableEraseCnt", 0x1D9, 8),
    ("UserMaxEraseCnt", 0x1E1, 4),
    ("TableMaxEraseCnt", 0x1E5, 4),
    ("UserAvgEraseCnt", 0x1E9, 4),
    ("TableAvgEraseCnt", 0x1ED, 4),
    ("InitSpareUnit", 0x1F1, 2),
    ("RemainSpareUnit", 0x1F3, 2),
    ("UsedSpareUnit", 0x1F5, 2),
    ("LeftSparePct", 0x1F7, 1),
    ("WearLevelingCnt", 0x1F8, 4),
    ("WearRangeDelta", 0x1FC, 4),
    ("UserMinEraseCnt", 0x200, 4),
    ("FlashTrimSector", 0x204, 8),
    ("AllocatedLBA", 0x20C, 4),
    ("SLCBufferUsed", 0x210, 1),
    ("FlashWriteZeroSector", 0x248, 8),
    ("uoHostReadCommands", 0x250, 8),
    ("uoHostWriteCommands", 0x258, 8),
    ("ulHostTotalUncorErrorCount", 0x260, 4),
    ("ulHostTotalReadCRCErrorCount", 0x264, 4),
    ("ulHostTotalWriteCRCErrorCount", 0x268, 4),
    ("uwHostPHYErrorCount", 0x26C, 2),
    ("uwHostAPUResetCount", 0x26E, 2),
    ("uwHostREGTimeoutCount", 0x270, 2),
    ("uwHostLinkDownCount", 0x272, 2),
    ("uwHostHighPriorityCount", 0x274, 2),
    ("uwHostLowPriorityCount", 0x276, 2),
    ("ulHostWrtieUncorSectorCount", 0x278, 4),
];

fn extended_health(found: &mut Found, log: &[u8]) {
    if log[..640].iter().all(|byte| *byte == 0) {
        return;
    }
    let mut rows: Vec<Vec<String>> = EXTENDED.iter().map(|(name, at, length)| {
        let mut eight = [0; 8];
        eight[..*length].copy_from_slice(&log[*at..at + length]);
        vec![name.to_string(), u64::from_le_bytes(eight).to_string()]
    }).collect();
    let kelvin = u16_at(log, 347);
    if kelvin != 0 {
        rows.push(vec!["MaxTemperature".to_string(), (i32::from(kelvin) - 273).to_string()]);
    }
    found.table("Extended health values", &["Name", "Value"], rows);
    // The bits of the water mark byte say why a drive has stopped writing. The first that fits is shown.
    let protection = [(0x19, "ERR TABLE WP"), (0x06, "Other WP (LBB Too Much)"), (0x20, "ERR ROOT WP"), (0xC0, "Write Protect")];
    if let Some((_, why)) = protection.iter().find(|(bits, _)| log[346] & bits != 0) {
        found.fact("Write protection", why);
    }
}

/// The E8 and the later controllers.
fn later(session: &mut Session, found: &mut Found, chip: u8, system: &[u8], search: bool) -> Result<(), String> {
    found.controller = Some(name_of(chip));
    let (eight, twelve) = (chip == 8, matches!(chip, 12 | 16 | 18));
    // The E8 keeps its lock further back than the others.
    let lock = if eight { 0x3AD } else { 0x179 };
    let mut locked = false;
    // The tool looks for no lock on the E28.
    if chip != 28 && system[lock + 1] & 1 != 0 {
        locked = system[lock + 1] & 2 == 0;
        // The E8 also has the name and the number of its lock the other way round.
        let (name_at, number_at) = if eight { (lock + 7, lock + 3) } else { (lock + 3, lock + 7) };
        let name = text(&system[name_at..name_at + 4]);
        found.fact("Firmware lock", format!("{} [{:02X} {:02X}] [{name}] [{:04X}]", if locked { "on" } else { "open" }, system[lock], system[lock + 1], u16_at(system, number_at)));
    }
    // Of these three the tool reads the controller details and nothing more.
    if matches!(chip, 25 | 26 | 28) {
        if locked {
            found.notes.push("The firmware of this controller is locked. SSID does not open it.".to_string());
        }
        if let Some(maker) = maker(system[3]) {
            found.fact("Flash maker", format!("{maker} (0x{:x})", system[3]));
        }
        return Ok(());
    }
    // The tool shows no firmware name for the E19, nor for the three above.
    let version = text(&system[0x19A..0x1A2]);
    if !version.is_empty() && chip != 19 {
        found.firmware = Some(version);
    }
    // The controller details of these carry the temperatures and counters the PS3112 and PS3113 have.
    if twelve || chip == 13 {
        health(found, if twelve { 12 } else { 13 }, system);
    }
    if locked {
        found.notes.push("The firmware of this controller is locked. SSID does not open it, so it did not ask for the flash IDs and lists.".to_string());
        if let Some(maker) = maker(system[3]) {
            found.fact("Flash maker", format!("{maker} (0x{:x})", system[3]));
        }
        layout(found, chip, system, None);
        return Ok(());
    }
    if twelve {
        // The E18 has a longer log C5h the first time.
        for (name, id, length) in [("Vendor log C4h", 0xC4, 4096), ("Vendor log C5h", 0xC5, if chip == 18 { 16384 } else { 4096 }), ("Vendor log C6h", 0xC6, 4096)] {
            log(session, found, name, id, length);
        }
    }
    let block = keep(session, found, "Firmware information block", page_request(0xB1, 0, 0, if eight || twelve { 8 } else { 12 }))?;
    if twelve {
        log(session, found, "Vendor log C5h, again", 0xC5, 4096);
    }
    let ids = keep(session, found, "Flash ID page", page_request(0x90, 1, 0, 1))?;
    // By the change log of VLO's newer tool page 490h can halt an E21, and the telemetry log an E13, E21 or E27.
    let forms: &[u32] = if eight || chip == 21 { &[0x190, 0x290, 0x390] } else if twelve { &[0x190, 0x290, 0x390, 0x490, 0x590, 0x690] } else { &[0x190, 0x290, 0x390, 0x490] };
    let mut answers = Vec::new();
    for number in forms {
        answers.push(keep(session, found, &format!("Flash page {number:X}h"), page_request(*number, 1, 0, 1))?);
    }
    let all = add_banks(found, &ids);
    let used = &all[..all.len().min(usize::from(system[0]))];
    layout(found, chip, system, Some(&block));
    let part = text(&block[0xFDC..0xFEC]);
    if !part.is_empty() && !eight {
        found.fact("Part number", part);
    }
    if let Some(page) = answers.get(1) {
        parameter_page::add(found, page);
    }

    if !eight && !twelve {
        log(session, found, "Extended health log", 0xC0, 4096);
        if matches!(chip, 15 | 19) {
            log(session, found, "Telemetry log", 7, 512);
        } else {
            found.notes.push("SSID does not ask this controller for its telemetry log, because that can halt it.".to_string());
        }
    }
    if twelve {
        keep(session, found, "Bad block map", page_request(0x1081, 0, 0, 64))?;
    }
    let by_bank = keep(session, found, "Defects of each chip enable", page_request(0x88, 0, 0, if eight || twelve { 1 } else { 3 }))?;
    bank_defects(found, used, &by_bank);
    if eight {
        return Ok(());
    }
    if !twelve {
        let remap = keep(session, found, "Bad block remap list", page_request(0x1181, 0, 0, 8))?;
        bad_blocks(found, chip, system, &by_bank, &remap);
    }
    let by_plane = keep(session, found, "Defects of each plane", page_request(0x188, 0, 0, if twelve { plane_sectors(system) } else { 1 }))?;
    // The tool shows no defects of each plane for the E27 and E31, so their page is only kept.
    if !matches!(chip, 27 | 31) {
        plane_defects(found, used, system, &by_plane);
    }
    if twelve {
        let temperatures = keep(session, found, "Flash temperatures", page_request(0x616, 0, 0x4000_0000, 1))?;
        flash_temperatures(found, &temperatures, usize::from(system[0]));
    }
    keep(session, found, "Phison identity page", page_request(0x81, 0, 0, 8))?;
    keep(session, found, "System block", page_request(0x8081, 0, 0, 1))?;
    // The chips on the board that answer: the controller looks for each at its own address.
    let parts: &[(u32, &str)] = &[(0x1B00, "RT5086"), (0x3B00, if twelve { "PS6102/PS6106" } else { "PS6103" }), (0x6E00, "UP6442"), (0x4800, "TMP102")];
    let mut power = Vec::new();
    for (address, name) in &parts[..if twelve { 4 } else { 3 }] {
        let answer = keep(session, found, &format!("Board chip at {:02X}h", address >> 8), page_request(0xF2, *address, 0, 1))?;
        if answer[0] == 1 {
            if *address == 0x4800 {
                found.fact("Temperature sensor", name);
            } else {
                power.push(*name);
            }
        }
    }
    // The tool names no power chip for the E27 and E31, so their answers are only kept.
    if !power.is_empty() && !matches!(chip, 27 | 31) {
        found.fact("Power chips", power.join(", "));
    }
    if twelve && search {
        let mut there = Vec::new();
        for address in 0..128 {
            let answer = keep(session, found, &format!("Board address {address:02X}h"), page_request(0xF2, address << 8, 0, 1))?;
            if answer[0] == 1 {
                there.push(format!("{address:02X}"));
            }
        }
        if !there.is_empty() {
            found.fact("Board addresses that answer", there.join(" "));
        }
    }
    if twelve {
        let blocks = usize::from(u16_at(system, 0x0C));
        let short = (blocks * 2).div_ceil(512).min(127) as u8;
        if short != 0 {
            keep(session, found, "Erase counts, short form", page_request(0x3281, 0, 0, short))?;
        }
        let sectors = (blocks * 4).div_ceil(512).min(127) as u8;
        let mut counts = Vec::new();
        if sectors != 0 {
            for enable in 0..system[0].min(64) {
                counts.push(keep(session, found, &format!("Erase counts of chip enable {enable}"), page_request(0x1088, 0, u32::from(enable) << 24, sectors))?);
            }
        }
        erases(found, &counts, used, blocks);
        if !counts.is_empty() {
            found.notes.push("The erase counts of this controller are read the way the PS3112 gives them and may be wrong.".to_string());
        }
    }
    Ok(())
}

/// The bad blocks and their replacements of the E13 and the later controllers, four bytes for each from byte 512 of a page.
fn bad_blocks(found: &mut Found, chip: u8, system: &[u8], found_bad: &[u8], remap: &[u8]) {
    // The E27 and the E31 count the replacements in another place and give no list of bad blocks.
    let newest = matches!(chip, 27 | 31);
    let at = if newest { 0x10A } else { 0x274 };
    let count = usize::from(u16_at(system, at)) + usize::from(u16_at(system, at + 2));
    let mut bad: Vec<(u8, u16, u8)> = found_bad[512..].chunks_exact(4).take(if newest { 0 } else { count }).filter(|entry| entry[2] < 64).map(|entry| (entry[2], u16_at(entry, 0), entry[3])).collect();
    bad.sort_by_key(|entry| entry.0);
    let rows = bad.iter().map(|(enable, block, kind)| {
        let when = match kind & 0x1F {
            0 | 1 => "Early".to_string(),
            16 | 17 => "Read".to_string(),
            _ => format!("Unknown[0x{kind:02X}]"),
        };
        vec![enable.to_string(), block.to_string(), when]
    }).collect();
    found.table("Bad blocks", &["Chip enable", "Block", "Found as"], rows);
    let rows = remap[512..].chunks_exact(4).take(count).map(|entry| {
        let value = u32_at(entry, 0);
        vec![(value >> 24 & 1).to_string(), (((value & 0xFFF) << 1) + (value >> 25)).to_string(), (value >> 12 & 0xFFF).to_string()]
    }).collect();
    found.table("Replaced bad blocks", &["Chip enable", "Bad block", "Replaced by"], rows);
}

/// The E27 and the E31 keep their layout in other places. VLO's tool marks these values as not certain.
fn newest_layout(found: &mut Found, system: &[u8]) {
    let clocks: Vec<String> = (0..5).map(|at| u16_at(system, 0x6A + at * 2).to_string()).collect();
    found.fact("Clocks (not certain)", clocks.join("-"));
    found.fact("Chip enables", system[0]);
    found.fact("Channels", system[1]);
    found.fact("Interleave", system[2]);
    found.fact("Chip enable map", enable_map(u32_at(system, 0x20)));
    found.fact("Dies per chip enable (not certain)", system[0x0E]);
    // The tool prints these two the other way round. 2430 pages are 162 layers of 15, and no flash has 7320 pages in a block.
    found.fact("Blocks per chip enable (not certain)", u16_at(system, 0x0A));
    found.fact("Pages per block (not certain)", u16_at(system, 0x08));
    found.fact("Plane number (not certain)", system[0x0F]);
    found.fact("Bits per cell (not certain)", system[0x06]);
    found.fact("Erase cycle limit (not certain)", u16_at(system, 0x16));
}

fn enable_map(mask: u32) -> String {
    let map: Vec<String> = (0..4).map(|eight| (0..8).map(|bit| if mask >> (eight * 8 + bit) & 1 != 0 { '+' } else { '-' }).collect()).collect();
    map.join(" ")
}

pub(crate) fn layout(found: &mut Found, chip: u8, system: &[u8], block: Option<&[u8]>) {
    if matches!(chip, 27 | 31) {
        return newest_layout(found, system);
    }
    let (eight, twelve) = (chip == 8, matches!(chip, 12 | 16 | 18));
    found.fact("Processor clock", u16_at(system, if eight { 0x3C } else { 0x38 }));
    found.fact("Chip enables", system[0]);
    found.fact("Channels", system[1]);
    found.fact("Interleave", system[2]);
    found.fact("Chip enable map", enable_map(u32_at(system, 0x18)));
    if twelve {
        found.fact("Flash read clock, MT/s", u16_at(system, 0xB80));
        found.fact("Flash write clock, MT/s", u16_at(system, 0xB82));
    } else {
        found.fact("Flash clock, MT/s", u16_at(system, if eight { 0x40 } else { 0x3E }));
    }
    found.fact("Blocks per chip enable", u16_at(system, 0x0C));
    found.fact("Pages per block", u16_at(system, 0x0A));
    if let code @ 1..=4 = system[8] {
        found.fact("Cells", cells(code - 1));
    }
    if eight || twelve {
        found.fact("DRAM, MB", u32_at(system, 0x48));
        found.fact("DRAM clock, MHz", u16_at(system, if eight { 0x42 } else { 0x40 }));
    }
    if twelve {
        found.fact("DRAM type", if matches!(system[0x45], 3 | 4) { format!("DDR{}", system[0x45]) } else { system[0x45].to_string() });
        found.fact("Erase cycle limit", u16_at(system, 0x28C));
    } else if !eight {
        found.fact("Erase cycle limit", format!("{}/{}", u32_at(system, 0x28C), u16_at(system, 0x290)));
        if let Some(block) = block {
            found.fact("Fast cache", format!("0x{:X}/0x{:X}", u32_at(block, 0x984), u32_at(block, 0x988)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_the_command_ssid_already_sends() {
        assert_eq!(page_request(0x80, 0, 0, 8).words, [1024, 0, 0x80, 0, 0, 0x0972_0000]);
    }

    #[test]
    fn nothing_that_erases_or_loads_is_on_the_list() {
        for nvme in [page_request(0x80FF, 0, 0, 1), Nvme { opcode: 0x11, ..key() }, Nvme { words: [0, 0, 0x80FF, 0, 0, 0], ..key() }, old_page(4096, 0x80FF, 0x1000, 0)] {
            assert!(!allows(&Command::Nvme(nvme.clone())) && !allows(&Command::Phison(nvme.clone())), "{nvme:?}");
        }
    }

    /// A made-up E18 with its lock on.
    struct Locked(Vec<u8>);

    impl crate::Wire for Locked {
        fn send(&mut self, command: &Command) -> Result<crate::Reply, crate::Fault> {
            let (Command::Nvme(nvme) | Command::Phison(nvme)) = command else { panic!("{command:?}") };
            self.0.push(nvme.opcode);
            let Data::In(length) = nvme.data else { return Ok(crate::Reply::default()) };
            let mut data = vec![0u8; length];
            data[0x179..0x17B].copy_from_slice(&[2, 1]);
            data[0x190..0x198].copy_from_slice(b"PS5018AA");
            Ok(crate::Reply { data, ..crate::Reply::default() })
        }
    }

    #[test]
    fn a_locked_controller_gets_one_page_and_only_the_log_it_says_it_has() {
        for (has, wanted) in [(0x08, vec![0xD0, 0xD2]), (0x0A, vec![0x02, 0xD0, 0xD2])] {
            let mut identify = vec![0u8; 4096];
            identify[261] = has;
            let mut wire = Locked(Vec::new());
            let found = crate::run_alone(&NVME, &Drive { pci: (0x1987, 0x5018), identify, ..Drive::default() }, &mut wire).0.unwrap();
            assert_eq!(wire.0, wanted, "{has:02X}");
            assert!(found.notes.iter().any(|note| note.contains("is locked")), "{:?}", found.notes);
            assert_eq!(found.notes.iter().any(|note| note.contains("did not ask for it")), has == 0x08, "{:?}", found.notes);
        }
    }
}
