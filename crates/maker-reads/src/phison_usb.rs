//! Phison's USB flash drives and portable SSDs. They answer SCSI commands of their own, all of them reads. Taken from
//! phison_usb_pssd_flash_id 0.21a.
use crate::{cells, text, u16_at, u32_at, u64_at, Bus, Command, Data, Found, Recipe, Scsi, Session};

pub const READ: Recipe = Recipe {
    id: "phison-usb",
    maker: "Phison",
    chips: "PS22xx flash drives, PS5017 (U17), PS5018 (U18), PS5021 (U21)",
    bus: Bus::Usb,
    sends: "SSID asks the drive for its name and size, then for two small Phison pages. A U17, U18 or U21 is also asked for eight more pages with its details and health. All are reads and nothing is unlocked. Experimental: never tried on a real drive.",
    // Nothing the drive says before a read tells that Phison made its controller.
    fits: |_| false,
    allows: |command| {
        let Command::Scsi(Scsi { cdb, data: Data::In(length) }) = command else { return false };
        let zeros = |from: usize| cdb[from..].iter().all(|byte| *byte == 0);
        match (cdb.as_slice(), *length) {
            ([0x12, 0, 0, 0, 0x38, 0], 0x38) => true,
            ([0x25, ..], 8) => cdb.len() == 10 && zeros(1),
            ([0x9E, 0x10, ..], 32) => cdb.len() == 16 && zeros(2),
            ([0x06, 0x56, ..], 0x200) | ([0x06, 0x05, ..], 0x210) => cdb.len() == 12 && zeros(2),
            ([0xE6, 0x06, 0, 1, ..], 0x1000) | ([0xE6, 0x02, 0, 2, ..], 0x200) => cdb.len() == 16 && zeros(4),
            ([0x06, 0, first, second, ..], length) => cdb.len() == 16 && zeros(4) && PAGES.iter().any(|page| (page.0, page.1, page.2) == (*first, *second, length)),
            _ => false,
        }
    },
    read,
};

/// The pages of a U17, U18 or U21: the two bytes that name each, its length and what it holds. In the order they are read.
const PAGES: [(u8, u8, usize, &str); 6] = [
    (0x80, 0, 0x1000, "Controller details"),
    (0x90, 0, 0x200, "All flash IDs"),
    (0xB1, 0, 0x1800, "Firmware information block"),
    (0xFD, 0x13, 0x1000, "Phison identity page"),
    (0x89, 0x01, 0x200, "Health log"),
    (0x89, 0x02, 0x1000, "Extended health log"),
];

fn command(start: &[u8], size: usize, length: usize) -> Command {
    let mut cdb = start.to_vec();
    cdb.resize(size, 0);
    Command::Scsi(Scsi { cdb, data: Data::In(length) })
}

/// One answer, kept for saving. A refusal or an empty page leaves a note.
fn page(session: &mut Session, found: &mut Found, name: &str, ask: Command) -> Option<Vec<u8>> {
    let answer = session.send(ask).map(|reply| reply.data);
    session.kept(found, name, answer)
}

fn read(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    if let Some(inquiry) = page(session, &mut found, "Inquiry", command(&[0x12, 0, 0, 0, 0x38], 6, 0x38)) {
        for (name, from, to) in [("Maker on USB", 8, 16), ("Product on USB", 16, 32), ("Revision on USB", 32, 36)] {
            found.fact(name, text(&inquiry[from..to]));
        }
    }
    // The last sector, in the old form and, for a large drive, in the long one.
    match page(session, &mut found, "Capacity", command(&[0x25], 10, 8)) {
        Some(answer) if answer[..4] == [0xFF; 4] => {
            if let Some(long) = page(session, &mut found, "Capacity, long form", command(&[0x9E, 0x10], 16, 32)) {
                let last = u64::from_be_bytes([long[0], long[1], long[2], long[3], long[4], long[5], long[6], long[7]]);
                found.fact("Capacity, MB", last >> 11);
            }
        }
        Some(answer) => found.fact("Capacity, MB", u32::from_be_bytes([answer[0], answer[1], answer[2], answer[3]]) >> 11),
        None => {}
    }
    if session.lost().is_some() {
        return Ok(found);
    }
    // A drive that refuses either of Phison's two pages gets nothing more.
    let id = match session.send(command(&[0x06, 0x56], 12, 0x200)) {
        Ok(reply) => reply.data,
        Err(why) => {
            found.notes.push(format!("The drive did not take Phison's flash ID command, so SSID stopped there. {why}"));
            return Ok(found);
        }
    };
    let id = session.kept(&mut found, "Flash ID page", Ok(id));
    let information = match session.send(command(&[0x06, 0x05], 12, 0x210)) {
        Ok(reply) => reply.data,
        Err(why) => {
            found.notes.push(format!("The drive did not give Phison's information page, so SSID stopped there. {why}"));
            return Ok(found);
        }
    };
    let number = u16::from_be_bytes([information[0x17E], information[0x17F]]);
    session.kept(&mut found, "Information page", Ok(information));
    if let Some(id) = id.filter(|id| id[0] != 0 || id[1] != 0) {
        found.bank("Flash ID".to_string(), &id[..8]);
    }
    if !matches!(number, 0x5017 | 0x5018 | 0x5021) {
        if number != 0 {
            found.controller = Some(format!("Phison PS{number:04X}"));
        }
        return Ok(found);
    }
    ssd(session, &mut found, number);
    Ok(found)
}

/// The further pages of a portable SSD with a U17, U18 or U21.
fn ssd(session: &mut Session, found: &mut Found, number: u16) {
    let identity = page(session, found, "NVMe identity", command(&[0xE6, 0x06, 0, 1], 16, 0x1000));
    let mut pages = PAGES.iter().map(|(first, second, length, name)| page(session, found, name, command(&[0x06, 0, *first, *second], 16, *length))).collect::<Vec<_>>().into_iter();
    let [details, banks, block, _, log, extended] = std::array::from_fn(|_| pages.next().flatten());
    let answer = session.send(command(&[0xE6, 0x02, 0, 2], 16, 0x200)).map(|reply| reply.data);
    session.kept(found, "NVMe health log", answer);

    if let Some(identity) = &identity {
        found.fact("Model inside", text(&identity[24..64]));
        found.fact("Firmware inside", text(&identity[64..72]));
    }
    // The second letter of the firmware name tells which of the three it is.
    let mark = details.as_ref().map_or(0, |page| page[0x19B]);
    found.controller = Some(match mark.checked_sub(b'7') {
        Some(0) | None => format!("Phison PS{number:04X}"),
        Some(u) => format!("Phison PS{number:04X} (U{u})"),
    });
    if let Some(banks) = &banks {
        for (slot, id) in banks.chunks_exact(8).take(32).enumerate() {
            if u16_at(id, 0) != 0 {
                found.bank(format!("Bank {slot}"), id);
            }
        }
    }
    if let Some(page) = &details {
        found.fact("Firmware name in the controller", text(&page[0x19A..0x1A2]));
        found.fact("Processor clock", u16_at(page, 0x38));
        found.fact("Chip enables", page[0]);
        found.fact("Channels", page[1]);
        found.fact("Chip enables per channel", page[2]);
        let mask = u32_at(page, 0x18);
        let map: Vec<String> = (0..4).map(|eight| (0..8).map(|bit| if mask >> (eight * 8 + bit) & 1 != 0 { '+' } else { '-' }).collect()).collect();
        found.fact("Chip enable map", map.join(" "));
        found.fact("Flash clock, MT/s", u16_at(page, 0x3E));
        found.fact("Dies per chip enable", page[0x0F]);
        found.fact("Blocks per chip enable", u16_at(page, 0x0C));
        found.fact("Pages per block", u16_at(page, 0x0A));
        if let code @ 1..=4 = page[8] {
            found.fact("Cells", cells(code - 1));
        }
        found.fact("Erase cycles the flash is made for", format!("{}/{}", u32_at(page, 0x28C), u16_at(page, 0x290)));
    }
    if let Some(block) = &block {
        found.fact("Fast cache", format!("0x{:X}/0x{:X}", u32_at(block, 0x984), u32_at(block, 0x988)));
        settings(found, block);
    }
    if let Some(log) = &log {
        health(found, log);
    }
    if let Some(extended) = &extended {
        extended_health(found, extended);
        if let Some(details) = &details {
            status(found, details);
        }
    }
}

fn name_of(number: u16) -> String {
    NAMES.iter().find(|(known, _)| *known == number).map_or(String::new(), |(_, name)| name.to_string())
}

/// The SMART table the firmware keeps in the older form.
fn settings(found: &mut Found, block: &[u8]) {
    let rows = block[0x600..0x800].chunks_exact(16).filter(|entry| entry[0] != 0).map(|entry| {
        let raw = u16::from_be_bytes([entry[8], entry[9]]);
        vec![format!("0x{:02X}", entry[0]), format!("0x{:02X}", entry[1]), format!("0x{:02X}", entry[2]), format!("0x{:04X}", u16_at(entry, 4)), format!("0x{:04X}", u16_at(entry, 6)), format!("0x{raw:04X}"), name_of(raw)]
    });
    found.table("Phison's SMART setup", &["Number", "Threshold", "Flags", "Value", "Worst", "Raw", "Name"], rows.collect());
}

/// The health log, laid out as the NVMe standard's.
fn health(found: &mut Found, log: &[u8]) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut add = |name: &str, value: String| rows.push(vec![name.to_string(), value]);
    add("Critical warning", log[0].to_string());
    add("Temperature, °C", (i32::from(u16_at(log, 1)) - 273).to_string());
    for (name, at) in [("Spare left, %", 3), ("Spare threshold, %", 4), ("Life used, %", 5)] {
        add(name, log[at].to_string());
    }
    for (name, at) in [("Read by the computer, MB", 32), ("Written by the computer, MB", 48)] {
        add(name, format!("{:.0}", u64_at(log, at) as f64 * 512_000.0 / 1_048_576.0));
    }
    for (name, at) in [("Read commands", 64), ("Write commands", 80), ("Busy time", 96), ("Power cycles", 112), ("Hours on", 128), ("Unsafe shutdowns", 144), ("Media errors", 160), ("Error log entries", 176)] {
        add(name, u64_at(log, at).to_string());
    }
    add("Time too warm", u32_at(log, 192).to_string());
    add("Time far too warm", u32_at(log, 196).to_string());
    for sensor in 0..8 {
        let value = u16_at(log, 200 + sensor * 2);
        // A value under 200 is already in degrees.
        if value != 0 {
            add(&format!("Temperature sensor {sensor}, °C"), if value < 200 { value.to_string() } else { (i32::from(value) - 273).to_string() });
        }
    }
    for (name, at) in [("Slowdowns, first level", 216), ("Slowdowns, second level", 220), ("Time slowed, first level", 224), ("Time slowed, second level", 228)] {
        add(name, u32_at(log, at).to_string());
    }
    found.table("Health log", &["Name", "Value"], rows);
}

fn extended_health(found: &mut Found, page: &[u8]) {
    // After the third entry the list ends at an empty one.
    let rows = page.chunks_exact(16).take(128).enumerate().take_while(|(at, entry)| *at < 3 || u32_at(entry, 0) != 0).map(|(_, entry)| {
        let number = u16_at(entry, 2);
        let parts = format!("{:04x}_{:04x}_{:04x}", u16_at(entry, 8), u16_at(entry, 10), u16_at(entry, 12));
        vec![u16_at(entry, 0).to_string(), format!("{number:04x}"), parts, u64_at(entry, 8).to_string(), name_of(number)]
    });
    found.table("Extended health values (may be wrong)", &["Entry", "Number", "Raw", "Value", "Name"], rows.collect());
}

/// The counters in the controller details page: name, place and width in bytes.
pub(crate) const COUNTERS: &[(&str, usize, usize)] = &[
    ("Disk init fail", 0x109, 1), ("Disk hw status", 0x10A, 2), ("Write protect", 0x10C, 1), ("Ftl err path", 0x10D, 1), ("Hardware initial error", 0x10E, 2), ("Fw code update count", 0x110, 4), ("Security state", 0x114, 1), ("Gpio", 0x115, 1),
    ("Power cycle count", 0x120, 4), ("Abnormal power cycle count", 0x124, 4), ("Fw internal power cycle count", 0x128, 4), ("Power on time", 0x12C, 4), ("Flash ip reset count", 0x134, 4), ("Host e3d err count", 0x138, 4), ("Flash e3d err count", 0x13C, 4),
    ("Ddr ecc err count", 0x140, 4), ("Dbuf ecc err count", 0x144, 4), ("Gc table trigger count", 0x148, 4), ("D1 gc data trigger count", 0x14C, 4), ("D2 d3 gc data trigger count", 0x150, 4), ("Dynamic d1 gc data trigger count", 0x154, 4),
    ("D1 gc block rate of data", 0x158, 1), ("D2 d3 gc block rate of data", 0x159, 1), ("Dynamic d1 gc block rate of data", 0x15A, 1), ("Vendor aes set key status", 0x15B, 1), ("Axi err slave", 0x15C, 1), ("Axi err zone", 0x15D, 1),
    ("D1 wear leveling check count", 0x164, 4), ("D1 wear leveling trigger count", 0x168, 4), ("D1 wear leveling block rate", 0x16C, 1), ("D2 d3 wear leveling check count", 0x170, 4), ("D2 d3 wear leveling trigger count", 0x174, 4), ("D2 d3 wear leveling block rate", 0x178, 1),
    ("Vuc protect mode", 0x179, 1), ("Vuc protect state", 0x17A, 1),
    ("Max erase count d1", 0x200, 4), ("Max erase count d2 d3", 0x204, 4), ("Average erase count d1", 0x208, 4), ("Average erase count d2 d3", 0x20C, 4), ("Min erase count d1", 0x210, 4), ("Min erase count d2 d3", 0x214, 4),
    ("Total flash erase count d1", 0x218, 8), ("Total flash erase count d2 d3", 0x220, 8), ("Total flash program count d1", 0x228, 8), ("Total flash program count d2 d3", 0x230, 8), ("Total flash read count", 0x238, 8), ("Total flash write count", 0x240, 8),
    ("Read flash unc retry ok count d1", 0x248, 8), ("Read flash unc retry ok count d2 d3", 0x250, 8), ("Read flash unc retry fail count d1", 0x258, 4), ("Read flash unc retry fail count d2 d3", 0x25C, 4),
    ("Raid ecc recovery ok count d1", 0x260, 4), ("Raid ecc recovery ok count d2 d3", 0x264, 4), ("Raid ecc recovery fail count d1", 0x268, 4), ("Raid ecc recovery fail count d2 d3", 0x26C, 4),
    ("Logical good block count d1", 0x270, 2), ("Logical good block count d2 d3", 0x272, 2), ("Total early bad physical block count", 0x274, 2), ("Total later bad physical block count", 0x276, 2),
    ("Total read fail block count d1", 0x278, 2), ("Total read fail block count d2 d3", 0x27A, 2), ("Total program fail block count d1", 0x27C, 2), ("Total program fail block count d2 d3", 0x27E, 2), ("Total erase fail block count d1", 0x280, 2), ("Total erase fail block count d2 d3", 0x282, 2),
    ("Raid ecc entry", 0x284, 4), ("Read disturb count", 0x288, 4), ("Flash max pecycle SLC", 0x28C, 2), ("Flash max pecycle TLC", 0x290, 2),
];

fn status(found: &mut Found, page: &[u8]) {
    found.table("Status and flash counters (may be wrong)", &["Name", "Value"], counters(page, COUNTERS));
}

/// The value of each counter of a list in the controller details page.
pub(crate) fn counters(page: &[u8], list: &[(&str, usize, usize)]) -> Vec<Vec<String>> {
    let rows = list.iter().map(|(name, at, width)| {
        let value = match width {
            1 => u64::from(page[*at]),
            2 => u64::from(u16_at(page, *at)),
            4 => u64::from(u32_at(page, *at)),
            _ => u64_at(page, *at),
        };
        let value = if *name == "Power on time" { format!("{value}({}h)", value / 3600) } else { value.to_string() };
        vec![name.to_string(), value]
    });
    rows.collect()
}

/// What the numbers in Phison's SMART tables stand for.
const NAMES: &[(u16, &str)] = &[
    (0x0100, "Flash UNC Error Count"), (0x0103, "Flash UNC Error Count from Host"), (0x0104, "Data E3D Error during Host Read"), (0x0107, "PHY Error Count"),
    (0x0204, "NAND Erase Sector"), (0x0205, "Total Erase Count"), (0x0209, "D2/D3 Max Erase Count"), (0x020B, "D2/D3 Average Erase Count"),
    (0x020C, "D2/D3 Min Erase Count"), (0x020E, "SSD Life Used Percent D3"), (0x020F, "SSD Life Remaining Percent D3"), (0x0300, "Total Bad Block Count"),
    (0x0301, "Total Early Bad Blcok Count"), (0x0302, "Total Later Bad Blcok Count"), (0x0410, "NAND Write"), (0x0430, "NAND Read"),
    (0x0500, "Read Fail Count"), (0x0501, "Program Fail Count"), (0x0502, "Erase Failure Count"), (0x0700, "Device Capacity"),
    (0x0701, "User Capacity"), (0x0704, "FW Code Update Count"), (0x0706, "System Table Copy Count"), (0x0707, "ReadMoveTableCnt"),
    (0x0709, "WP Water Mark"), (0x070B, "Wear Leveling Count"), (0x0713, "Background read count"), (0x0723, "Good code block count"),
    (0x0802, "Highest temperature"), (0x0803, "Chip internal temperature"), (0x0810, "Thermal throttling"), (0x0811, "Thermal throttling time"),
    (0x0904, "Host Write Uncorrectable Sector Count"), (0x0912, "PS3 Enter Success"), (0x0915, "PS4 Enter Success"), (0xF012, "RAID ECC retry count"),
    (0xF013, "RAID ECC failed count"), (0xF014, "Data read retry count"), (0x0001, "Return All Zero Data"), (0x0002, "Return All 0x64 Data"),
    (0x0101, "Number of ECC Error"), (0x0102, "Flash UNC Error Count"), (0x0105, "SATA PHY error count_v2"), (0x0106, "SATA E3D error cnt"),
    (0x0108, "Write CRC Error Count"), (0x0109, "SATA PHY error count"), (0x010A, "CRC Error Count"), (0x010B, "Read CRC Error Count"),
    (0x010C, "Write CRC Error Count"), (0x010D, "Flash UNC Error Count/Raw Read Error Rate"), (0x0200, "Total Erase Count D3"), (0x0201, "Max Erase Count"),
    (0x0202, "Avg Erase Count D3"), (0x0203, "Avg Erase Cnt/Max Erase Cnt"), (0x0206, "Avg Erase Count(Worst)"), (0x0207, "Erasecount MAX raw value/Erasecount Ave./Alternative block rest number"),
    (0x0208, "SSD life left"), (0x020A, "SSD life left"), (0x020D, "Current Percent Life Used (Consume, Include previous erase count)"), (0x0210, "SSD life left D3 (Consume)/Max Bad Block Percent"),
    (0x0211, "SSD life left D3 (Remaining)/Max Bad Block Percent"), (0x0212, "Max Erase Count/Avg Erase Count/Min EraseCount"), (0x0213, "Wear Range Delta D3 (Min Erase)(Remainig)"), (0x0214, "Wear Range Delta D3 (Min Erase)(Remainig)/TT level"),
    (0x0220, "Total Erase Count D1"), (0x0221, "Max Erase Count D1"), (0x0222, "Avg Erase Count D1"), (0x0223, "Avg Erase Cnt D1/Max Erase Cnt D1"),
    (0x0224, "Max Erase Count D1/Avg Erase Cnt D1"), (0x0225, "min Erase Cnt D1/Max Erase Count D1/Avg Erase Cnt D1"), (0x0228, "Wear Range Delta D1 (AVG Erase)(Remainig)"), (0x0229, "Current Percent Life Used D1 (Consume)"),
    (0x0230, "SSD life left D1 (Consume)"), (0x0231, "SSD life left D1 (Remaining)/Max Bad Block Percent"), (0x0232, "Max Erase Cnt D1/Avg Erase Count D1/Min Erase Cnt D1"), (0x0233, "Wear Range Delta D1 (Min Erase)(Remainig)"),
    (0x0234, "Wear Range Delta D1 (Min Erase)(Remainig)/TT level"), (0x0305, "Spare Block Count (drive)"), (0x0307, "later bad block (Worst, CE)"), (0x0308, "later bad block (Worst, plane)"),
    (0x0309, "early bad block (Worst, CE)"), (0x030A, "early bad block (Worst, Plane)"), (0x030B, "Total Early Bad Block Count/Total Later Bad Block Count"), (0x030C, "Current Percent Spares D3 (Consume)"),
    (0x030D, "Current Percent Spares D3 (Remaining)"), (0x030E, "Bad Block Rate D3 (Consume)"), (0x030F, "Bad Block Rate D3 (Remaining)"), (0x0310, "Spare Blocks Available by drive"),
    (0x0311, "Remaining Spare Blocks by drive"), (0x0400, "Host Write (Sectors)"), (0x0401, "Host Write (MB)"), (0x0402, "Host Write (GB)"),
    (0x0403, "Host Write (65536 Sectors)"), (0x0404, "Host Write (16GB)"), (0x0411, "NAND Write (MB)"), (0x0412, "NAND Write (GB)"),
    (0x0413, "NAND Write (65536 Sectors)"), (0x0414, "NAND Write (16GB)"), (0x0420, "Host Read (Sectors)"), (0x0421, "Host Read (MB)"),
    (0x0422, "Host Read (GB)"), (0x0423, "Host Read (65536 Sectors)"), (0x0424, "Host Read (16GB)"), (0x0431, "NAND Read (MB)"),
    (0x0432, "NAND Read (GB)"), (0x0433, "NAND Read (65536 Sectors)"), (0x0434, "NAND Read (16GB)"), (0x0503, "Read Fail Count (by planebank)"),
    (0x0504, "Program Fail Count (by planebank)"), (0x0505, "Erase Failure Count (by planebank)"), (0x0506, "Raid ECC recovered count"), (0x0600, "Power on hours"),
    (0x0607, "Power on/off cycles"), (0x0608, "Unexpected Power Loss Count"), (0x0609, "Power CAP error/Guaranteed Flush En/Unexpected Power Loss Count"), (0x0702, "Protect Mode"),
    (0x0703, "Protect Mode"), (0x0705, "FW Code Copy Count"), (0x0708, "Command Timeout Count"), (0x070A, "Protect Mode"),
    (0x070C, "Protect Mode"), (0x070D, "non 4K aligned write cmd count"), (0x0800, "Current Temp/Min Temp/Max Temp"), (0x0801, "Current Temp"),
    (0xF000, "total valid count"), (0xF001, "total valid LCA count"), (0xF010, "HB retry count"), (0xF011, "SB retry count"),
];
