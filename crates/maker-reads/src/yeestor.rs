//! Yeestor (SiliconGo) SATA controllers. Five reads in a set order (the knock) make the last one answer with the controller's
//! own page instead of the sector. Everything here is a read: nothing is written to the drive's sectors. Taken from sg_flash_id
//! 0.145a.
use crate::{names, text, u32_at, Ata, Bus, Command, Data, Found, Recipe, Session};

pub const READ: Recipe = Recipe {
    id: "yeestor-sata",
    maker: "Yeestor",
    chips: "YS9081, YS9082, YS9083 (SiliconGo, SATA)",
    bus: Bus::Sata,
    sends: "SSID turns SMART on and reads a few sectors in a set order, after which the controller answers with its own page. Nothing is written to the drive. Experimental: never tried on a real drive.",
    fits: |drive| drive.model.contains("YS908"),
    allows,
    read,
};

/// The sector the answer comes back in. The tool sends its DMA reads without marking them as DMA, and so does SSID.
const ANSWER: u32 = 0x55AA;
const KNOCK: [u32; 5] = [0x5500, 0x0055, 0xAA00, 0x00AA, ANSWER];

fn sector(lba: u32) -> Ata {
    let [low, middle, high, _] = lba.to_le_bytes();
    Ata { registers: [0, 1, low, middle, high, 0x40, 0xC8], data: Data::In(512), ..Ata::default() }
}

/// One SMART command. Without data it turns SMART on.
fn smart(features: u8, data: bool) -> Ata {
    Ata { registers: [features, u8::from(data), 0, 0x4F, 0xC2, 0x40, 0xB0], data: if data { Data::In(512) } else { Data::None }, ..Ata::default() }
}

fn allows(command: &Command) -> bool {
    let Command::Ata(ata) = command else { return false };
    [0, 1].iter().chain(&KNOCK).any(|lba| *ata == sector(*lba)) || *ata == smart(0xD8, false) || *ata == smart(0xD0, true)
}

fn fetch(session: &mut Session, lba: u32) -> Result<Vec<u8>, String> {
    session.ata(sector(lba)).map(|reply| reply.data)
}

fn read(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    if let Err(why) = session.ata(smart(0xD8, false)) {
        found.notes.push(format!("SMART could not be turned on: {why}"));
    }
    let health = session.ata(smart(0xD0, true)).map(|reply| reply.data);
    let health = session.kept(&mut found, "SMART data", health);
    fetch(session, 1)?;
    let before = fetch(session, ANSWER)?;
    let mut page = Vec::new();
    for lba in KNOCK {
        page = fetch(session, lba).map_err(|why| format!("The drive did not answer one of the reads that ask for the controller's page. {why}"))?;
    }
    // Reading sector 0 ends the exchange.
    let _ = fetch(session, 0);
    if page == before {
        return Err("The drive did not answer as a Yeestor controller does.".to_string());
    }
    let named = page[0x28..].starts_with(b"SG90");
    found.controller = Some(if named {
        text(&page[0x28..0x30])
    } else if u32_at(&page, 0) == 0 && u32_at(&page, 4) == 0x8573_08F2 {
        "Yeestor, without a name (1)".to_string()
    } else if page[0] == 0 {
        "Yeestor, without a name (2)".to_string()
    } else {
        return Err("The drive did not answer as a Yeestor controller does.".to_string());
    });
    if let Some(health) = health {
        health_text(&mut found, &health);
    }
    // Some firmware puts the flash ID into the identify data.
    if let Some(id) = session.drive.identify.get(295..303) {
        if matches!(id[0], 0x2C | 0x45 | 0x89 | 0x98 | 0x9B | 0xAD | 0xB5 | 0xEC) && names::name(id).is_some() {
            found.bank("Identify data".to_string(), id);
        }
    }
    for bank in 0..16 {
        let id = &page[0x78 + bank * 8..0x80 + bank * 8];
        if id[..2] != [0, 0] && id[0] != 0xFF {
            found.bank(format!("Bank {bank}"), id);
        }
    }
    found.pages.push(("Controller page".to_string(), page));
    Ok(found)
}

/// A date or version some firmware keeps in its SMART data, from the first printable byte at 177h to 183h.
fn health_text(found: &mut Found, data: &[u8]) {
    let start = (0x177..0x184).find(|at| (0x20..0x80).contains(&data[*at])).unwrap_or(0x177);
    let value = text(&data[start..0x184]);
    if !value.is_empty() {
        found.fact("Text in the health data", value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_command_on_the_list_writes_a_sector() {
        for command in [0x30, 0x34, 0x35, 0xCA, 0xC5] {
            for lba in [0, 1, ANSWER] {
                let mut ata = sector(lba);
                ata.registers[6] = command;
                ata.data = Data::Out(vec![0; 512]);
                assert!(!allows(&Command::Ata(ata)), "{command:X} {lba:X}");
            }
        }
    }
}
