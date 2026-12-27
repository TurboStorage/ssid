//! What the pages of Phison's later controllers have in common: how one is asked for, and what its counters and lists mean.
use crate::phison_usb::{counters, COUNTERS};
use crate::{u16_at, u32_at, Found};

/// What is asked for: the number of the page, its two values and its length in sectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    number: u32,
    first: u32,
    second: u32,
    sectors: u8,
}

pub(crate) fn request(number: u32, first: u32, second: u32, sectors: u8) -> Request {
    Request { number, first, second, sectors }
}

/// CRC-16 with the polynomial 1021h.
pub(crate) fn check_value(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |crc, byte| (0..8).fold(crc ^ u16::from(*byte) << 8, |crc, _| if crc & 0x8000 != 0 { crc << 1 ^ 0x1021 } else { crc << 1 }))
}

/// The command entry that asks for a page.
pub(crate) fn wish(wanted: Request) -> Vec<u8> {
    let mut entry = vec![0u8; 64];
    entry[0] = 0xD2;
    for (at, value) in [(0x28, u32::from(wanted.sectors) * 128), (0x30, wanted.number), (0x34, wanted.first), (0x38, wanted.second)] {
        entry[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let check = check_value(&entry);
    entry[0x3E..0x40].copy_from_slice(&check.to_be_bytes());
    entry
}

const DEFECTS: [&str; 5] = ["Where", "Early", "Read", "Program", "Erase"];

fn four(page: &[u8], at: usize) -> Vec<String> {
    (0..4).map(|column| u16_at(page, at + column * 2).to_string()).collect()
}

pub(crate) fn bank_defects(found: &mut Found, banks: &[usize], page: &[u8]) {
    let rows = banks.iter().map(|bank| [vec![format!("Bank {bank}")], four(page, bank * 8)].concat()).collect();
    found.table("Defects of each chip enable", &DEFECTS, rows);
}

/// How many sectors the defects of every plane take.
pub(crate) fn plane_sectors(system: &[u8]) -> u8 {
    if usize::from(system[0x10]) * usize::from(system[0]) > 64 { 2 } else { 1 }
}

pub(crate) fn plane_defects(found: &mut Found, banks: &[usize], system: &[u8], page: &[u8]) {
    let planes = usize::from(system[0x10]);
    if banks.iter().any(|bank| (bank + 1) * planes * 8 > page.len()) {
        found.notes.push("The page with the defects of each plane is shorter than this drive's planes need, so some are missing.".to_string());
    }
    let mut rows = Vec::new();
    for bank in banks {
        for plane in 0..planes {
            let at = (bank * planes + plane) * 8;
            if at + 8 <= page.len() {
                rows.push([vec![format!("Chip enable {bank}, plane {plane}")], four(page, at)].concat());
            }
        }
    }
    found.table("Defects of each plane", &DEFECTS, rows);
}

/// The maker a flash ID's first byte stands for.
pub(crate) fn maker(first: u8) -> Option<&'static str> {
    [(0x2C, "Micron"), (0x45, "Sandisk"), (0x89, "Intel"), (0x98, "Toshiba"), (0x9B, "YMTC"), (0xAD, "Hynix"), (0xB5, "Spectek"), (0xEC, "Samsung"), (0x01, "Spansion"), (0x04, "Fujitsu"), (0x07, "Renesas"), (0x20, "STMicro"), (0x4A, "SMIC"), (0x51, "Qimonda"), (0x92, "ESMT(PowerChip)"), (0xC2, "Macronix"), (0xC8, "ESMT(MIRA-PSC)"), (0xEF, "Winbond")]
        .into_iter().find(|(byte, _)| *byte == first).map(|(_, name)| name)
}

/// One row for each block, one column for each chip enable that has a flash ID.
pub(crate) fn erases(found: &mut Found, counts: &[Vec<u8>], banks: &[usize], blocks: usize) {
    let columns = banks.len().min(counts.len());
    if columns == 0 {
        return;
    }
    let mut bad = 0;
    let mut rows = Vec::new();
    for block in 0..blocks.min(counts[0].len() / 4) {
        let mut row = vec![block.to_string()];
        for page in &counts[..columns] {
            let value = u32_at(page, block * 4);
            row.push(match value {
                0xFFFF_FFFE => {
                    bad += 1;
                    "Bad".to_string()
                }
                value if value >> 28 == 0xF => "-".to_string(),
                value => value.to_string(),
            });
        }
        rows.push(row);
    }
    let head: Vec<String> = std::iter::once("Block".to_string()).chain(banks[..columns].iter().map(|bank| format!("Chip enable {bank}"))).collect();
    found.table("Erase count of each block", &head.iter().map(String::as_str).collect::<Vec<_>>(), rows);
    found.fact("Bad blocks in the erase counts", bad);
}

/// Temperatures and counters from the controller details.
pub(crate) fn health(found: &mut Found, chip: u8, system: &[u8]) {
    if chip == 12 {
        let degrees = |value: u16| u32::from(value).wrapping_sub(0x111);
        for (name, at) in [("Highest temperature ever, °C", 0x2CC), ("Lowest temperature ever, °C", 0x2CE), ("Highest temperature since power on, °C", 0x2D0), ("Lowest temperature since power on, °C", 0x2D2), ("Temperature when the link came up, °C", 0x2D4), ("Temperature, °C", 0x3E0), ("Temperature inside, °C", 0x3E2)] {
            let value = u16_at(system, at);
            if value != 0 && value != 0xFFFF {
                found.fact(name, degrees(value));
            }
        }
    }
    // The last counters are laid out another way than on the portable SSDs.
    let mut rows = counters(system, &COUNTERS[..COUNTERS.len() - 2]);
    rows.extend(counters(system, &[("Flash max pecycle", 0x28C, 2)]));
    if chip == 12 {
        rows.extend(counters(system, &[("Revoked vb number", 0x28E, 2), ("Acceptable revoked vb number", 0x290, 2), ("Maximum pca value", 0x300, 8), ("Vuc buffer base", 0x308, 4), ("Vuc buffer size", 0x30C, 4), ("Host read count", 0x310, 8), ("Host write count", 0x318, 8), ("Background read count", 0x320, 8)]));
    }
    found.table("Status and flash counters (may be wrong)", &["Name", "Value"], rows);
}

/// One value for each die. A dash stands for a die without one.
pub(crate) fn flash_temperatures(found: &mut Found, page: &[u8], enables: usize) {
    if (0..64).all(|at| u16_at(page, at * 2) == 0) {
        return;
    }
    let (mut shown, mut list) = (0, Vec::new());
    for at in 0..256 {
        let value = u16_at(page, at * 2);
        if value != 0 {
            shown += 1;
            list.push(u32::from(value).wrapping_sub(0x111).to_string());
        } else if shown >= enables {
            break;
        } else {
            list.push("-".to_string());
        }
    }
    found.fact("Flash temperature of each die, °C", list.join(" "));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_value_is_the_one_ssid_sends_over_nvme() {
        assert_eq!(u32_at(&wish(request(0x80, 0, 0, 8)), 0x3C), 0x0972_0000);
    }
}
