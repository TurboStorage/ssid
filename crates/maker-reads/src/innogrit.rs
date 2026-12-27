//! InnoGrit's controllers. Every page is one command of its own with the text GRITINNO in its last two words. Taken from VLO's
//! InnoGrit NVMe tool, version 0.152a.
use crate::{hex, log_page, text, u16_at, u32_at, Bus, Command, Data, Found, Nvme, Recipe, Session};

pub const READ: Recipe = Recipe {
    id: "innogrit-nvme",
    maker: "InnoGrit",
    chips: "IG5208, IG5216, IG5220, IG5236, IG5266",
    bus: Bus::Nvme,
    sends: "SSID asks the drive for the list of commands it takes, up to five InnoGrit pages of 4 KB and its health log. Nothing is written, unlocked or loaded. Experimental: never tried on a real drive, and it is not known whether asking for a page changes anything.",
    fits: |drive| drive.pci.0 == 0x1DBE,
    allows: |command| {
        let Command::Nvme(nvme) = command else { return false };
        if *nvme == log_page(5, 4096) || *nvme == log_page(2, 512) {
            return true;
        }
        let Nvme { opcode, flags: 0, nsid: 0, words: [ten, 0, twelve, 0, 0x5449_5247, 0x4F4E_4E49], data: Data::In(4096) } = nvme else { return false };
        matches!((opcode, ten, twelve), (0xF2, 0x400, 0) | (0xD6, 0, 0) | (0xF2, 0, 1) | (0xE6, 0, 1 | 3))
    },
    read,
};

fn ask(opcode: u8, ten: u32, twelve: u32) -> Nvme {
    Nvme { opcode, words: [ten, 0, twelve, 0, 0x5449_5247, 0x4F4E_4E49], data: Data::In(4096), ..Nvme::default() }
}

fn read(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    let identify = session.drive.identify.clone();
    let preferred = u32_at(&identify, 272);
    if preferred != 0 {
        found.fact("Host memory the drive asks for, KB", format!("{} - {}", u64::from(u32_at(&identify, 276)) * 4, u64::from(preferred) * 4));
    }
    if let Some(&[minor, major]) = identify.get(81..83) {
        if minor != 0 || major != 0 {
            found.fact("NVMe version", format!("{major}.{minor}"));
        }
    }
    let answer = session.log(5, 4096);
    if let Some(log) = session.kept(&mut found, "Commands the drive lists", answer) {
        for (name, at) in [("Admin commands the drive lists", 0), ("Read and write commands the drive lists", 0x400)] {
            let numbers: Vec<String> = (0..256).filter(|number| log[at + number * 4] & 1 != 0).map(|number| format!("0x{number:02X}")).collect();
            found.fact(name, numbers.join(" "));
        }
    }
    // Without the first page the tool asks for none of the others.
    if let Some(page) = session.page(&mut found, "Flash information page", ask(0xF2, 0x400, 0)) {
        information(&mut found, &page);
        session.page(&mut found, "Defect list", ask(0xD6, 0, 0));
        session.page(&mut found, "Bad block table", ask(0xF2, 0, 1));
        session.page(&mut found, "Settings page 1", ask(0xE6, 0, 1));
        session.page(&mut found, "Settings page 3", ask(0xE6, 0, 3));
    }
    let answer = session.log(2, 512);
    if let Some(log) = session.kept(&mut found, "Health log", answer) {
        health(&mut found, &log);
    }
    Ok(found)
}

fn information(found: &mut Found, page: &[u8]) {
    let number = u16_at(page, 0x62E);
    if number != 0 {
        found.controller = Some(format!("InnoGrit IG{number:04X}"));
    }
    let firmware = text(&page[0x622..0x62A]);
    if !firmware.is_empty() {
        found.firmware = Some(firmware);
    }
    // Where the flash IDs and the defect counts are, and how many flash IDs fit.
    let (ids, slots, defects) = if matches!(number, 0x5208 | 0x5216) { (0x548, 32, 0x90) } else { (0x24E, 64, 0xD38) };
    for (slot, id) in page[ids..ids + slots * 6].chunks_exact(6).enumerate() {
        if !matches!(id[0], 0 | 0xFF) {
            found.bank(format!("Bank {slot}"), id);
        }
    }
    found.fact("Settings bytes 110h to 13Fh", hex(&page[0x110..0x140]));
    found.fact("Settings bytes 600h to 62Fh", hex(&page[0x600..0x630]));
    found.fact("Pages per block", u16_at(page, 0x120));
    found.fact("Super blocks", u16_at(page, 0x11E));
    found.fact("Dies in all", page[0x125]);
    found.fact("Channels", page[0x127]);
    found.fact("Chip enables per channel", page[0x128]);
    found.fact("Dies per chip enable", page[0x129]);
    found.fact("Planes per die", page[0x12A]);
    found.fact("Flash clocks", format!("{}/{}/{}", u16_at(page, 0x618), u16_at(page, 0x61A), u16_at(page, 0x61C)));
    let counts: Vec<u16> = (0..usize::from(page[0x125]).min(32)).map(|bank| u16_at(page, defects + bank * 2)).collect();
    found.fact("Bad blocks in all", counts.iter().map(|count| u32::from(*count)).sum::<u32>());
    let rows = counts.iter().enumerate().map(|(bank, count)| vec![format!("Bank {bank}"), count.to_string()]).collect();
    found.table("Bad blocks of each chip enable", &["Where", "Count"], rows);
}

/// InnoGrit's own values, in the part of the standard health log that is left to the maker.
fn health(found: &mut Found, log: &[u8]) {
    if log[0xE8..0x148].iter().all(|byte| *byte == 0) {
        return;
    }
    let mut rows = Vec::new();
    let mut add = |name: &str, value: u32| rows.push(vec![name.to_string(), value.to_string()]);
    add("Defect count", u32_at(log, 0x1D0));
    add("SLC super blocks", u32::from(u16_at(log, 0xEA)));
    for (at, name) in [(0xEC, "SLC erases in all"), (0xF0, "Highest SLC erase count"), (0xF4, "Lowest SLC erase count"), (0xF8, "Average SLC erase count"), (0xFC, "Erases in all"), (0x100, "Highest erase count"), (0x104, "Lowest erase count"), (0x108, "Average erase count"), (0x10C, "Good read retries (first kind)"), (0x110, "Good read retries (second kind)"), (0x114, "Preset count"), (0x118, "NVMe resets"), (0x11C, "Low power entries"), (0x120, "Write amplification"), (0x124, "Deep sleep (PS3) entries")] {
        add(name, u32_at(log, at));
    }
    for sensor in 0..4 {
        add(&format!("Highest temperature {sensor}"), u32::from(log[0x128 + sensor]));
    }
    for (at, name) in [(0x12C, "Weighted erase count"), (0x130, "SLC cache size, MB"), (0x134, "Flash pages written"), (0x138, "Program errors"), (0x13C, "Erase errors"), (0x140, "Flash type"), (0x144, "Link checksum errors")] {
        add(name, u32_at(log, at));
    }
    for at in (0x148..0x18C).step_by(4) {
        let value = u32_at(log, at);
        if value != 0 {
            add(&format!("Unknown at {at:03X}h"), value);
        }
    }
    found.table("InnoGrit's health values (may be wrong)", &["Name", "Value"], rows);
}
