//! JMicron and Maxio SATA controllers. A read is a request of 512 bytes (command 88h) followed by the answer (command 86h),
//! after a SET FEATURES command that opens these two commands. Taken from jm_id 0.25a and from jm_fid 0.271a.
//!
//! jm_fid gets the flash IDs by first loading a program of its own into the drive: it switches the drive to its start-up ROM mode,
//! writes a file of 50 to 190 KB into it in 64 KB pieces, starts it, reads, and switches back. SSID loads
//! nothing. A drive that already runs one answers the same reads without loading, and SSID asks those.
use crate::{hex, is_id, names, parameter_page, text, u16_at, Ata, Bus, Command, Data, Found, Recipe, Session};

const CHIPS: &str = "JMF605, JMF606, JMF607, JMF608, JMF612/616/618, JMF661, JMF662, JMF667, JMF670, MK8113, MK8115, MAS0902, MAS1102";

pub const READ: Recipe = Recipe {
    id: "jmicron-sata",
    maker: "JMicron / Maxio",
    chips: CHIPS,
    bus: Bus::Sata,
    sends: "SSID turns SMART on and then sends SET FEATURES DAh with count 41h (DCh with count 4Ah if the drive refuses), which changes a setting of the drive that SSID cannot read and so cannot set back; a JMF670 also gets a request that opens it. Each page is asked for with 512 bytes sent by the maker's own command. Experimental: never tried on a real drive, and it is not known whether the setting stays after power off.",
    fits: |_| false,
    allows: |command| is_smart(command) || is_switch(command) || is_request(command) || is_answer(command),
    read: |session| read(session, false),
};

pub const FIRMWARE: Recipe = Recipe {
    id: "jmicron-sata-firmware",
    maker: "JMicron / Maxio",
    chips: "JMF605 to JMF670, MK8113, MK8115, MAS0902 (copy of the firmware)",
    bus: Bus::Sata,
    sends: "Like the plain read, with SET FEATURES DAh or DCh that changes a setting of the drive SSID cannot read and so cannot set back, and then up to 384 KB of the controller's firmware is read into a file. Experimental: never tried on a real drive, and the tool this comes from is not sure the copy is complete or right.",
    fits: |_| false,
    allows: |command| is_smart(command) || is_switch(command) || is_request(command) || is_answer(command) || is_firmware_request(command) || is_firmware_answer(command),
    read: |session| read(session, true),
};

pub const PAGES: Recipe = Recipe {
    id: "jmicron-sata-pages",
    maker: "JMicron / Maxio",
    chips: "JMF605 to JMF670, MK8113, MK8115, MAS0902; flash IDs only from a drive that already runs a loader",
    bus: Bus::Sata,
    sends: "SSID turns SMART on, reads it, and sends SET FEATURES DAh with count 41h (or DCh with count 4Ah), which changes a setting of the drive that SSID cannot read and so cannot set back, and then the request that opens a JMF670, to any drive that took it. Each page is asked for with 512 bytes sent by the maker's own command; SSID loads no program into the drive. Experimental: never tried on a real drive.",
    fits: |drive| mode(&drive.model) != Mode::Firmware,
    allows: |command| is_smart(command) || is_switch(command) || is_pages_request(command) || is_pages_answer(command),
    read: |session| read_pages(session, false),
};

pub const PAGES_FIRMWARE: Recipe = Recipe {
    id: "jmicron-sata-pages-firmware",
    maker: "JMicron / Maxio",
    chips: "JMF605 to JMF670, MK8113, MK8115, MAS0902 (copy of the firmware, second way)",
    bus: Bus::Sata,
    sends: "Like the second page read, with SMART turned on and SET FEATURES DAh or DCh that changes a setting of the drive SSID cannot read and so cannot set back, and then up to 256 KB of the controller's firmware is read into a file. Experimental: never tried on a real drive, and the tool this comes from is not sure the copy is complete or right.",
    fits: |_| false,
    allows: |command| is_smart(command) || is_switch(command) || is_pages_request(command) || is_pages_answer(command) || is_part_request(command) || is_firmware_answer(command),
    read: |session| read_pages(session, true),
};

/// The text that opens a JMF670 once more after the SET FEATURES command.
pub(crate) const OPEN_670: &[u8] = b"&JMF670";

fn smart_enable() -> Ata {
    Ata { registers: [0xD8, 0, 0, 0x4F, 0xC2, 0x40, 0xB0], ..Ata::default() }
}

fn smart_read() -> Ata {
    Ata { registers: [0xD0, 1, 0, 0x4F, 0xC2, 0x40, 0xB0], data: Data::In(512), ..Ata::default() }
}

pub(crate) fn switch(feature: u8, count: u8) -> Ata {
    Ata { registers: [feature, count, 0, 0, 0, 0xE0, 0xEF], ..Ata::default() }
}

pub(crate) fn request(payload: &[u8]) -> Ata {
    let mut bytes = vec![0u8; 512];
    bytes[..2].copy_from_slice(&[0xFF, 0xE5]);
    bytes[2..2 + payload.len()].copy_from_slice(payload);
    Ata { registers: [0, 1, 0xFF, 0x34, 0x12, 0xE0, 0x88], dma: true, data: Data::Out(bytes), ..Ata::default() }
}

pub(crate) fn answer(page: u8, sectors: u8) -> Ata {
    Ata { registers: [0, sectors, page, 0x34, 0x12, 0xE0, 0x86], dma: true, data: Data::In(usize::from(sectors) * 512), ..Ata::default() }
}

fn is_smart(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if *ata == smart_enable() || *ata == smart_read())
}

pub(crate) fn is_switch(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if *ata == switch(0xDA, 0x41) || *ata == switch(0xDC, 0x4A))
}

/// The 512 bytes of a request command, if the command has the form of one.
pub(crate) fn payload(command: &Command) -> Option<&[u8]> {
    let Command::Ata(Ata { registers: [0, 1, 0xFF, 0x34, 0x12, 0xE0, 0x88], upper: None, dma: true, data: Data::Out(bytes) }) = command else { return None };
    (bytes.len() == 512 && bytes[..2] == [0xFF, 0xE5]).then(|| &bytes[2..])
}

/// The bytes behind the first `used` are all zero.
pub(crate) fn zeros(bytes: &[u8], used: usize) -> bool {
    bytes[used..].iter().all(|byte| *byte == 0)
}

fn is_request(command: &Command) -> bool {
    let Some(bytes) = payload(command) else { return false };
    match bytes[0] {
        0x86 => bytes[1] == 3 && zeros(bytes, 2),
        0x01 => zeros(bytes, 1),
        0x04 => bytes[1] == 0xFF && zeros(&bytes[..6], 2) && matches!(bytes[6..9], [0, 0, 0] | [0, 3, 1] | [0x17, 1, 1]) && zeros(bytes, 9),
        0x36 => bytes[1] < 8 && bytes[2] < 32 && zeros(bytes, 3),
        _ => bytes.starts_with(OPEN_670) && zeros(bytes, OPEN_670.len()),
    }
}

fn is_answer(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if [(0x86, 8), (0x04, 8), (0x36, 1), (0x01, 0x40)].iter().any(|(page, sectors)| *ata == answer(*page, *sectors)))
}

/// A part of the firmware: where it starts, in units of 256 bytes.
fn firmware_request(start: u16) -> Ata {
    let [high, low] = start.to_be_bytes();
    request(&[0x86, 0, 0, high, low])
}

fn is_firmware_request(command: &Command) -> bool {
    let Command::Ata(ata) = command else { return false };
    (0..4).map(|part| part * 0x100).chain((0..12).map(|part| part * 0x80)).any(|start| *ata == firmware_request(start))
}

fn is_firmware_answer(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if *ata == answer(0x86, 0x80) || *ata == answer(0x86, 0x40))
}

/// One request and its answer. The answer is not asked for when the request was refused.
pub(crate) fn ask(session: &mut Session, payload: &[u8], page: u8, sectors: u8) -> Result<Vec<u8>, String> {
    session.ata(request(payload))?;
    session.ata(answer(page, sectors)).map(|reply| reply.data)
}

/// The controller named by a mark in the firmware text. A later mark in this list wins.
pub(crate) fn controller(whole: &str) -> Option<&'static str> {
    [
        (",605", "JMF605"), (",606", "JMF606"), (",607", "JMF607"), (",608", "JMF608"), (",61X", "JMF612/616/618"), (",661", "JMF661"), (",662", "JMF662"),
        (",667", "JMF667"), (",670", "JMF670"), (",805", "MK8115"), (",MK8215", "MAS0902"), (",DM9343", "MAS0902"), (",MA1102", "MAS1102"), (",DM1102", "MAS1102"),
    ]
    .iter()
    .rev()
    .find(|(mark, _)| whole.contains(mark))
    .map(|(_, name)| *name)
}

/// Text made of the characters from space to z, at most `most` of them.
fn name_at(page: &[u8], at: usize, most: usize) -> String {
    text(&page[at..at + page[at..at + most].iter().take_while(|byte| (0x20..=0x7A).contains(*byte)).count()])
}

/// The SMART data of these drives can carry a controller name and a number.
fn smart(session: &mut Session, found: &mut Found) -> Option<&'static str> {
    if let Err(why) = session.ata(smart_enable()) {
        found.notes.push(format!("Turning SMART on: {why}"));
        return None;
    }
    let data = session.ata(smart_read()).map(|reply| reply.data);
    let mut page = session.kept(found, "SMART data", data)?;
    if page.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0 {
        found.notes.push("The checksum of the SMART data is wrong.".to_string());
    }
    page[400..0x1A8].iter_mut().filter(|byte| !(0x20..0x80).contains(*byte)).for_each(|byte| *byte = 0);
    let (chip, number) = (text(&page[400..410]), text(&page[0x19A..0x1A8]));
    if !chip.is_empty() {
        found.fact("Controller name in the SMART data", &chip);
    }
    if !number.is_empty() {
        found.fact("Number in the SMART data", number);
    }
    chip.contains("670").then_some("JMF670")
}

fn read(session: &mut Session, firmware: bool) -> Result<Found, String> {
    let mut found = Found::default();
    let mut chip = smart(session, &mut found);

    if session.ata(switch(0xDA, 0x41)).is_err() {
        if let Err(why) = session.ata(switch(0xDC, 0x4A)) {
            found.notes.push(format!("The drive refused both commands that open it: {why}"));
        }
    }
    if chip == Some("JMF670") {
        if let Err(why) = session.ata(request(OPEN_670)) {
            found.notes.push(format!("The request that opens a JMF670: {why}"));
        }
    }

    let id = ask(session, &[0x86, 3], 0x86, 8);
    // Without this page the drive does not answer as one of these controllers, so nothing more is sent.
    let Some(id) = session.kept(&mut found, "ID page", id) else { return Ok(found) };
    let whole = (0..0x800)
        .step_by(16)
        .find(|at| id[at + 2..].starts_with(b"SSD"))
        .map(|at| text(&id[at..at + 512]))
        .unwrap_or_default();
    if !whole.is_empty() {
        found.fact("Firmware text", &whole);
    }
    chip = controller(&whole).or(chip);
    // The last text of this form, and on a MAS1102 the one at its own place.
    let mut project = (0..0x800).step_by(16).rev().find(|at| id[at + 1..].starts_with(b":/")).map(|at| text(&id[at..(at + 512).min(id.len())])).unwrap_or_default();
    if chip == Some("MAS1102") {
        let own = name_at(&id, 0x280, 0x4F);
        if !own.is_empty() {
            project = own;
        }
    }
    if !project.is_empty() {
        found.fact("Project text", project);
    }
    found.controller = chip.map(str::to_string);

    let wear: &[u8] = match chip {
        Some("JMF667" | "JMF670") => &[0, 3, 1],
        Some("MAS0902") => &[0x17, 1, 1],
        _ => &[0, 0, 0],
    };
    let page = ask(session, &[&[0x04, 0xFF, 0, 0, 0, 0][..], wear].concat(), 0x04, 8);
    if let Some(page) = session.kept(&mut found, "Flash name page", page) {
        let name = match chip {
            Some("MAS0902") => name_at(&page, 0x320, 31),
            Some("MAS1102") => name_at(&page, 0x1E0, 31),
            _ => name_at(&page, 0x260, 15),
        };
        if !name.is_empty() {
            found.fact("Flash name", name);
        }
    }
    if chip == Some("MAS1102") && u16_at(&id, 0x430) != 0 {
        found.fact("Erase cycles the flash is made for", u16_at(&id, 0x430));
    }

    flash(session, &mut found, &id, chip);
    if firmware && chip != Some("MAS1102") {
        copy_firmware(session, &mut found, chip);
    }
    let counts = ask(session, &[0x01], 0x01, 0x40);
    session.kept(&mut found, "Erase counts", counts);
    Ok(found)
}

/// Only the MAS0902 and MAS1102 give flash IDs. A table in the ID page lists the chip enables, FFh where there is none.
fn flash(session: &mut Session, found: &mut Found, id: &[u8], chip: Option<&str>) {
    let (table, shift) = match chip {
        Some("MAS0902") => (0x450, 4),
        Some("MAS1102") => (0x474, 3),
        _ => return,
    };
    for entry in id[table..table + 32].iter().filter(|entry| **entry != 0xFF) {
        let (channel, enable) = (entry & 7, entry >> shift);
        match ask(session, &[0x36, channel, enable], 0x36, 1) {
            Ok(page) => {
                let place = format!("Channel {channel}, chip enable {enable}");
                if is_id(&page) {
                    found.pages.push((format!("Flash ID, {place}"), page.clone()));
                    found.bank(place, &page[..7]);
                }
            }
            Err(why) => {
                found.notes.push(format!("Flash ID of channel {channel}, chip enable {enable}: {why}"));
                break;
            }
        }
    }
}

/// 256 KB in four parts, or 384 KB in twelve parts from a MAS0902. A JMF605 and a JMF606 have only the first 128 KB.
fn copy_firmware(session: &mut Session, found: &mut Found, mut chip: Option<&str>) {
    let (parts, sectors) = if chip == Some("MAS0902") { (12, 0x40) } else { (4, 0x80) };
    let mut image = Vec::new();
    for part in 0..parts {
        let answer = session.ata(firmware_request(part * u16::from(sectors) * 2)).and_then(|_| session.ata(answer(0x86, sectors)));
        match answer {
            Ok(reply) => image.extend_from_slice(&reply.data),
            Err(why) => {
                found.notes.push(format!("Firmware, part {}: {why}", part + 1));
                break;
            }
        }
        if part == 0 {
            let mark = text(&image[0x300..]);
            chip = if mark.contains(",606") { Some("JMF606") } else if mark.contains(",605") { Some("JMF605") } else { chip };
        }
        if matches!(chip, Some("JMF605" | "JMF606")) && part == 0x100 / u16::from(sectors) - 1 {
            break;
        }
    }
    if !image.is_empty() {
        found.pages.push(("Firmware image".to_string(), image));
    }
}

/// What a drive is running, by the model name it gives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Its own firmware.
    Firmware,
    /// The start-up ROM, which cannot answer until a program is loaded.
    Rom,
    /// A loaded program. True for the one of the MAS0902.
    Loader(bool),
}

pub(crate) fn mode(model: &str) -> Mode {
    match model.trim_end_matches(['\0', ' ']) {
        "Generic FCR SATA Loader Loader Device" | "Generi Loader SATA Device" => Mode::Rom,
        "JMicron JMF61X SATA SSD Loader Device" | "JMicron JMF66X SATA SSD Loader Device" => Mode::Loader(false),
        "Maxiotek GDP" => Mode::Loader(true),
        _ => Mode::Firmware,
    }
}

fn is_pages_request(command: &Command) -> bool {
    let Some(bytes) = payload(command) else { return false };
    match bytes[0] {
        0x86 => bytes[1] == 3 && zeros(bytes, 2),
        0x01 | 0x05 | 0x10 => zeros(bytes, 1),
        0x04 => bytes[1] == 0xFF && zeros(&bytes[..6], 2) && matches!(bytes[6..9], [0, 0, 0] | [0, 3, 1] | [0x17, 1, 1]) && zeros(bytes, 9),
        0x88 => bytes[1] < 8 && bytes[2] < 8 && zeros(bytes, 3),
        _ => bytes.starts_with(OPEN_670) && zeros(bytes, OPEN_670.len()),
    }
}

fn is_pages_answer(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if [(0x86, 8), (0x01, 0x40), (0x04, 8), (0x05, 1), (0x88, 1), (0x10, 1)].iter().any(|(page, sectors)| *ata == answer(*page, *sectors)))
}

/// A part of the firmware by its number.
fn part_request(part: u8) -> Ata {
    request(&[0x86, 3, 0, part])
}

fn is_part_request(command: &Command) -> bool {
    matches!(command, Command::Ata(ata) if (0..8).any(|part| *ata == part_request(part)))
}

fn read_pages(session: &mut Session, firmware: bool) -> Result<Found, String> {
    let mode = mode(&session.drive.model);
    if mode == Mode::Rom {
        return Err("This drive is in its start-up ROM mode and cannot answer until a maker's program is loaded, which this read does not do. Nothing was sent.".to_string());
    }
    let mut found = Found::default();
    open(session, &mut found, true);
    match mode {
        // A drive with a loader is opened a second time before its reads, a MAS0902 without the JMF670 request.
        Mode::Loader(mas0902) => {
            open(session, &mut found, !mas0902);
            loader(session, &mut found, mas0902);
        }
        _ => firmware_pages(session, &mut found, firmware),
    }
    Ok(found)
}

/// The command that opens the maker's two commands, and behind it the request that opens a JMF670.
pub(crate) fn open(session: &mut Session, found: &mut Found, jmf670: bool) {
    match session.ata(switch(0xDA, 0x41)).or_else(|_| session.ata(switch(0xDC, 0x4A))) {
        Ok(_) if jmf670 => {
            if let Err(why) = session.ata(request(OPEN_670)) {
                found.notes.push(format!("The request that opens a JMF670: {why}"));
            }
        }
        Ok(_) => {}
        Err(why) => found.notes.push(format!("The drive refused both commands that open it: {why}")),
    }
}

fn firmware_pages(session: &mut Session, found: &mut Found, firmware: bool) {
    let id = ask(session, &[0x86, 3], 0x86, 8);
    // Without this page the drive does not answer as one of these controllers, so nothing more is sent.
    let Some(id) = session.kept(found, "ID page", id) else { return };
    let whole = (0..0x800).step_by(16).rev().find(|at| id[at + 2..].starts_with(b"SSD")).map(|at| text(&id[at..at + 512])).unwrap_or_default();
    if !whole.is_empty() {
        found.fact("Firmware text", &whole);
    }
    let chip = controller(&whole);
    // Here the first text of this form counts.
    if let Some(at) = (0..0x800).step_by(16).find(|at| id[at + 1..].starts_with(b":/")) {
        found.fact("Project text", text(&id[at..(at + 512).min(id.len())]));
    }
    found.controller = chip.map(str::to_string);
    if firmware {
        copy_parts(session, found, chip);
    }
    let counts = ask(session, &[0x01], 0x01, 0x40);
    session.kept(found, "Erase counts", counts);

    let wear: &[u8] = match chip {
        Some("JMF670") => &[0, 3, 1],
        Some("MAS0902") => &[0x17, 1, 1],
        _ => &[0, 0, 0],
    };
    let page = ask(session, &[&[0x04, 0xFF, 0, 0, 0, 0][..], wear].concat(), 0x04, 8);
    if let Some(page) = session.kept(found, "Flash name page", page) {
        let name = match chip {
            Some("MAS0902") => name_at(&page, 0x320, 31),
            Some("MAS1102") => name_at(&page, 0x1E0, 31),
            _ => name_at(&page, 0x260, 15),
        };
        if !name.is_empty() {
            found.fact("Flash name", name);
        }
    }
    if let Err(why) = session.ata(smart_enable()) {
        found.notes.push(format!("Turning SMART on: {why}"));
        return;
    }
    let data = session.ata(smart_read()).map(|reply| reply.data);
    session.kept(found, "SMART data", data);
}

/// 256 KB in four parts, or in eight from a MAS0902. A JMF605 and a JMF606 have only the first 128 KB.
fn copy_parts(session: &mut Session, found: &mut Found, mut chip: Option<&str>) {
    let (parts, sectors) = if chip == Some("MAS0902") { (8, 0x40) } else { (4, 0x80) };
    let mut image = Vec::new();
    for part in 0..parts {
        match session.ata(part_request(part)).and_then(|_| session.ata(answer(0x86, sectors))) {
            Ok(reply) => image.extend_from_slice(&reply.data),
            Err(why) => {
                found.notes.push(format!("Firmware, part {}: {why}", part + 1));
                break;
            }
        }
        if part == 0 {
            let mark = text(&image[0x300..]);
            chip = if mark.contains(",606") { Some("JMF606") } else if mark.contains(",605") { Some("JMF605") } else { chip };
        }
        if matches!(chip, Some("JMF605" | "JMF606")) && part == 1 {
            break;
        }
    }
    if !image.is_empty() {
        found.pages.push(("Firmware image".to_string(), image));
    }
}

/// The reads a loaded program answers: the first flash ID with the layout, every chip enable, and the flash's own description.
pub(crate) fn loader(session: &mut Session, found: &mut Found, mas0902: bool) {
    let page = ask(session, &[0x05], 0x05, 1);
    let Some(page) = session.kept(found, "Flash layout", page) else { return };
    found.controller = mas0902.then(|| "MAS0902".to_string());
    if is_id(&page) {
        let unchecked = if names::level(&page[..7]) == Some(crate::evidence::Level::Code) { ", from VLO's rules, not checked with a real chip" } else { "" };
        let name = names::name(&page[..7]).map(|name| format!(" ({name}{unchecked})")).unwrap_or_default();
        found.fact("First flash ID", format!("{}{name}", hex(&page[..7])));
    }
    found.fact("Channels", page[7]);
    found.fact("Banks", page[8]);
    found.fact("Chip enables per channel", page[9]);
    let (mut channels, mut enables) = (page[7].min(8), page[9].min(8));
    if mas0902 {
        found.notes.push("A MAS0902 may not give its flash IDs and layout, and the ID of channel 0 may be damaged.".to_string());
        if channels == 0 && enables == 0 {
            (channels, enables) = (4, 1);
        }
    }
    'all: for channel in 0..channels {
        let mut count = 0;
        for enable in 0..8 {
            match ask(session, &[0x88, channel, enable], 0x88, 1) {
                Ok(page) => {
                    if page[0] != 0xFF && page[..6].iter().any(|byte| *byte != 0) {
                        count += 1;
                        let place = format!("Channel {channel}, chip enable {enable}");
                        found.pages.push((format!("Flash ID, {place}"), page.clone()));
                        found.bank(place, &page[..7]);
                    }
                }
                Err(why) => {
                    found.notes.push(format!("Flash ID of channel {channel}, chip enable {enable}: {why}"));
                    break 'all;
                }
            }
            if count >= enables {
                break;
            }
        }
    }
    let page = ask(session, &[0x10], 0x10, 1);
    if let Some(page) = session.kept(found, "Parameter page", page) {
        if page.starts_with(&[0xFF, 0xE5, 0x10]) {
            found.notes.push("The drive could not read the flash's own description.".to_string());
        } else {
            parameter_page::add(found, &page);
        }
    }
}
