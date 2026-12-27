//! Silicon Motion's portable SSDs and USB sticks. They are only read, with the maker's own SCSI command.
//! Taken from smi_pssd_flash_id 0.11a.
use crate::{cells, text, u16_at, Bus, Command, Data, Found, Recipe, Scsi, Session};

pub const PORTABLE: Recipe = Recipe {
    id: "silicon-motion-portable",
    maker: "Silicon Motion",
    chips: "SM2320, maybe SM2322 and SM2324 (portable SSDs and USB sticks)",
    bus: Bus::Usb,
    sends: "SSID asks the drive what it is, turns SMART on, and reads up to four of the controller's own pages with the maker's command. Nothing is written to the drive. Experimental: never tried on a real drive.",
    fits: |drive| drive.model.contains("SM2320"),
    allows: allows_portable,
    read: read_portable,
};

fn send(session: &mut Session, cdb: Vec<u8>, data: Data) -> Result<Vec<u8>, String> {
    session.send(Command::Scsi(Scsi { cdb, data })).map(|reply| reply.data)
}

fn inquiry(length: u8) -> Vec<u8> {
    vec![0x12, 0, 0, 0, length, 0]
}

/// An ATA command through the drive's translation: protocol, flags, features, count and command.
fn through(protocol: u8, flags: u8, features: u8, count: u8, command: u8) -> Vec<u8> {
    let smart = command == 0xB0;
    vec![0xA1, protocol, flags, features, count, 0, if smart { 0x4F } else { 0 }, if smart { 0xC2 } else { 0 }, if smart { 0x40 } else { 0 }, command, 0, 0]
}

fn capacity(long: bool) -> Vec<u8> {
    let mut cdb = vec![0u8; if long { 16 } else { 10 }];
    cdb[0] = if long { 0x9E } else { 0x25 };
    if long {
        cdb[1] = 0x10;
    }
    cdb
}

/// The maker's command for one of the controller's pages: its number and its length in sectors.
fn maker_page(number: u8, length: u8) -> Vec<u8> {
    let mut cdb = vec![0u8; 16];
    cdb[..3].copy_from_slice(&[0xC2, number, length]);
    if number == 0x40 {
        cdb[7] = 1;
    }
    cdb
}

fn portable_commands() -> [Scsi; 11] {
    let read = |cdb: Vec<u8>, length: usize| Scsi { cdb, data: Data::In(length) };
    [
        read(inquiry(56), 56),
        read(inquiry(80), 80),
        read(through(0x08, 0x0E, 0, 1, 0xEC), 512),
        Scsi { cdb: through(0x06, 0x0C, 0xD8, 0, 0xB0), data: Data::None },
        read(through(0x08, 0x0E, 0xD0, 1, 0xB0), 512),
        read(capacity(false), 8),
        read(capacity(true), 32),
        read(maker_page(0x40, 4), 2048),
        read(maker_page(0x48, 0x20), 0x4000),
        read(maker_page(0x58, 0x20), 0x4000),
        read(maker_page(0x91, 0x20), 0x4000),
    ]
}

fn allows_portable(command: &Command) -> bool {
    matches!(command, Command::Scsi(scsi) if portable_commands().contains(scsi))
}

fn read_portable(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    let [short, long, identify, smart_on, smart_read, capacity10, capacity16, first, ls, mp, settings] = portable_commands();
    let ask = |session: &mut Session, command: &Scsi| send(session, command.cdb.clone(), command.data.clone());
    let device = ask(session, &short);
    if let Ok(device) = &device {
        found.fact("Name over USB", format!("{}/{}", text(&device[8..16]), text(&device[16..32])));
        found.fact("Revision over USB", text(&device[32..36]));
    }
    let _ = ask(session, &long);
    let identify = ask(session, &identify).map_err(|why| format!("The drive did not say what it is. {why}"))?;
    // ATA text has the two bytes of every word the other way round.
    let swapped: Vec<u8> = identify.chunks_exact(2).flat_map(|pair| [pair[1], pair[0]]).collect();
    for (name, at, length) in [("Model over ATA", 54, 40), ("Firmware over ATA", 46, 8)] {
        found.fact(name, text(&swapped[at..at + length]));
    }
    let _ = ask(session, &smart_on);
    let health = ask(session, &smart_read);
    session.kept(&mut found, "SMART data", health);
    let size = ask(session, &capacity10).ok().map(|answer| u64::from(u32::from_be_bytes([answer[0], answer[1], answer[2], answer[3]])));
    let size = match size {
        Some(0xFFFF_FFFF) => ask(session, &capacity16).ok().map(|answer| answer[..8].iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte))),
        other => other,
    };
    if let Some(last) = size {
        found.fact("Size, MB", (u128::from(last) * 512 + (1 << 19)) >> 20);
    }
    let answer = ask(session, &first);
    let Some(page) = session.kept(&mut found, "Controller page", answer) else { return Ok(found) };
    let name = text(&page[0x1F0..0x1F8]);
    if !name.starts_with("SM23") {
        found.notes.push("The controller did not name itself as one of the SM232x.".to_string());
    }
    found.controller = Some(name).filter(|name| !name.is_empty());
    found.firmware = Some(text(&page[0x1F8..0x200])).filter(|firmware| !firmware.is_empty());
    for bank in 0..32 {
        let id = &page[0x30 + bank * 8..0x38 + bank * 8];
        if id[..2] != [0, 0] {
            found.bank(format!("Bank {bank}"), id);
        }
    }
    if page[0x400..0x40A] == *b"SM2320PARA" {
        found.bank("Settings".to_string(), &page[0x4F0..0x4F8]);
        for (name, at) in [("Channels", 0x414), ("Chip enables per channel", 0x415), ("Planes per die", 0x413), ("Dies per chip enable", 0x417)] {
            found.fact(name, page[at]);
        }
        found.fact("Channels in use", format!("0x{:02X}", page[0x410]));
        found.fact("Chip enables in use", format!("0x{:02X}", page[0x411]));
        found.fact("Cells", cells(page[0x40C] & 3));
        found.fact("Pages per block", u16_at(&page, 0x444));
        found.fact("Pages per block, second number", u16_at(&page, 0x446));
        found.fact("Flash clock", u16_at(&page, 0x47E));
    }
    if page[0x406..0x40A] == *b"PARA" {
        for (name, command) in [("Page 48h, not decoded", ls), ("Page 58h, not decoded", mp), ("Flash settings, not decoded", settings)] {
            let answer = ask(session, &command);
            session.kept(&mut found, name, answer);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portable_read_has_no_write_on_its_list() {
        for command in portable_commands() {
            assert!(!matches!(command.data, Data::Out(_)));
            assert!(![0x0A, 0x2A, 0x8A, 0xAA].contains(&command.cdb[0]));
        }
    }
}
