//! Marvell's controllers without DRAM: the NVMe 88NV1160 and 88NV1140, and the SATA 88NV1120. One command reads a page of the
//! controller and another says which page the next read is to bring: FEh and FDh on NVMe, FCh and FDh on SATA. Taken from
//! mv1160_flash_id 0.141a and mv1120_flash_id 0.241a.
use crate::{hex, text, u16_at, u32_at, Ata, Bus, Command, Data, Found, Nvme, Recipe, Session};

pub const NVME: Recipe = Recipe {
    id: "marvell-nvme",
    maker: "Marvell",
    chips: "88NV1160, DM1160, DM1140",
    bus: Bus::Nvme,
    sends: "SSID reads the controller's own page and three pages of the maker, and sends the drive two requests of 512 bytes that say which page to read. A locked drive is not unlocked, so it shows no flash IDs. Experimental: never tried on a real drive, and it is not known whether a request changes anything.",
    fits: |drive| matches!(drive.pci.0, 0x1B4B | 0x11AB),
    allows: allows_nvme,
    read: |session| read_nvme(session, None),
};

pub const SATA: Recipe = Recipe {
    id: "marvell-sata",
    maker: "Marvell",
    chips: "88NV1120",
    bus: Bus::Sata,
    sends: "SSID reads the controller's own page and three pages of the maker, and sends the drive two requests of 512 bytes that say which page to read. A locked drive is not unlocked, so it shows no flash IDs. Experimental: never tried on a real drive, and it is not known whether a request changes anything.",
    // Firmware of this maker writes this word into the drive's own description.
    fits: |drive| marked(&drive.identify),
    allows: allows_sata,
    read: |session| read_sata(session, None),
};

/// A request names page 1 or page 5 in its first byte and holds nothing else.
fn is_page_name(bytes: &[u8]) -> bool {
    bytes.len() == 512 && matches!(bytes[0], 1 | 5) && bytes[1..].iter().all(|byte| *byte == 0)
}

pub(crate) fn allows_nvme(command: &Command) -> bool {
    match command {
        Command::Nvme(Nvme { opcode: 0xFE, flags: 0, nsid: 0, words: [0x80, 0, 0, 0, 0, 0xA1 | 0xC2], data: Data::In(512) }) => true,
        Command::Nvme(Nvme { opcode: 0xFD, flags: 0, nsid: 0, words: [0x80, 0, 0, 0, 0x6299, 0x50], data: Data::Out(bytes) }) => is_page_name(bytes),
        Command::Nvme(Nvme { opcode: 0xFE, flags: 0, nsid: 0, words: [0x100, 0, 0, 0, 0x6299, 0x50], data: Data::In(1024) }) => true,
        _ => false,
    }
}

pub(crate) fn allows_sata(command: &Command) -> bool {
    let Command::Ata(Ata { registers, upper: Some(upper), dma: false, data }) = command else { return false };
    match (*registers, *upper, data) {
        ([0xD0, 1, 0, 0, 0, 0xE0, 0xFC], [0, 0, 0, 0xA1 | 0xC2, 0], Data::In(512)) => true,
        ([0xD0, 1, 0xF0, 0x30, 0, 0xE0, 0xFD], [0, 0, 0, 0x50, 0], Data::Out(bytes)) => is_page_name(bytes),
        ([0xD0, 2, 0xF0, 0x30, 0, 0xE0, 0xFC], [0, 0, 0, 0x50, 0], Data::In(1024)) => true,
        _ => false,
    }
}

/// The two pages that are asked for with a request first.
const FLASH_IDS: u8 = 1;
const SETTINGS: u8 = 5;

pub(crate) fn controller_page() -> Nvme {
    Nvme { opcode: 0xFE, words: [0x80, 0, 0, 0, 0, 0xA1], data: Data::In(512), ..Nvme::default() }
}

fn request(page: u8) -> Nvme {
    let mut bytes = vec![0u8; 512];
    bytes[0] = page;
    Nvme { opcode: 0xFD, words: [0x80, 0, 0, 0, 0x6299, 0x50], data: Data::Out(bytes), ..Nvme::default() }
}

fn answer() -> Nvme {
    Nvme { opcode: 0xFE, words: [0x100, 0, 0, 0, 0x6299, 0x50], data: Data::In(1024), ..Nvme::default() }
}

fn extra_health() -> Nvme {
    Nvme { opcode: 0xFE, words: [0x80, 0, 0, 0, 0, 0xC2], data: Data::In(512), ..Nvme::default() }
}

pub(crate) fn marked(identify: &[u8]) -> bool {
    identify.get(0x154..0x15C) == Some(b"amlvasat")
}

/// The page number of the maker's command goes into the upper half of the middle address register.
pub(crate) fn ata(command: u8, page: u8, count: u8, address: [u8; 2], data: Data) -> Ata {
    Ata { registers: [0xD0, count, address[0], address[1], 0, 0xE0, command], upper: Some([0, 0, 0, page, 0]), dma: false, data }
}

pub(crate) fn controller_page_sata() -> Ata {
    ata(0xFC, 0xA1, 1, [0, 0], Data::In(512))
}

fn extra_health_sata() -> Ata {
    ata(0xFC, 0xC2, 1, [0, 0], Data::In(512))
}

fn request_sata(page: u8) -> Ata {
    let mut bytes = vec![0u8; 512];
    bytes[0] = page;
    ata(0xFD, 0x50, 1, [0xF0, 0x30], Data::Out(bytes))
}

fn answer_sata() -> Ata {
    ata(0xFC, 0x50, 2, [0xF0, 0x30], Data::In(1024))
}

/// Undoes TEA with the key the drive sends in the same page. Some firmware scrambles its texts this way.
fn unscramble(bytes: &mut [u8], key: &[u8]) {
    let key: [u32; 4] = std::array::from_fn(|at| u32_at(key, at * 4));
    for block in bytes.chunks_exact_mut(8) {
        let (mut low, mut high, mut sum) = (u32_at(block, 0), u32_at(block, 4), 0x9E37_79B9u32.wrapping_mul(32));
        for _ in 0..32 {
            high = high.wrapping_sub((low >> 5).wrapping_add(key[3]) ^ low.wrapping_mul(16).wrapping_add(key[2]) ^ low.wrapping_add(sum));
            low = low.wrapping_sub((high >> 5).wrapping_add(key[1]) ^ high.wrapping_mul(16).wrapping_add(key[0]) ^ high.wrapping_add(sum));
            sum = sum.wrapping_sub(0x9E37_79B9);
        }
        block[..4].copy_from_slice(&low.to_le_bytes());
        block[4..].copy_from_slice(&high.to_le_bytes());
    }
}

/// A request and the page it brings. The page is not asked for when the request was refused.
fn ask(session: &mut Session, page: u8) -> Result<Vec<u8>, String> {
    session.nvme(request(page))?;
    session.nvme(answer())
}

/// The texts of the controller's page. `false` when the page does not name one of `names`, also after unscrambling.
fn texts(found: &mut Found, page: &mut [u8], names: &[&[u8]]) -> bool {
    let named = |page: &[u8]| names.iter().any(|name| page.starts_with(name));
    if !named(page) {
        let key = page[0x80..0x90].to_vec();
        unscramble(&mut page[..0x40], &key);
        if !named(page) {
            return false;
        }
        unscramble(&mut page[0x190..0x1B0], &key);
    }
    found.fact("Firmware information", text(&page[..0x40]));
    flash_name(found, page);
    true
}

fn flash_name(found: &mut Found, page: &[u8]) {
    if page[0x190..0x194].iter().any(|byte| *byte != 0) {
        found.fact("Flash name", text(&page[0x190..0x1B0]));
    }
}

/// The flash IDs, eight bytes for each bank.
fn flash_ids(found: &mut Found, page: &[u8], banks: usize, skip: fn(&[u8]) -> bool) {
    if !page[0x202..].starts_with(b"Read Nand ID OK:") {
        found.notes.push("The drive did not say that reading the flash IDs worked.".to_string());
    }
    for (slot, id) in page[..banks * 8].chunks_exact(8).enumerate() {
        if !skip(id) {
            found.bank(format!("Bank {slot}"), id);
        }
    }
}

/// `planes` is where the number of planes is. It is not the same place in every controller.
fn flash_settings(found: &mut Found, page: &[u8], blocks: usize, planes: usize) {
    if !page[0x202..].starts_with(b"Get Flash Param OK.") {
        found.notes.push("The drive did not say that reading the flash settings worked.".to_string());
    }
    found.fact("Blocks per plane", u16_at(page, blocks));
    found.fact("Planes", page[planes]);
    found.fact("Flash settings, raw bytes", hex(&page[..48]));
}

/// What opens a locked controller. It gets the controller's own page and returns when the drive is open.
pub(crate) type Open<'a> = &'a dyn Fn(&mut Session, &[u8]) -> Result<(), String>;

pub(crate) fn read_nvme(session: &mut Session, open: Option<Open>) -> Result<Found, String> {
    let mut found = Found::default();
    let first = session.nvme(controller_page());
    let Some(mut page) = session.kept(&mut found, "Controller page", first) else { return Ok(found) };
    if !texts(&mut found, &mut page, &[b"DM1140", b"DM1160"]) {
        found.notes.push("The drive's answer does not name an 88NV1160, so SSID asked for nothing more.".to_string());
        return Ok(found);
    }
    found.controller = Some(format!("Marvell {}", text(&page[..6])));
    if let Some(open) = open {
        if let Err(why) = open(session, &page) {
            found.notes.push(why);
            return Ok(found);
        }
    } else if page[0x90] == 0 {
        found.notes.push(LOCKED.to_string());
        return Ok(found);
    }

    let ids = ask(session, FLASH_IDS);
    if let Some(ids) = session.kept(&mut found, "Flash IDs", ids) {
        flash_ids(&mut found, &ids, 64, |id| id.iter().all(|byte| *byte == 0));
    }
    let settings = ask(session, SETTINGS);
    if let Some(settings) = session.kept(&mut found, "Flash settings", settings) {
        flash_settings(&mut found, &settings, 4, 0x22);
    }
    let health = session.nvme(extra_health());
    if let Some(health) = session.kept(&mut found, "Maker's extra health values", health) {
        let rows = (0..0xC4).step_by(4).filter(|at| u32_at(&health, *at) != 0).map(|at| vec![at.to_string(), (u32_at(&health, at) as i32).to_string()]).collect();
        found.table("Maker's extra health values", &["Place", "Value"], rows);
    }
    Ok(found)
}

const UNSUPPORTED: &str = "This looks like a Marvell controller with firmware that may not be supported.";
const LOCKED: &str = "This drive is locked. SSID does not unlock it, so it reads no flash IDs from it.";

pub(crate) fn read_sata(session: &mut Session, open: Option<Open>) -> Result<Found, String> {
    let mut found = Found::default();
    let send = |session: &mut Session, command: Ata| session.ata(command).map(|reply| reply.data);
    let first = send(session, controller_page_sata());
    let empty = matches!(&first, Ok(page) if page.iter().all(|byte| *byte == 0));
    let Some(mut page) = session.kept(&mut found, "Controller page", first) else {
        // Firmware that may not be supported can answer with nothing. It reads as a locked drive.
        if empty && marked(&session.drive.identify) {
            found.controller = Some("Marvell 88NV1120".to_string());
            found.notes.push(UNSUPPORTED.to_string());
            found.notes.push(LOCKED.to_string());
        }
        return Ok(found);
    };
    if !texts(&mut found, &mut page, &[b"DM1120"]) {
        // Only a controller that names itself is opened.
        if open.is_some() || !marked(&session.drive.identify) {
            found.notes.push("The drive's answer does not name an 88NV1120, so SSID asked for nothing more.".to_string());
            return Ok(found);
        }
        found.notes.push(UNSUPPORTED.to_string());
        flash_name(&mut found, &page);
    }
    found.controller = Some("Marvell 88NV1120".to_string());
    if let Some(open) = open {
        if let Err(why) = open(session, &page) {
            found.notes.push(why);
            return Ok(found);
        }
    } else if page[0x90] == 0 {
        found.notes.push(LOCKED.to_string());
        return Ok(found);
    }

    let health = send(session, extra_health_sata());
    session.kept(&mut found, "Maker's extra health values", health);
    let ids = send(session, request_sata(FLASH_IDS)).and_then(|_| send(session, answer_sata()));
    if let Some(ids) = session.kept(&mut found, "Flash IDs", ids) {
        flash_ids(&mut found, &ids, 60, |id| id[0] == 0xFF || id.iter().all(|byte| *byte == 0));
    }
    let settings = send(session, request_sata(SETTINGS)).and_then(|_| send(session, answer_sata()));
    if let Some(settings) = session.kept(&mut found, "Flash settings", settings) {
        flash_settings(&mut found, &settings, 0, 0x1E);
    }
    Ok(found)
}
