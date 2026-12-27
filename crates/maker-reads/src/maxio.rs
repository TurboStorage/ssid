//! Maxio's NVMe controllers. A page takes two commands: C1h carries a request of 512 bytes to the controller, and C2h fetches
//! the answer. Taken from maxio_nvme_fid 0.382a.
use crate::{cells, is_id, parameter_page, text, u16_at, u32_at, u64_at, Bus, Command, Data, Found, Nvme, Recipe, Session};

const CHIPS: &str = "MAP1001, MAP1002, MAP1003, MAP1201, MAP1202, MAP1601, MAP1602";

pub const READ: Recipe = Recipe {
    id: "maxio-nvme",
    maker: "Maxio",
    chips: CHIPS,
    bus: Bus::Nvme,
    sends: "Before each page SSID sends the drive a request of 512 bytes, up to 70 of them, and then fetches the answer. Nothing is unlocked and no firmware command is used. Experimental: never tried on a real drive, and it is not known whether a request changes anything.",
    fits: |drive| drive.pci.0 == 0x1E4B,
    allows: |command| is_log(command) || is_request(command) || is_answer(command),
    read: |session| read(session),
};

pub(crate) fn is_log(command: &Command) -> bool {
    matches!(command, Command::Nvme(nvme) if [0xC0, 0xC1].iter().any(|id| *nvme == crate::log_page(*id, 4096)))
}

pub(crate) fn is_request(command: &Command) -> bool {
    let Command::Nvme(Nvme { opcode: 0xC1, flags: 0, nsid: 0, words: [0x80, 0, 0, 0, 0x0012_34FF, 1], data: Data::Out(bytes) }) = command else { return false };
    bytes.len() == 512 && bytes[..2] == [0xFF, 0xE5] && bytes[7..].iter().all(|byte| *byte == 0)
        && match (bytes[2], &bytes[3..7]) {
            (0x86, [0, 0, 0, 0] | [0, 0, 0x81, 0xF0] | [0, 0, 0x87, 0xF8]) | (0x88 | 0x05 | 0x10 | 0x04 | 0x01, [0, 0, 0, 0]) => true,
            (0x36, [channel, enable, 0, 0]) => *channel < 8 && *enable < 8,
            _ => false,
        }
}

pub(crate) fn is_answer(command: &Command) -> bool {
    let Command::Nvme(Nvme { opcode: 0xC2, flags: 0, nsid: 0, words: [dwords, 0, 0, 0, number, sectors], data: Data::In(length) }) = command else { return false };
    *dwords as usize == length / 4 && *sectors as usize == length / 512
        && matches!((number ^ 0x0012_3400, *length), (0x86, 4096 | 32768) | (0x36 | 0x88 | 0x05 | 0x10, 512) | (0x04, 4096) | (0x01, 32768))
}

/// One request and its answer. The answer is not asked for when the request was refused.
fn ask(session: &mut Session, number: u8, rest: [u8; 4], length: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0u8; 512];
    bytes[..7].copy_from_slice(&[0xFF, 0xE5, number, rest[0], rest[1], rest[2], rest[3]]);
    session.nvme(Nvme { opcode: 0xC1, words: [0x80, 0, 0, 0, 0x0012_34FF, 1], data: Data::Out(bytes), ..Nvme::default() })?;
    session.nvme(Nvme { opcode: 0xC2, words: [(length / 4) as u32, 0, 0, 0, 0x0012_3400 | u32::from(number), (length / 512) as u32], data: Data::In(length), ..Nvme::default() })
}

/// Some firmware hides its ID page behind this key.
const KEY: [u8; 16] = [0x1A, 0xA1, 0x2B, 0xB2, 0x3C, 0xC3, 0x4D, 0xD4, 0x5A, 0xA5, 0x6B, 0xB6, 0x7C, 0xC7, 0x8D, 0xD8];

fn read(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    // A controller without its own firmware names itself this way and keeps fewer pages.
    let bare = session.drive.model.starts_with("Generic_GDP_NVMe_Device") && ["Ver00001", "L190301R", "Ver000B0"].iter().any(|firmware| session.drive.firmware.starts_with(firmware));
    let mut log = None;
    if !bare {
        let answer = session.log(0xC1, 4096).map(|mut page| {
            if page[2..6] == [0x78, 0xE1, 0x78, 0x9C] {
                page.iter_mut().zip(KEY.iter().cycle()).for_each(|(byte, key)| *byte ^= key);
            }
            page
        });
        log = session.kept(&mut found, "ID page from the log", answer);
    }
    let answer = ask(session, 0x86, [0; 4], 4096);
    let id = session.kept(&mut found, "ID page", answer).or(log);
    if session.lost().is_some() {
        return Ok(found);
    }
    let Some(id) = id else { return Ok(found) };

    let names = (0xB0..0x200).step_by(16).find(|at| id[at + 2..].starts_with(b"SSD") || bare && id[at + 2..].starts_with(b"GDP"));
    let whole = names.map(|at| text(&id[at..at + 512])).unwrap_or_default();
    let chip = ["MAP1001", "MAP1002", "MAP1003", "MAP1201", "MAP1202", "MAP1601", "MAP1602"].into_iter().rev().find(|chip| whole.contains(&format!(",{chip}")));
    // Two names under which the MAP1602 is sold.
    let chip = if [",PK20231", ",HKP1030"].iter().any(|name| whole.contains(name)) { Some("MAP1602") } else { chip };
    found.controller = chip.map(|chip| format!("Maxio {chip}"));
    if !whole.is_empty() {
        found.fact("Firmware text", &whole);
    }
    // The tool keeps the last text of this form.
    if let Some(at) = (0..0x800).step_by(16).rev().find(|at| id[at + 1..].starts_with(b":/")) {
        found.fact("Project text", text(&id[at..(at + 512).min(id.len())]));
    }
    let answer = ask(session, 0x86, [0; 4], 32768);
    session.kept(&mut found, "ID page, 32 KB", answer);

    // Where the layout is: in a page of its own, or in the ID page a little further back.
    let mut own = None;
    if chip == Some("MAP1602") {
        let answer = ask(session, 0x86, [0, 0, 0x87, 0xF8], 4096);
        own = session.kept(&mut found, "Firmware information", answer).filter(|page| page.starts_with(b"MAXIO"));
    } else if chip == Some("MAP1202") && names == Some(0xC0) {
        let answer = ask(session, 0x86, [0, 0, 0x81, 0xF0], 4096);
        own = session.kept(&mut found, "Firmware information", answer).map(|page| page[0x800..].to_vec());
    }
    if !bare {
        let answer = ask(session, 0x01, [0; 4], 32768);
        session.kept(&mut found, "Erase counts", answer);
        let answer = ask(session, 0x04, [0; 4], 4096);
        if let Some(flash) = session.kept(&mut found, "Flash page", answer) {
            let name: Vec<u8> = flash[0x1E0..0x200].iter().copied().take_while(|byte| (0x20..=0x7A).contains(byte)).collect();
            if !name.is_empty() {
                found.fact("Flash name", text(&name));
            }
        }
    }
    // A controller that is not one of the older ones for certain is treated like the newest: a read of more can hang those.
    let newest = session.drive.pci.1 & 0xFF00 == 0x1600 || !matches!(chip, Some("MAP1001" | "MAP1002" | "MAP1003" | "MAP1201" | "MAP1202"));
    match (&own, chip) {
        (Some(page), _) => layout(&mut found, page, 0),
        (None, _) if !newest => layout(&mut found, &id, 0x100),
        _ => {}
    }

    if bare {
        for (name, number) in [("All flash IDs", 0x05), ("Flash ID", 0x88), ("Parameter page", 0x10)] {
            let answer = ask(session, number, [0; 4], 512);
            let page = session.kept(&mut found, name, answer);
            match (number, page) {
                (0x88, Some(page)) if !matches!(page[0], 0 | 0xFF) => found.bank("Channel 0, chip enable 0".to_string(), &page[..7]),
                (0x10, Some(page)) => { parameter_page::add(&mut found, &page); }
                _ => {}
            }
        }
        return Ok(found);
    }
    // One entry for each chip enable, FFh where there is none. More than channel 3 can hang the newest controllers.
    let table = if newest { &[][..] } else { &own.as_ref().unwrap_or(&id)[0x440..0x480] };
    for slot in 0..if newest { 4 } else { 64 } {
        if table.get(slot).is_some_and(|entry| *entry == 0xFF) {
            continue;
        }
        let (channel, enable) = (slot as u8 & 7, slot as u8 >> 3);
        match ask(session, 0x36, [channel, enable, 0, 0], 512) {
            Ok(page) if !matches!(page[0], 0 | 0xFF) && is_id(&page) => found.bank(format!("Channel {channel}, chip enable {enable}"), &page[..7]),
            Ok(_) => {}
            Err(why) => {
                found.notes.push(format!("Flash ID of channel {channel}, chip enable {enable}: {why}"));
                break;
            }
        }
    }
    if newest {
        found.notes.push("SSID asks this controller for the first four channels only, so the list of flash IDs may not be complete.".to_string());
    }
    health(session, &mut found);
    Ok(found)
}

/// `shift` is how much further back most values are in the ID page than in the firmware information.
fn layout(found: &mut Found, page: &[u8], shift: usize) {
    found.fact("Erase cycles the flash is made for", u16_at(page, 0x284 + shift));
    found.fact("Flash clock", u16_at(page, 0x102 + shift));
    found.fact("Channels", page[0x4CD]);
    found.fact("Chip enables per channel", page[0x4CE]);
    found.fact("Banks", page[0x204 + shift]);
    found.fact("Cells", cells(page[0x4C1]));
    found.fact("Blocks per chip enable", u16_at(page, 0x4C2));
    found.fact("Pages per block", u16_at(page, 0x4C4));
    found.fact("Page size, KB", page[0x4C6]);
    found.fact("Planes per die (not certain)", page[0x4C9]);
    found.fact("Dies per chip enable", page[0x4CF]);
    found.fact("Fast cache, capacity", u16_at(page, 0x272 + shift));
    found.fact("Fast cache, blocks", u16_at(page, 0x274 + shift));
    found.fact("Normal blocks", u16_at(page, 0x27A + shift));
}

fn health(session: &mut Session, found: &mut Found) {
    let answer = session.log(0xC0, 4096);
    let Some(log) = session.kept(found, "Maker's health log", answer) else { return };
    let mut rows = Vec::new();
    for entry in log[2..2 + 32 * 12].chunks_exact(12).filter(|entry| entry[0] != 0) {
        let raw = u64_at(entry, 4) >> 8 & 0xFFFF_FFFF_FFFF;
        let part = |shift: u32| raw >> shift & 0xFFFF;
        let (name, value) = match entry[0] {
            9 => ("Hours on", raw.to_string()),
            12 => ("Power cycles", raw.to_string()),
            167 => ("Protection mode", raw.to_string()),
            168 => ("Link errors", raw.to_string()),
            169 => ("Bad blocks: not known, later, when new", format!("{}, {}, {}", part(32), part(16), part(0))),
            171 => ("Failed programs", raw.to_string()),
            172 => ("Failed erases", raw.to_string()),
            173 => ("Erase count: least, most, average", format!("{}, {}, {}", part(32), part(16), part(0))),
            175 => ("Bad cluster tables", raw.to_string()),
            192 => ("Power losses without warning", raw.to_string()),
            194 => ("Controller temperature, °C", celsius(raw)),
            231 => ("Life left", raw.to_string()),
            241 => ("Written by the computer, MB", megabytes(raw)),
            242 => ("Read by the computer, MB", megabytes(raw)),
            243 => ("Flash temperature, °C", celsius(raw)),
            _ => ("Unknown", raw.to_string()),
        };
        rows.push(vec![entry[0].to_string(), name.to_string(), entry[3].to_string(), value]);
    }
    found.table("Maker's health values", &["ID", "Name", "Value", "Count"], rows);
    for (name, at) in [("Average erase count", 0x228), ("Highest erase count", 0x22C), ("Lowest erase count", 0x230), ("Average erase count, SLC", 0x234), ("Highest erase count, SLC", 0x238), ("Lowest erase count, SLC", 0x23C)] {
        found.fact(name, u32_at(&log, at));
    }
}

/// Some firmware sends Kelvin.
fn celsius(raw: u64) -> String {
    raw.checked_sub(273).unwrap_or(raw).to_string()
}

/// From the standard's unit of 512,000 bytes.
fn megabytes(raw: u64) -> String {
    ((u128::from(raw) * 512_000 + 524_288) / 1_048_576).to_string()
}
