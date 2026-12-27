//! Silicon Motion's NVMe controllers, SM2260 to SM8366. Every request only fetches a page: opcode C2h, the page's number in
//! word 12. Taken from smi_nvme_flash_id 0.275a, whose requests on an Intel 760p were recorded and are the same.
use crate::{cells, is_id, text, u16_at, u32_at, u64_at, Bus, Command, Data, Drive, Found, Nvme, Recipe, Session};

pub const NVME: Recipe = Recipe {
    id: "silicon-motion-nvme",
    maker: "Silicon Motion",
    chips: "SM2260, SM2262, SM2262EN, SM2263, SM2264, SM2265, SM2267, SM2268, SM2269, SM2270, SM2504, SM2508, SM8366",
    bus: Bus::Nvme,
    sends: "SSID asks the controller for up to eight of its own pages. Nothing is written and nothing is unlocked. Experimental: on real drives only the SM2262 of an Intel 760p, the SM2263 of an Intel H10 and the SM2265 of an Intel H20 were read.",
    fits: |drive| drive.pci.0 == 0x126F || drive.pci.0 == 0x8086 && matches!(drive.pci.1, 0xF1A5 | 0xF1A6 | 0xF1A8) || flash_half(drive),
    allows: |command| match command {
        Command::Nvme(Nvme { opcode: 0xC2, flags: 0, nsid: 0, words, data: Data::In(length) }) => {
            words[0] as usize == length / 4 && words[1] == 0 && words[4..] == [0, 0]
                && match (words[2], words[3]) {
                    (0x40, 1) => *length == 2048,
                    (0x41 | 0x58 | 0x141, 0) | (0x5B, 3) => *length == 4096,
                    (0x48 | 0x53, 0) => (4096..=16384).contains(length),
                    (0x59, 0) => *length == 32768,
                    (0x5A, 0) => *length == 512,
                    (0x87, 0) => *length == 1024,
                    _ => false,
                }
        }
        Command::Nvme(log) => [1024, 2048].iter().any(|length| *log == crate::log_page(0xC6, *length)),
        _ => false,
    },
    read,
};

/// An Intel H10 or H20 is two drives on one board under one number. The flash half has a controller of Silicon Motion. The Optane
/// half has one of Intel, and its name ends with an O.
fn flash_half(drive: &Drive) -> bool {
    let model = drive.model.trim();
    drive.pci.0 == 0x8086 && matches!(drive.pci.1, 0x0975 | 0x09AD) && model.contains("HBRPEKN") && !model.ends_with('O')
}

pub const SYSTEM_BLOCK: Recipe = Recipe {
    id: "silicon-motion-system-block",
    maker: "Silicon Motion",
    chips: "SM2263XT, SM2267XT: the block with the firmware",
    bus: Bus::Nvme,
    sends: "SSID asks the controller for the pages of the flash block that holds its firmware, up to about three thousand requests, and keeps them for saving. Nothing is written and nothing is unlocked. Experimental: never tried on a real drive.",
    fits: |drive| drive.pci.0 == 0x126F && drive.pci.1 & 0xFFFE == 0x2262 || drive.pci == (0x126F, 0x2267),
    allows: |command| match command {
        Command::Nvme(Nvme { opcode: 0xC2, flags: 0, nsid: 0, words, data: Data::In(length) }) => {
            words[0] as usize == length / 4 && words[1] == 0 && words[5] == 0
                && match words[2] {
                    0x40 => *length == 2048 && words[3] == 1 && words[4] == 0,
                    0x914E => *length == 0x1A00 && words[3] >> 16 < 4 && words[4] < 256,
                    0xC54E => *length == 0x4200 && (4..MOST_PAGES).contains(&(words[3] >> 16)) && words[4] < 256,
                    _ => false,
                }
        }
        _ => false,
    },
    read: read_system_block,
};

/// More pages than any flash block has in its fast form.
const MOST_PAGES: u32 = 1536;

fn page(number: u32, second: u32, length: usize) -> Nvme {
    Nvme { opcode: 0xC2, words: [(length / 4) as u32, 0, number, second, 0, 0], data: Data::In(length), ..Nvme::default() }
}

/// What the first page says about the controller, before anything else is asked.
struct Kind {
    name: String,
    firmware: String,
    /// The number in the name of the parameter block, such as 2262. Zero without one.
    parameters: u32,
    /// Without a DRAM of its own the controller keeps other pages.
    no_dram: bool,
    rom_mode: bool,
}

fn kind(page: &[u8]) -> Option<Kind> {
    let at = |offset: usize, bytes: &[u8]| page[offset..].starts_with(bytes);
    let second = at(0x240, b"SM22") || at(0x240, b"SM25");
    let (mut name, firmware) = if second { (text(&page[0x240..0x248]), text(&page[0x248..0x250])) } else { (text(&page[0x1F0..0x1F8]), text(&page[0x1F8..0x200])) };
    let eighty_three = at(8, b"SM83");
    if !name.starts_with("SM") {
        if !eighty_three {
            return None;
        }
        name = text(&page[8..16]);
    }
    let boot = [0x200, 0x250].map(|offset| at(offset, b"BOOTISP:"));
    let sm8366 = at(8, b"SM8366");
    let no_dram = !sm8366 && (at(0x620, b"SM22") || !(boot[0] || boot[1] || at(0x4F0, b"STPG") || at(0x500, b"22")));
    let has_parameters = at(0x400, b"SM") && at(0x406, b"PARA");
    let parameters = if has_parameters { text(&page[0x402..0x406]).parse().unwrap_or(0) } else { 0 };
    Some(Kind { name, firmware, parameters, no_dram, rom_mode: !at(0x406, b"PARA") && boot == [true, true] && !sm8366 })
}

/// The public name behind the version of the controller's built-in program.
fn by_rom(page: &[u8]) -> Option<&'static str> {
    const ROMS: [(usize, &[u8], &str); 16] = [
        (0x500, b"2260ROM:SVN01095", "SM2260"), (0x500, b"2262ROM:SVN00235", "SM2262"), (0x500, b"2262B0ROM:SVN047", "SM2262EN"), (0x500, b"2262B1ROM:SVN126", "SM2262EN"),
        (0x500, b"2262BCROM:S0715A", "SM2262EN"), (0x500, b"2263ROM:SVN00350", "SM2263EN"), (0x500, b"2264ROM:", "SM2264"), (0x510, b"2264ABROM:", "SM2264"), (0x500, b"2265", "SM2265"),
        (0x500, b"2267ABROM:200611", "SM2267"), (0x500, b"2268", "SM2268"), (0x500, b"2269", "SM2269"), (0x500, b"2270ROM:", "SM2270"), (0x510, b"2270", "SM2270"), (0x510, b"2508", "SM2508"), (0x00A, b"8366", "SM8366"),
    ];
    ROMS.iter().rev().find(|(at, start, _)| page[*at..].starts_with(start)).map(|(_, _, name)| *name)
}

fn first_page(session: &mut Session) -> Result<(Vec<u8>, Kind), String> {
    let page = session.nvme(page(0x40, 1, 2048))?;
    match kind(&page) {
        Some(kind) => Ok((page, kind)),
        None => Err("The controller did not name itself as a Silicon Motion.".to_string()),
    }
}

fn read(session: &mut Session) -> Result<Found, String> {
    let (first, kind) = first_page(session)?;
    let mut found = Found { firmware: (!kind.firmware.is_empty()).then(|| kind.firmware.clone()), ..Found::default() };
    found.controller = Some(match by_rom(&first) {
        Some(name) if name != kind.name => format!("{name} ({})", kind.name),
        _ => kind.name.clone(),
    });
    if let Some(rom) = [0x500, 0x510].iter().rev().map(|at| &first[*at..*at + 16]).find(|rom| rom[0] == b'2') {
        found.fact("ROM version", text(rom));
    }
    let sm8366 = first[0x0A..].starts_with(b"8366");
    if sm8366 || first[0x1F0] != 0 {
        let slots = if sm8366 { 64 } else { 32 };
        for (bank, id) in first[0x30..0x30 + slots * 8].chunks_exact(8).enumerate().filter(|(_, id)| is_id(id)) {
            found.bank(format!("Bank {bank}"), id);
        }
    }
    found.pages.push(("Controller page".to_string(), first.clone()));
    if kind.rom_mode {
        found.notes.push("The controller seems to run from its built-in program only, without its own firmware. SSID asked it for nothing more.".to_string());
        return Ok(found);
    }
    let total = usize::from(u16_at(&first, 0x432));
    if kind.no_dram { layout_without_dram(&mut found, &first, kind.parameters) } else { layout_with_dram(&mut found, &first, kind.parameters) }
    if kind.no_dram { wear_without_dram(session, &mut found, usize::from(u16_at(&first, 0x430)), total) } else { wear_with_dram(session, &mut found, total, kind.parameters == 2265) }
    Ok(found)
}

fn layout_without_dram(found: &mut Found, page: &[u8], parameters: u32) {
    if !matches!(parameters, 2261 | 2263 | 2267 | 2268 | 2269 | 2504) {
        return;
    }
    for (name, at) in [("Channels", 0x414), ("Chip enables per channel", 0x415), ("Planes per die", 0x413), ("Dies per chip enable", 0x417)] {
        found.fact(name, page[at]);
    }
    found.fact("Channels in use", format!("0x{:02X}", page[0x410]));
    found.fact("Chip enables in use", format!("0x{:02X}", page[0x411]));
    found.fact("Cells", cells(page[0x40C] & 3));
    found.fact("Interleave", page[0x412]);
    for (name, at) in [
        ("Pages per block", 0x446), ("First flash block group", 0x430), ("Flash block groups", 0x432), ("Host block groups", 0x434), ("Block groups per chip enable", 0x436), ("Block groups per die", 0x438),
        ("Spare blocks when new", 0x43A), ("Bad blocks marked by the flash maker", 0x43C), ("Bad blocks found by the first test", 0x43E),
    ] {
        found.fact(name, u16_at(page, at));
    }
}

fn layout_with_dram(found: &mut Found, page: &[u8], parameters: u32) {
    if !matches!(parameters, 2260 | 2262 | 2263 | 2264 | 2265 | 2267 | 2508 | 2270) {
        return;
    }
    found.fact("Flash ID in the settings", crate::hex(&page[0x410..0x418]));
    found.fact("Channels", (page[0x40B] >> 3 & 7) + 1);
    found.fact("Channels in use", format!("0x{:02X}", page[0x418]));
    found.fact("Chip enables in use", format!("0x{:02X}", page[0x419]));
    for (name, at) in [("Pages per block", 0x43A), ("First flash block group", 0x430), ("Flash block groups", 0x432), ("Bad blocks found by the first test", 0x436), ("First block group for data", 0x438)] {
        found.fact(name, u16_at(page, at));
    }
    let (settings, size) = (page[0x40E], page[0x40F]);
    found.fact("DRAM settings", format!("0x{settings:02X} 0x{size:02X}"));
    let megabytes = match parameters {
        2260 => 0x10u32 << (size >> 4),
        2262 => 0x10 << (((size >> 4) + 1 - (size >> 7)) & 7),
        2263 | 2265 | 2267 => 0x10 << (size >> 4 & 7),
        _ => return,
    };
    found.fact("DRAM size", format!("{megabytes} MB{}", if parameters == 2260 { "" } else { " (may be wrong)" }));
    found.fact("DRAM bus", match settings >> 5 { 0 | 1 | 3 | 4 => "16 bit".to_string(), 2 | 5 => "32 bit".to_string(), other => format!("unknown ({other})") });
    found.fact("DRAM type", ["DDR4", "DDR3", "LPDDR2", "LPDDR3"][usize::from(settings >> 3 & 3)]);
    found.fact("DRAM maker", ["Nanya", "Winbond", "Samsung", "Hynix", "Elpida", "A-top/Kingston", "Micron", "Mira"].get(usize::from(size & 0xF)).map_or_else(|| format!("unknown ({})", size & 0xF), |name| name.to_string()));
}

/// The length of the erase count page: whole sectors, and never less than 4 KB.
fn count_length(bytes: usize) -> usize {
    let bytes = if (4097..0x8000).contains(&bytes) { bytes } else { 4096 };
    bytes.next_multiple_of(512).min(0x4000)
}

fn wear_without_dram(session: &mut Session, found: &mut Found, first: usize, total: usize) {
    let counts = session.page(found, "Erase counts", page(0x53, 0, count_length(total * 2)));
    session.page(found, "Drive information", page(0x87, 0, 1024));
    session.page(found, "Bad block log", page(0x5B, 3, 4096));
    health(session, found, 1024, false);
    if let Some(counts) = counts.filter(|_| (0x81..0x2000).contains(&total)) {
        let rows = (first..total.min(counts.len() / 2)).map(|block| {
            let count = u16_at(&counts, block * 2);
            vec![block.to_string(), if count == u16::MAX { "Bad".to_string() } else { (count & 0x7FFF).to_string() }]
        });
        found.table("Erase count of each block group", &["Block group", "Erase count"], rows.collect());
    }
}

fn wear_with_dram(session: &mut Session, found: &mut Found, total: usize, seconds: bool) {
    if let Some(card) = session.page(found, "Settings page", page(0x58, 0, 4096)) {
        if card[0x1F0..].starts_with(b"SM22") && card[0x1F9..].starts_with(b"CIDPAGE") {
            found.fact("Start-up program for UEFI", match card[0x210] { 0x30 => "on".to_string(), 0x31 => "off".to_string(), other => format!("unknown ({other:02X}h)") });
        }
    }
    let intel = ["INTEL SSDPEKKW", "INTEL SSDPEKKA"].iter().any(|model| session.drive.model.starts_with(model));
    health(session, found, if intel { 1024 } else { 2048 }, seconds);
    let counts = session.page(found, "Erase counts", page(0x48, 0, count_length(total * 4)));
    session.page(found, "Bad blocks when new", page(0x41, 0, 4096));
    session.page(found, "Bad blocks", page(0x141, 0, 4096));
    session.page(found, "Replaced blocks", page(0x5A, 0, 512));
    let kinds = session.page(found, "Block types", page(0x59, 0, 32768));
    if let Some(counts) = counts.filter(|_| (0x81..0x1000).contains(&total)) {
        let rows = (0..total.min(counts.len() / 4)).map(|block| {
            let count = u32_at(&counts, block * 4);
            vec![block.to_string(), if count == u32::MAX { "Bad".to_string() } else { count.to_string() }, kinds.as_ref().map_or_else(|| "unknown".to_string(), |kinds| block_kind(kinds[block]))]
        });
        found.table("Erase count of each block group", &["Block group", "Erase count", "Used for"], rows.collect());
    }
}

fn block_kind(code: u8) -> String {
    match code {
        0x00 => "Empty",
        0x01 => "System",
        0x06 => "Link",
        0x07 => "WPRO",
        0x08 => "Log",
        0x20 => "Data",
        0x60 => "Map",
        0x68 => "Map info",
        0x7F => "Bad",
        0x80 => "Empty (SLC)",
        0xA0 => "Data (SLC)",
        0xA2 => "Data, active (SLC)",
        _ => return format!("Unknown ({code:02X}h)"),
    }
    .to_string()
}

/// The place of the time with power in the maker's health log.
const POWER_ON: usize = 3;

/// The maker's own health log.
fn health(session: &mut Session, found: &mut Found, length: usize, seconds: bool) {
    let answer = session.log(0xC6, length);
    let Some(log) = session.kept(found, "Maker's health log", answer) else { return };
    found.table("Maker's health counters", &["Counter", "Value"], counters(&log, seconds));
}

/// One counter of eight bytes after the other. An SM2265 counts its time with power in seconds: 9,334,867 of them on a drive whose
/// standard health log said 2,593 hours. An SM2263 counts hours.
fn counters(log: &[u8], seconds: bool) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for (at, bytes) in log.chunks_exact(8).enumerate() {
        let value = u64_at(bytes, 0);
        if value == 0 || value == 0x0FFF_FFFF_0FFF_FFFF {
            continue;
        }
        if at == POWER_ON && seconds {
            rows.push(vec!["Power-on time, seconds".to_string(), value.to_string()]);
            continue;
        }
        let name = COUNTERS.get(at).filter(|name| **name != "Unknown").map_or_else(|| format!("Unknown counter {at}"), |name| name.to_string());
        rows.push(vec![name, value.to_string()]);
    }
    rows
}

fn read_system_block(session: &mut Session) -> Result<Found, String> {
    let (first, kind) = first_page(session)?;
    if kind.rom_mode || !kind.no_dram || !matches!(kind.parameters, 2263 | 2267) || first[0x414] == 0 {
        return Err("This controller does not keep its firmware where SSID could read it.".to_string());
    }
    let mut found = Found { controller: Some(kind.name), firmware: Some(kind.firmware), ..Found::default() };
    let channels = first[0x414];
    let pages = u32::from(u16_at(&first, 0x446)) / u32::from((first[0x40C] & 3) + 1);
    if !(1..=MOST_PAGES).contains(&pages) {
        return Err("The controller names a page count that no flash block has, so SSID did not read its firmware.".to_string());
    }
    found.fact("Pages in each copy", pages);
    // Two copies, each in a block of its own.
    for copy in 0..2 {
        let place = first[0x420 + copy];
        let (block, channel) = (u32::from(place / channels), u32::from(place % channels));
        let (mut data, mut spare) = (Vec::new(), Vec::new());
        for number in 0..pages {
            // The first four pages are written in a safer form, with less data in each.
            let (sectors, length, kept) = if number < 4 { (0x91, 0x1A00, 0x1800) } else { (0xC5, 0x4200, 0x4000) };
            let command = Nvme { opcode: 0xC2, words: [(length / 4) as u32, 0, sectors << 8 | 0x4E, number << 16 | block, channel, 0], data: Data::In(length), ..Nvme::default() };
            let answer = match session.nvme(command) {
                Ok(answer) => answer,
                Err(why) => {
                    found.notes.push(format!("Copy {}, page {number}: {why}", copy + 1));
                    break;
                }
            };
            let mut whole = answer[..kept].to_vec();
            whole.resize(0x4000, 0);
            data.extend(whole);
            spare.extend(&answer[kept..kept + 0x200]);
        }
        found.pages.push((format!("Firmware block, copy {}", copy + 1), data));
        found.pages.push((format!("Firmware block, copy {}, spare bytes", copy + 1), spare));
    }
    Ok(found)
}

/// The counters of the log, in order. The names are those of VLO's tool.
const COUNTERS: [&str; 135] = [
    "VERSION",
    "Re-allocated Sector Count (TLC/MLC)",
    "Re-allocated Sector Count (SLC)",
    "Power-on Hours Count",
    "Uncorrectable Error Count (XOR Fail) (TLC/MLC)",
    "Uncorrectable Error Count (XOR Fail) (SLC)",
    "ECCUnc (Soft LDPC fail) (TLC/MLC)",
    "Soft LDPC correction event count (TLC/MLC)",
    "TLC read retry fail (TLC/MLC)",
    "SLC read retry fail (SLC)",
    "Temperature",
    "RE-allocated Sector Events",
    "Total LBAs Written",
    "Total LBAs Read",
    "PS3 Count",
    "PS4 Count",
    "L1.2 Count",
    "TLC Available Spare Blocks (TLC/MLC)",
    "SLC Available Spare Blocks (SLC)",
    "WearRangeDelta (TLC/MLC)",
    "WearRangeDelta (SLC)",
    "High Temp",
    "Low Temp",
    "Avg Temp",
    "Recent High",
    "Recent Low",
    "Auto Calibration FailCount",
    "SLC Nand Data Read (SLC)",
    "TLC Nand Data Read (TLC/MLC)",
    "Valid block counts",
    "SLC NAND Writes (SLC)",
    "TLC NAND writes (TLC/MLC)",
    "TLC Wearing Leveling Count (TLC/MLC)",
    "SLC Wearing Leveling Count (SLC)",
    "TLC NAND writes due to Wearing Leveling (TLC/MLC)",
    "SLC NAND writes due to Wearing Leveling (SLC)",
    "Current TLC spare super block (TLC/MLC)",
    "Current SLC spare super block (SLC)",
    "SLC to TLC defrag count",
    "TLC Defrag count",
    "SLC Defrag count",
    "Read back fail count",
    "TLC Program Fail (TLC/MLC)",
    "SLC Program Fail (SLC)",
    "TLC Erase Fail (TLC/MLC)",
    "SLC Erase Fail (SLC)",
    "TLC Erase cycle average",
    "TLC Erase cycle Max",
    "TLC Erase cycle Min",
    "SLC Erase cycle average",
    "SLC Erase cycle Max",
    "SLC Erase cycle Min",
    "PS0 to PS1",
    "PS1 to PS0",
    "PS1 to PS2",
    "PS2 to PS1",
    "PS2 to PS Shut Down Entry",
    "PS Shut Down to PS2 Exit",
    "Idle Sleep Count",
    "L1 event count",
    "ECRC event count",
    "LCRC event count",
    "SLC to TLC program page cnt during Idle",
    "SLC to TLC program page cnt during host activity",
    "DRAM One Bit Error",
    "SRAM One Bit Error",
    "E2E detect count",
    "PS3.5 count",
    "Throttling light count(transit to PS1 from PS0 and PS2)",
    "Throttling heavy count(transit to PS2 from PS1)",
    "Throttling light duration (sec)",
    "Throttling heavy duration (sec)",
    "Retry count (retry trig)",
    "Soft Decode count (LDPC fail+pass)",
    "total manufacture bad count(unit : plane)",
    "Worst manufacture bad count(unit : plane)",
    "SLC Valid 4K count",
    "TLC Valid 4K count",
    "SLC system block writes(sector)",
    "SLC writes due to read disturb(sector)",
    "TLC writes due to read disturb(sector)",
    "Max Open Block SSGS Count",
    "Max Closed Block SSGS Count",
    "L2P table paging count",
    "QLC open WL internal pre-read disabled",
    "SLC Max CW error count with RR pass",
    "TLC/QLC Max CW error count with RR pass",
    "Total Erase Pool Block Count",
    "DSLC blocks in link table",
    "Max DSLC Erase Cycle Count",
    "Avg DSLC Erase Cycle Count",
    "DSLC NAND write(sector)",
    "DSLC NAND read(sector)",
    "DSLC to DSLC Defrag count",
    "DSLC Program Fail",
    "DSLC Erase Fail",
    "DSLC Retired Blocks",
    "DSLC Allocated Size",
    "ReconditionQlcBlocks",
    "MinDSLCEraseCount",
    "MaxTotalEraseCount",
    "MinTotalEraseCount",
    "AvgTotalEraseCount",
    "MaxOpenSsgsCount",
    "MaxClosedSsgsCount",
    "SlcDummyWrites",
    "Qlc/Tlc DummyWrites",
    "DslcDummyWrites",
    "ReconditionMaxEraseCount",
    "DummyReads",
    "CoreDumpCount",
    "DataTrim",
    "NAND Writes in TLC after POH threshold is triggered",
    "Unknown",
    "Unknown",
    "Unknown",
    "Unknown",
    "Max POH delta value (from all TLC super blocks)",
    "Min POH delta value (from all TLC super blocks)",
    "Ave POH delta value (from all TLC super blocks)",
    "Unknown",
    "Unknown",
    "Unknown",
    "Unknown",
    "Unknown",
    "TLC WAI with DSLC as TLC * 100",
    "TLC WAI with DSLC as SLC * 100",
    "WAI_SLC * 100",
    "TLC Total Erase Count",
    "SLC Total Erase Count",
    "DSLC Total Erase Count",
    "SectorPerBlock(TLC)",
    "Map Block Pop count",
    "GWPro Block Pop count",
    "BGR Move Unit Count",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flash_half_of_an_h10_or_h20_is_known_and_the_optane_half_is_not() {
        let fits = |device: u16, model: &str| (NVME.fits)(&Drive { pci: (0x8086, device), model: model.to_string(), ..Drive::default() });
        assert!(fits(0x0975, "INTEL HBRPEKNX0202A") && fits(0x09AD, "INTEL HBRPEKNL0203A") && fits(0xF1A6, "INTEL SSDPEKKW512G8"));
        assert!(!fits(0x0975, "INTEL HBRPEKNX0202AO") && !fits(0x09AD, "INTEL HBRPEKNL0203AO"), "both halves have the same number");
        assert!(!fits(0x0975, "") && !fits(0x09AD, "INTEL MEMPEK1J032GA") && !fits(0x0A54, "INTEL HBRPEKNX0202A"));
        assert!(!(SYSTEM_BLOCK.fits)(&Drive { pci: (0x8086, 0x0975), model: "INTEL HBRPEKNX0202A".to_string(), ..Drive::default() }));
    }

    #[test]
    fn the_time_with_power_is_named_after_its_unit() {
        let mut log = vec![0u8; 2048];
        log[POWER_ON * 8..][..8].copy_from_slice(&9_334_867u64.to_le_bytes());
        assert_eq!((COUNTERS[POWER_ON], counters(&log, true)), ("Power-on Hours Count", vec![vec!["Power-on time, seconds".to_string(), "9334867".to_string()]]));
        assert_eq!(counters(&log, false), [["Power-on Hours Count", "9334867"]]);
    }

    #[test]
    fn a_block_type_says_nothing_about_the_cells_except_for_fast_blocks() {
        assert_eq!([0x00, 0x20, 0x80, 0xA0, 0x32].map(block_kind), ["Empty", "Data", "Empty (SLC)", "Data (SLC)", "Unknown (32h)"]);
    }
}
