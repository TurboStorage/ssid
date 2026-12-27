//! Realtek's controllers. The NVMe ones answer a few commands of their own, the SATA ones answer ATA commands of their own. Taken
//! from rtl_nvme_flash_id 0.17a and rtl_flash_id 0.17a.
use crate::{is_id, log_page, text, u16_at, u32_at, u64_at, Ata, Bus, Command, Data, Drive, Found, Nvme, Recipe, Session};

pub const NVME: Recipe = Recipe {
    id: "realtek-nvme",
    maker: "Realtek",
    chips: "RTS5762, RTS5763, RTS5765, RTS5766, RTS5772",
    bus: Bus::Nvme,
    sends: "SSID reads the standard drive details, then sends one Realtek command with no data whose effect is not known, and reads up to two 512 byte pages. Nothing is unlocked or loaded. Experimental: never tried on a real drive.",
    fits: |drive| drive.pci.0 == 0x10EC,
    allows: |command| {
        matches!(command, Command::Nvme(nvme) if *nvme == log_page(5, 4096) || *nvme == namespace() || *nvme == prepare() || *nvme == flash_ids() || *nvme == second_page())
    },
    read: nvme,
};

pub const SATA: Recipe = Recipe {
    id: "realtek-sata",
    maker: "Realtek",
    chips: "RTS5731, RTS5732, RTS5733, RTS5735",
    bus: Bus::Sata,
    sends: "SSID sends the drive Realtek's own commands: one with no data whose effect is not known, and reads of 4 KB, 512 bytes twice and 32 KB of bad block lists for the first flash chip. Nothing is unlocked or loaded. Experimental: never tried on a real drive.",
    fits: |drive| firmware_text(drive).starts_with("REALTEK_"),
    allows: |command| allows_sata(command, false),
    read: |session| sata(session, false),
};

pub const SATA_ALL: Recipe = Recipe {
    id: "realtek-sata-all",
    maker: "Realtek",
    chips: "RTS5731, RTS5732, RTS5733, RTS5735, bad blocks of every flash chip",
    bus: Bus::Sata,
    sends: "The same as the plain Realtek read, but it reads 32 KB of bad block lists for every flash chip, up to 64 of them. One command has no data and its effect is not known. Experimental: never tried on a real drive.",
    fits: |drive| firmware_text(drive).starts_with("REALTEK_"),
    allows: |command| allows_sata(command, true),
    read: |session| sata(session, true),
};

fn namespace() -> Nvme {
    Nvme { opcode: 0x06, nsid: 1, data: Data::In(4096), ..Nvme::default() }
}

/// Sent before the flash pages. What it does in the drive is not known.
fn prepare() -> Nvme {
    Nvme { opcode: 0xFC, words: [0, 0, 0, 0x0050_FFFF, 0, 0], ..Nvme::default() }
}

fn flash_ids() -> Nvme {
    Nvme { opcode: 0xFA, words: [0x80, 0, 0, 0x0041_0000, 0, 0], data: Data::In(512), ..Nvme::default() }
}

fn second_page() -> Nvme {
    Nvme { opcode: 0xFA, words: [0x80, 0, 0xAFF0_3860, 0x0001_0001, 0, 0], data: Data::In(512), ..Nvme::default() }
}

fn nvme(session: &mut Session) -> Result<Found, String> {
    let identify = session.drive.identify.clone();
    // The vendor part of Identify Controller, where Realtek's firmware writes its name.
    let name: Vec<u8> = identify.get(0xC00..0xC1F).unwrap_or_default().iter().map(|byte| if (0x20..0x80).contains(byte) { *byte } else { b' ' }).collect();
    if !name.starts_with(b"REALTEK_") {
        return Err("This drive does not name Realtek firmware, so SSID sends it nothing.".to_string());
    }
    let mut found = Found::default();
    found.fact("Firmware text", text(&name));
    let (chip, number) = match name.get(..14) {
        Some(b"REALTEK_RL6447") => (Some("RTS5762/63"), 0x1683),
        Some(b"REALTEK_RL6577") => (Some("RTS5765/66"), 0x1686),
        Some(b"REALTEK_RL6817") => (Some("RTS5772"), 0x168C),
        _ => (None, 0),
    };
    found.controller = chip.map(|chip| format!("Realtek {chip}"));
    let preferred = u32_at(&identify, 272);
    if preferred != 0 {
        found.fact("Host memory the drive asks for, KB", format!("{} - {}", u64::from(u32_at(&identify, 276)) * 4, u64::from(preferred) * 4));
    }
    if let Some(page) = session.page(&mut found, "Namespace details", namespace()) {
        let sector = page.get(128 + usize::from(page[26] & 0xF) * 4 + 2).map_or(0, |shift| *shift);
        if (9..=20).contains(&sector) {
            found.fact("Capacity, MB", (u128::from(u64_at(&page, 0)) << sector) >> 20);
            found.fact("Sector size, bytes", 1u32 << sector);
        }
        let code = text(&page[0x78..0x78 + 14]);
        if !code.is_empty() {
            found.fact("Firmware code", code);
        }
    }
    let answer = session.log(5, 4096);
    session.kept(&mut found, "Commands the drive lists", answer);
    if let Err(why) = session.nvme(prepare()) {
        found.notes.push(format!("The drive did not take the first Realtek command, so SSID stopped there. {why}"));
        return Ok(found);
    }
    if let Some(page) = session.page(&mut found, "Flash ID page", flash_ids()) {
        // One entry of 8 bytes for each chip enable. The RTS5765 and RTS5766 keep 30 of them.
        let slots = if number == 0x1686 { 30 } else { 62 };
        for (slot, id) in page[16..].chunks_exact(8).take(slots).enumerate() {
            if !matches!(id[0], 0 | 0xFF) {
                found.bank(format!("Bank {slot}"), id);
            }
        }
    }
    // The tool keeps this page without reading anything from it, and leaves it out on the RTS5772.
    if number != 0x168C {
        session.page(&mut found, "Second Realtek page", second_page());
    }
    Ok(found)
}

/// The firmware name in IDENTIFY DEVICE, in words with their two bytes swapped.
fn firmware_text(drive: &Drive) -> String {
    let raw = drive.identify.get(0x102..0x126).unwrap_or_default();
    let swapped: Vec<u8> = raw.chunks_exact(2).flat_map(|pair| [pair[1], pair[0]]).map(|byte| if (0x20..0x80).contains(&byte) { byte } else { 0 }).collect();
    text(&swapped)
}

fn read_ata(features: u8, count: u8, low: u8, mid: u8, high: u8, upper: [u8; 5], length: usize) -> Ata {
    Ata { registers: [features, count, low, mid, high, 0xE0, 0xFA], upper: Some(upper), dma: true, data: Data::In(length) }
}

fn information() -> Ata {
    read_ata(0x01, 0x08, 0x00, 0x50, 0xF0, [0, 0, 0xAF, 0, 0], 4096)
}

fn switch() -> Ata {
    Ata { registers: [0x50, 0xFF, 0, 0, 0, 0xE0, 0xFC], upper: Some([0, 0xFF, 0, 0, 0]), dma: false, data: Data::None }
}

fn first_ids() -> Ata {
    read_ata(0x01, 0x01, 0x20, 0x04, 0xF0, [0, 0, 0xAF, 0, 0], 512)
}

fn id_table() -> Ata {
    read_ata(0x41, 0x01, 0, 0, 0, [0; 5], 512)
}

/// The bad block lists and erase counts of one chip enable.
fn lists(bank: usize) -> Ata {
    read_ata(0x43, 0x40, 0, 0, 0, [((bank / 8) << 4 | bank % 8) as u8, 0, 0, 0, 0], 32768)
}

fn allows_sata(command: &Command, all: bool) -> bool {
    let Command::Ata(ata) = command else { return false };
    if *ata == information() || *ata == switch() || *ata == first_ids() || *ata == id_table() {
        return true;
    }
    let Ata { registers: [0x43, 0x40, 0, 0, 0, 0xE0, 0xFA], upper, dma: true, data: Data::In(32768) } = ata else { return false };
    match upper {
        Some([0, 0, 0, 0, 0]) => true,
        Some([bank, 0, 0, 0, 0]) => all && bank & 0x88 == 0,
        _ => false,
    }
}

fn sata(session: &mut Session, all: bool) -> Result<Found, String> {
    let name = firmware_text(session.drive);
    if !name.starts_with("REALTEK_") {
        return Err("This drive does not name Realtek firmware, so SSID sends it nothing.".to_string());
    }
    let mut found = Found::default();
    found.fact("Firmware text", &name);
    found.controller = match name.get(..14) {
        Some("REALTEK_RL6468") => Some("Realtek RTS5732".to_string()),
        Some("REALTEK_RL6531") => Some("Realtek RTS5733".to_string()),
        Some("REALTEK_RL6643") => Some("Realtek RTS5735".to_string()),
        _ => None,
    };

    let information = match session.ata(information()) {
        Ok(reply) => reply.data,
        Err(why) => {
            found.notes.push(format!("The drive did not give its Realtek information, so SSID stopped there. {why}"));
            return Ok(found);
        }
    };
    let usable = information[..4] != [0xCF, 0xFF, 0xFF, 0xFF] && information[1..].iter().any(|byte| *byte != 0);
    found.pages.push(("Realtek information".to_string(), information.clone()));
    if !usable {
        found.notes.push("The Realtek information page is empty or an error, so the flash layout is not shown.".to_string());
    }
    if let Err(why) = session.ata(switch()) {
        found.notes.push(format!("The drive did not take the command that comes before the flash IDs, so SSID stopped there. {why}"));
        return Ok(found);
    }
    let answer = session.ata(first_ids()).map(|reply| reply.data);
    session.kept(&mut found, "First flash ID page", answer);
    let answer = session.ata(id_table()).map(|reply| reply.data);
    let table = session.kept(&mut found, "Flash ID page", answer);

    // Which chip enables hold the same flash as the first one found.
    let mut enables = [false; 64];
    if let Some(page) = &table {
        let mut first = None;
        for (slot, id) in page[16..].chunks_exact(8).take(62).enumerate() {
            if !is_id(id) {
                continue;
            }
            found.bank(format!("Bank {slot}"), id);
            enables[slot] = *first.get_or_insert(&id[..4]) == &id[..4];
        }
    }
    let wide = if enables[32..].contains(&true) { 64 } else if enables[16..32].contains(&true) { 32 } else { 16 };
    let map: Vec<String> = enables[..wide].chunks(8).map(|eight| eight.iter().map(|on| if *on { '+' } else { '-' }).collect()).collect();
    found.fact("Chip enable map", map.join(" "));

    if usable {
        let at = &information;
        found.fact("Banks", at[0xC58]);
        found.fact("Channels", at[0xC50]);
        found.fact("Chip enables per channel", at[0xC51]);
        found.fact("Dies per chip enable", at[0xC52]);
        found.fact("Planes per die", at[0xC53]);
        found.fact("Blocks per die", u16_at(at, 0xC54));
        found.fact("Pages per block", u16_at(at, 0xC56));
        found.fact("Sectors per page", at[0xC64]);
        found.fact("Full page size, bytes", u16_at(at, 0xCBC));
        found.fact("Largest capacity, sectors", u32_at(at, 0xC70));
        found.fact("Erase cycles the flash is made for", u16_at(at, 0xC7C));
        found.fact("Shared pages", u16_at(at, 0xC9A));
        found.fact("Free block limit for cleaning up", at[0xC67]);
    }

    let mut blocks = if usable { usize::from(u16_at(&information, 0xC54)) } else { 0 };
    let banks: Vec<usize> = (0..if all { 64 } else { 1 }).filter(|bank| enables[*bank]).collect();
    let (mut factory, mut later) = (Vec::new(), Vec::new());
    let (mut factory_all, mut later_all) = (0, 0);
    let mut last = None;
    for bank in banks {
        let page = match session.ata(lists(bank)) {
            Ok(reply) => reply.data,
            Err(why) => {
                found.notes.push(format!("Bad block lists of channel {}, chip enable {}: {why}", bank / 8, bank % 8));
                break;
            }
        };
        if blocks == 0 {
            blocks = usize::from(u16_at(&page, 0xA0));
        }
        found.pages.push((format!("Bad blocks and erase counts, channel {}, chip enable {}", bank / 8, bank % 8), page.clone()));
        // The number in brackets has its own place for each list and is shown only when the one at 12Ch is not zero.
        for (kind, number, rows, total) in [(0u8, 0x132, &mut factory, &mut factory_all), (4, 0x13A, &mut later, &mut later_all)] {
            let entries = page[0x800..0x1000].chunks_exact(4).take(blocks).take_while(|entry| **entry != [0xFF; 4]);
            let numbers: Vec<String> = entries.filter(|entry| entry[0] == kind).map(|entry| u16_at(entry, 2).to_string()).collect();
            *total += numbers.len();
            let noted = if u16_at(&page, 0x12C) == 0 { String::new() } else { u16_at(&page, number).to_string() };
            rows.push(vec![format!("Channel {}, chip enable {}", bank / 8, bank % 8), noted, numbers.join(" "), numbers.len().to_string()]);
        }
        last = Some(page);
    }
    if let Some(page) = last {
        let head = ["Where", "Number in brackets (meaning not known)", "Blocks", "Count"];
        found.table("Bad blocks from the factory", &head, factory);
        found.table("Bad blocks found later", &head, later);
        found.fact("Bad blocks from the factory, listed", factory_all);
        found.fact("Bad blocks found later, listed", later_all);
        let rows = page[0x4000..].chunks_exact(2).take(blocks).enumerate().map(|(block, two)| {
            let count = match u16_at(two, 0) {
                0xFFFF => "-".to_string(),
                0xFFFE => "Bad".to_string(),
                count => count.to_string(),
            };
            vec![block.to_string(), count]
        });
        found.table("Erase count of each block", &["Block", "Erase count"], rows.collect());
        if !all {
            found.notes.push("Only the bad block lists of the first chip enable were read.".to_string());
        }
    }
    Ok(found)
}
