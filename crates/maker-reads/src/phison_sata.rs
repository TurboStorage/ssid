//! Phison's SATA controllers from the S5 to the S11. Before every page the drive gets one command with no data that carries a fixed
//! number. After it, a read of sector 0 with a number in its features register brings a page of the controller. The lists of bad
//! blocks and erase counts are not read. Taken from phison_flash_id 0.845a.
use crate::{parameter_page, text, u16_at, u32_at, u64_at, Ata, Bus, Command, Data, Drive, Found, Recipe, Session};

pub const READ: Recipe = Recipe {
    id: "phison-sata",
    maker: "Phison",
    chips: "PS3105 (S5), PS3108 (S8), PS3109 (S9), PS3110 (S10), PS3111 (S11), also as AS2258 and HG2259",
    bus: Bus::Sata,
    sends: "SSID sends a command that carries Phison's fixed number, and then reads one page of 512 bytes, up to seven times. A drive from another maker takes that command as a wish to go to standby. Nothing is written or unlocked. Experimental: never tried on a real drive.",
    fits,
    allows: |command| *command == Command::Ata(key()) || PAGES.iter().any(|what| *command == Command::Ata(what.command())),
    read,
};

/// The names these controllers have when the drive's own firmware does not run, and the start of what they are.
const ROM_MODE: [(&str, &str, Chip); 11] = [
    ("PS3016S5", "FBO1.001", Chip::S5), ("PS3108S8", "S8R00000", Chip::S8), ("PS3109S9", "S9RBOOT2", Chip::S9), ("TC58NC1000", "SARM1.", Chip::S10), ("TC58NC1000", "SARM2.", Chip::S10),
    ("PS3111", "SBRM0", Chip::S11), ("PS3111", "SBRM03.0", Chip::S11), ("AS0000", "SBRM03.0", Chip::S11), ("AS0000", "SBRM07.0", Chip::S11),
    ("SATA SSD", "HDOZZ1", Chip::S11), ("SATA SSD", "DHZO1Z", Chip::S11),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chip { S5, S8, S9, S10, S11 }

impl Chip {
    fn name(self) -> &'static str {
        match self {
            Chip::S5 => "PS3105",
            Chip::S8 => "PS3108",
            Chip::S9 => "PS3109",
            Chip::S10 => "PS3110",
            Chip::S11 => "PS3111",
        }
    }

}

pub(crate) fn rom_mode(drive: &Drive) -> Option<Chip> {
    ROM_MODE.iter().rev().find(|(model, firmware, _)| drive.model.starts_with(model) && drive.firmware.starts_with(firmware)).map(|(_, _, chip)| *chip)
}

pub(crate) fn fits(drive: &Drive) -> bool {
    rom_mode(drive).is_some() || !["PS3112", "PS3113", "PS3117"].iter().any(|name| drive.model.starts_with(name)) && ["PS31", "SATAFIRM"].iter().any(|name| drive.model.starts_with(name)) || ["SBFM", "SAFM", "SBFK", "S9FM", "S8FM"].iter().any(|name| drive.firmware.starts_with(name))
}

/// Phison's fixed number in the registers of a command that asks other drives to go to standby.
pub(crate) fn key() -> Ata {
    Ata { registers: [0, 0x6F, 0xFE, 0xEF, 0xFA, 0xAF, 0xE0], ..Ata::default() }
}

/// The pages of the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page { Settings, FlashIds, Drive, FirmwareHead, ParametersS8, Parameters, MostBad, SmartNames }

const PAGES: [Page; 8] = [Page::Settings, Page::FlashIds, Page::Drive, Page::FirmwareHead, Page::ParametersS8, Page::Parameters, Page::MostBad, Page::SmartNames];

impl Page {
    pub(crate) fn command(self) -> Ata {
        let (what, sectors, low, high) = match self {
            Page::Settings => (0x13, 1, 0, 0),
            Page::FlashIds => (0x15, 1, 0, 0),
            Page::Drive => (0x28, 1, 0, 0),
            Page::FirmwareHead => (0x31, 1, 0, 1),
            Page::ParametersS8 => (0x18, 1, 0, 0),
            Page::Parameters => (0xA7, 1, 0, 0),
            Page::MostBad => (0xA8, 1, 0, 0),
            Page::SmartNames => (0x28, 1, 1, 0),
        };
        fetch(what, sectors, low, high)
    }
}

pub(crate) fn fetch(what: u8, sectors: u8, low: u8, high: u8) -> Ata {
    Ata { registers: [what, sectors, low, 0, high, 0xA0, 0x21], data: Data::In(usize::from(sectors) * 512), ..Ata::default() }
}

/// The fixed number and then one page. Without an answer to the first the second is not sent.
pub(crate) fn page(session: &mut Session, page: Ata) -> Result<Vec<u8>, String> {
    session.ata(key())?;
    session.ata(page).map(|reply| reply.data)
}

/// Text in words with their two bytes swapped, without the blanks around it.
fn swapped(bytes: &[u8]) -> String {
    text(&bytes.chunks_exact(2).flat_map(|two| [two[1], two[0]]).collect::<Vec<u8>>())
}

fn reversed(bytes: &[u8]) -> String {
    text(&bytes.iter().rev().copied().collect::<Vec<u8>>())
}

fn mask(bits: u32, places: u32) -> String {
    let marks: Vec<char> = (0..places).map(|place| if bits >> place & 1 != 0 { '+' } else { '-' }).collect();
    marks.chunks(8).map(|eight| eight.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// A date is only shown where the firmware has one: it starts with the year.
fn dated(version: String, date: &str) -> String {
    if date.starts_with("20") { format!("{version}, {date}") } else { version }
}

fn read(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    let rom = rom_mode(session.drive);
    let settings = page(session, Page::Settings.command())?;
    // The first sector of a disk ends in 55AA. A drive that does not know the fixed number gives that one.
    if settings[0x1FE..] == [0x55, 0xAA] || rom.is_none() && settings[1..].iter().all(|byte| *byte == 0) {
        return Err("The drive did not answer as a Phison controller does, so SSID stopped there.".to_string());
    }
    found.pages.push(("Settings page 13h".to_string(), settings.clone()));
    let locks = matches!(settings[3], 3 | 5) && settings[0x158..0x15A] == *b"BS" && settings[0x1AA] & 3 != 0;
    let locked = locks && settings[0x1AA] & 3 != 3;
    if locks {
        found.fact("Firmware lock", format!("{} ({})", if locked { "on" } else { "open" }, crate::hex(&settings[0x1A7..0x1AB])));
    }
    if locked {
        found.notes.push("The firmware of this controller is locked, so it can keep the flash IDs to itself. SSID did not open it.".to_string());
    }
    let answer = page(session, Page::FlashIds.command());
    let ids = session.kept(&mut found, "Flash ID page 15h", answer).unwrap_or_else(|| vec![0; 512]);
    let answer = page(session, Page::Drive.command());
    let about = session.kept(&mut found, "Drive page 28h", answer).unwrap_or_else(|| vec![0; 512]);
    part_number(&mut found, &about);
    let mut head = vec![0; 512];
    if ids[0] == settings[3] && ids[0] != 0 {
        let answer = page(session, Page::FirmwareHead.command());
        head = session.kept(&mut found, "Start of the firmware", answer).unwrap_or(head);
    }
    let first_name = firmware(&mut found, &settings, &head);
    if ["SATAFIRM   S11", "INIC6081SSDWP", "AS00SSD"].iter().any(|name| session.drive.model.starts_with(name)) && (about.starts_with(b"PhIsOn") || about.starts_with(b"ASolid")) {
        found.fact("Model before the failure", swapped(&about[0x26..0x4E]));
        if about[0x4E] != 0 {
            found.fact("Firmware before the failure", swapped(&about[0x4F..0x57]));
        }
    }
    let banks: Vec<u8> = (0u8..64).filter(|bank| {
        let id = &ids[usize::from(*bank) * 8..][..8];
        id.iter().any(|byte| *byte != 0) && id[0] != 0xFF && id[1] != 0xFF
    }).collect();
    for bank in &banks {
        found.bank(format!("Bank {bank}"), &ids[usize::from(*bank) * 8..][..8]);
    }
    if [0, 0x40, 0x80].iter().all(|at| u64_at(&ids, *at) == 0) {
        found.notes.push("The drive gave no flash IDs, so SSID read nothing more.".to_string());
    }
    if let Some(chip) = rom {
        let other = chip == Chip::S11 && (about.starts_with(b"ASolid") || ["SBRM03.0", "SBRM07.0"].iter().any(|name| session.drive.firmware.starts_with(name)));
        found.controller = Some(format!("Phison {}{}, running from its built-in program", chip.name(), if other { " (AS2258)" } else { "" }));
        return Ok(found);
    }
    if [0, 0x40, 0x80].iter().all(|at| u64_at(&ids, *at) == 0) {
        return Ok(found);
    }

    let two = first_name.as_bytes();
    let letters = two.len() >= 2 && two[..2].iter().all(u8::is_ascii_uppercase);
    let mut variant = if about.starts_with(b"ASolid") { "PS3111 (AS2258)" } else { "PS3111" };
    let chip = if ids[0] == settings[3] && ids[0] != 0 {
        Chip::S10
    } else if matches!(settings[3], 3 | 5) {
        if letters { Chip::S11 } else { Chip::S9 }
    } else if settings[3] == 0 && two.starts_with(b"HD") {
        variant = if about.starts_with(b"ASolid") { variant } else { "PS3111 (HG2259)" };
        Chip::S11
    } else if settings[0x1F8..0x1FA] == *b"AM" {
        Chip::S5
    } else {
        Chip::S8
    };
    found.controller = Some(format!("Phison {}", if chip == Chip::S11 { variant } else { chip.name() }));
    layout(&mut found, chip, variant.contains("HG2259"), &settings, &about);

    let rescue = ["S8BM", "S9BM", "SABM", "SBBM", "SCBM", "SDBM"].iter().any(|name| session.drive.firmware.starts_with(name));
    let parameters = match chip {
        Chip::S8 => Some(Page::ParametersS8),
        Chip::S9 | Chip::S11 => Some(Page::Parameters),
        Chip::S10 if rescue => Some(Page::Parameters),
        _ => None,
    };
    if let Some(wanted) = parameters {
        let answer = page(session, wanted.command());
        if let Some(page) = session.kept(&mut found, "Flash parameter page", answer) {
            parameter_page::add(&mut found, &page);
        }
    }
    if chip == Chip::S11 {
        let answer = page(session, Page::MostBad.command());
        if let Some(page) = session.kept(&mut found, "Page A8h", answer) {
            if page[4] == 0xBB && !variant.contains("AS2258") {
                found.fact("Most bad blocks allowed in a plane", u16_at(&page, 0));
            }
        }
    }
    if chip == Chip::S11 {
        let answer = page(session, Page::SmartNames.command());
        if let Some(page) = session.kept(&mut found, "SMART settings", answer) {
            smart_names(&mut found, &page);
        }
    }
    Ok(found)
}

/// The maker's part number stands in one of three places, sometimes with the firmware it was made with.
fn part_number(found: &mut Found, about: &[u8]) {
    let (mut number, mut made_with) = (0..0, 0..0);
    if about[0x1E2..0x1E4] == *b"1-" {
        number = 0x1E0..0x1F0;
        if about[0x1D7] == b'.' { made_with = 0x1D0..0x1D8; }
    }
    if about[0x102..0x104] == *b"1-" {
        number = 0x100..0x110;
    }
    if about[0x1DE..0x1E0] == *b"1-" || about[0x1DE..0x1E0] == *b"0-" || about[0x1E8..0x1EC] == *b"    " {
        number = 0x1DC..0x1EC;
        if about[0x1F3] == b'.' { made_with = 0x1EC..0x1F4; }
    }
    let (number, made_with) = (text(&about[number]), swapped(&about[made_with]));
    if !number.is_empty() {
        found.fact("Part number", if made_with.is_empty() { number } else { format!("{number}, {made_with}") });
    }
}

/// The firmware versions the pages name. Returns the text at the place where the S9 and the S11 have theirs.
fn firmware(found: &mut Found, settings: &[u8], head: &[u8]) -> String {
    let at = |from: usize, length: usize| text(&settings[from..from + length]);
    let mut names = Vec::new();
    if settings[0x1F8..0x1FA] == *b"AM" {
        names.push(dated(format!("S5F{}", at(0x1F8, 5)), format!("{} {}", at(0x100, 9), at(0x109, 5)).trim()));
    }
    if settings[0x1F0..0x1F2] == *b"S8" {
        let date: Vec<u8> = [0x1D0, 0x1D3, 0x1D4, 0x1D5, 0x1D6, 0x1D7, 0x1D8, 0x1DA, 0x1DB].map(|place| settings[place]).to_vec();
        names.push(dated(at(0x1F0, 8), format!("{} {}", text(&date), at(0x1E0, 8)).trim()));
    }
    let first = swapped(&settings[0x158..0x160]);
    if first.starts_with("S9") {
        names.push(dated(first.clone(), &at(0x14C, 9)));
    }
    let back = reversed(&settings[0x100..0x108]);
    if head.starts_with(b"ID") {
        names.push([at_text(head, 8), back].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", "));
        let (mut loader, mut date) = (String::new(), String::new());
        if head[0x148] != 0 && head[0x14F] == 0 {
            loader = swapped(&head[0x148..0x14C]);
        }
        if !matches!(head[0x150], 0 | b'X') && !matches!(head[0x15F], 0 | b'X') {
            loader = swapped(&head[0x150..0x158]);
            date = reversed(&head[0x158..0x160]);
        }
        if !loader.is_empty() {
            found.fact("Loader firmware", if date.is_empty() { loader } else { format!("{loader}, {date}") });
        }
    } else if settings[0x107].is_ascii_digit() && settings[0x104].is_ascii_digit() {
        names.push(back);
    }
    if first.starts_with("SB") {
        names.push(dated(first.clone(), &at(0x160, 9)));
    }
    if !names.is_empty() {
        found.firmware = Some(names.join("; "));
    }
    first
}

fn at_text(page: &[u8], at: usize) -> String {
    text(&page[at..at + 8])
}

fn layout(found: &mut Found, chip: Chip, no_set_speed: bool, settings: &[u8], about: &[u8]) {
    let word = |at: usize| u16_at(settings, at);
    let long = |at: usize| u32_at(settings, at);
    found.fact("Chip enables", settings[0]);
    if chip == Chip::S10 {
        found.fact("Channels", settings[1]);
        found.fact("Interleave", settings[2]);
        found.fact("Chip enable map", mask(long(0x18), 32));
        found.fact("DRAM, MB", u32::from(settings[0x47]) << 4);
        found.fact("Flash speed, MT/s", word(0x3C));
        found.fact("Blocks per chip enable", word(0x0C));
        found.fact("Pages per block", word(0x0A));
        if u16_at(about, 0xB6) > 100 {
            found.fact("Erase cycle limit", u16_at(about, 0xB6));
        }
        extended_smart(found, settings);
        return;
    }
    found.fact("Channels", settings[2]);
    found.fact("DRAM, MB", 1u32 << (settings[3] & 0x1F));
    if chip == Chip::S11 {
        found.fact("Chip enable map", mask(u32::from(word(0x148)), 16));
    }
    if matches!(chip, Chip::S9 | Chip::S11) {
        found.fact("Flash mode and clock", if no_set_speed { format!("{}/{}", settings[0xF4], word(0xF5)) } else { format!("{}/{}", settings[0xF4], settings[0xF5]) });
        if !no_set_speed {
            found.fact("Flash mode and clock, as set", format!("{}/{}", about[0x6B], about[0x6C]));
        }
    }
    found.fact("Blocks per die", long(0x10));
    found.fact("Blocks per chip enable", long(if chip == Chip::S8 { 0x24 } else { 0x1C }));
    found.fact("Pages per block", word(4));
    if chip == Chip::S11 {
        found.fact("SLC cache", if about[0xCB] == 1 { u32_at(about, 0x88).to_string() } else { "Default".to_string() });
        if about[0x76] == 1 {
            found.fact("SLC mode for all blocks", "Enabled");
        }
        if u32_at(about, 0x78) != 0 {
            found.fact("Erase cycle limit", u32_at(about, 0x78));
        }
    }
    if chip == Chip::S8 {
        let kind = long(0x18);
        found.fact("Sectors per page", (kind & 0xFF) << 1);
        found.fact("Flash type", if kind & 0x1_0000 != 0 { "SLC" } else if kind & 0x2_0000 != 0 { "MLC" } else { "?" });
        found.fact("Pages per block as SLC", if settings[1] == 0 { word(0x6A) } else { u16::from(settings[1]) });
        found.fact("Blocks per chip enable, second value", settings[0x48]);
        found.fact("Blocks per chip enable, third value", settings[0x4C]);
        let size = (long(0x24) >> 10).wrapping_mul(u32::from(settings[0])).wrapping_mul(u32::from(word(4))).wrapping_mul(kind & 0xFF) & 0xF_FFFF;
        found.fact("Flash in all, MB", size << 1);
        found.fact("States of the current type", long(0x90));
        found.fact("States of the first format", long(0x94));
        found.fact("States of the erase test", long(0x98));
    }
}

fn extended_smart(found: &mut Found, settings: &[u8]) {
    let mut rows = Vec::new();
    for (name, at) in [("Read by the computer, sectors", 0x140), ("Written by the computer, sectors", 0x148), ("Read from the flash, sectors (may be wrong)", 0x150), ("Unknown value 1", 0x158)] {
        rows.push(vec![name.to_string(), u64_at(settings, at).to_string()]);
    }
    for (name, at) in [("Highest SLC erase count", 0x170), ("Highest MLC or TLC erase count", 0x174), ("Average SLC erase count", 0x178), ("Average MLC or TLC erase count", 0x17C)] {
        rows.push(vec![name.to_string(), u32_at(settings, at).to_string()]);
    }
    for (name, at) in [("Unknown value 2", 0x198), ("Unknown value 3", 0x1A0), ("Unknown value 4", 0x1A8)] {
        rows.push(vec![name.to_string(), u64_at(settings, at).to_string()]);
    }
    for (at, name) in ["Bad blocks from the factory", "Bad blocks found later", "SLC blocks with failed reads (may be wrong)", "TLC blocks with failed reads (may be wrong)", "SLC blocks with failed writes (may be wrong)", "TLC blocks with failed writes (may be wrong)", "SLC blocks with failed erases (may be wrong)", "TLC blocks with failed erases (may be wrong)"].into_iter().enumerate() {
        rows.push(vec![name.to_string(), u16_at(settings, 0x1DC + at * 2).to_string()]);
    }
    found.table("Counters of the PS3110", &["Name", "Value"], rows);
}

/// What the raw value of each SMART attribute counts, by the number the firmware gives it.
const MEANINGS: &[(u16, &str)] = &[
    (0x001, "Always zero"), (0x002, "Always 64h"), (0x100, "Errors that needed correction"), (0x101, "Errors that needed correction"), (0x102, "Errors that could not be corrected"), (0x103, "SATA link errors"), (0x104, "Checksum errors"),
    (0x200, "Erases in all"), (0x201, "Highest erase count"), (0x202, "Average erase count"), (0x203, "Average and highest erase count"), (0x204, "Highest and average erase count"), (0x205, "Lowest, highest and average erase count"), (0x206, "Average erase count (worst)"), (0x207, "Highest and average erase count, spare blocks left"), (0x208, "Difference in wear"), (0x209, "Life used, percent"), (0x20A, "Life left"), (0x20B, "Lowest erase count"),
    (0x300, "Bad blocks, all"), (0x301, "Bad blocks from the factory"), (0x302, "Bad blocks found later"), (0x303, "Limit of bad blocks (chip enable)"), (0x304, "Limit of bad blocks (plane)"), (0x305, "Spare blocks (chip enable)"), (0x306, "Spare blocks (plane)"), (0x307, "Bad blocks found later (worst chip enable)"), (0x308, "Bad blocks found later (worst plane)"), (0x309, "Bad blocks from the factory (worst chip enable)"), (0x30A, "Bad blocks from the factory (worst plane)"), (0x30B, "Share of bad blocks"), (0x30C, "Bad blocks from the factory and found later"), (0x30D, "Spare blocks, percent"), (0x30E, "Spare blocks used, percent"),
    (0x400, "Written by the computer, sectors"), (0x401, "Written by the computer, MB"), (0x402, "Written by the computer, GB"), (0x403, "Written by the computer, 65536 sectors"), (0x404, "Written by the computer, 16 GB"),
    (0x410, "Written to the flash, sectors"), (0x411, "Written to the flash, MB"), (0x412, "Written to the flash, GB"), (0x413, "Written to the flash, 65536 sectors"), (0x414, "Written to the flash, 16 GB"),
    (0x420, "Read by the computer, sectors"), (0x421, "Read by the computer, MB"), (0x422, "Read by the computer, GB"), (0x423, "Read by the computer, 65536 sectors"), (0x424, "Read by the computer, 16 GB"),
    (0x430, "Read from the flash, sectors"), (0x431, "Read from the flash, MB"), (0x432, "Read from the flash, GB"), (0x433, "Read from the flash, 65536 sectors"), (0x434, "Read from the flash, 16 GB"),
    (0x500, "Failed reads"), (0x501, "Failed writes"), (0x502, "Failed erases"), (0x503, "Failed reads (by plane and bank)"), (0x504, "Failed writes (by plane and bank)"), (0x505, "Failed erases (by plane and bank)"),
    (0x600, "Hours on"), (0x607, "Power cycles"), (0x608, "Sudden power losses"), (0x700, "Size of the device"), (0x701, "Size for the user"), (0x702, "Protected mode"), (0x703, "Protected mode"), (0x704, "Copies of the firmware"), (0x705, "Copies of the system table"), (0x706, "Moves of the read table"), (0x707, "Commands that ran out of time"),
    (0x800, "Temperature now, lowest and highest"), (0x801, "Temperature now"), (0xF000, "Valid parts in all"), (0xF001, "Valid addresses in all"), (0xF010, "Retries (HB)"), (0xF011, "Retries (SB)"), (0xF012, "Retries (RS)"),
];

fn smart_names(found: &mut Found, page: &[u8]) {
    if page.starts_with(b"Ph") {
        return;
    }
    let hex = |at: usize| format!("{:04X}h", u16_at(page, at));
    let rows = (0..32).map(|row| row * 16).filter(|at| page[*at] != 0).map(|at| {
        let meaning = MEANINGS.iter().find(|(number, _)| *number == u16_at(page, at + 8)).map_or("", |(_, meaning)| meaning);
        vec![format!("{:02X}h", page[at]), page[at + 1].to_string(), format!("{:02X}h", page[at + 2]), hex(at + 4), hex(at + 6), hex(at + 8), meaning.to_string()]
    }).collect();
    found.table("What each SMART value of the PS3111 is", &["Attribute", "Limit", "Flags", "Value from", "Worst from", "Raw value from", "Raw value counts"], rows);
}
