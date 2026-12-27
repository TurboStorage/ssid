//! Names a flash from its ID, the way the newest of VLO's tools does (maxio_nvme_fid 0.382a).

use crate::evidence::{self, Level};

/// Micron, Intel and SpecTek: name, the ID bytes from the second one on.
const MICRON: &[(&str, &[u8])] = &[
    ("176L(B47R)", &[0xC3, 0x08, 0x32, 0xEA, 0x30]),
    ("176L(B47R)", &[0xD3, 0x89, 0x32, 0xEA, 0x30]),
    ("176L(B47R)", &[0xE3, 0x8A, 0x32, 0xEA, 0x30]),
    ("176L(B47T)", &[0xC3, 0x08, 0x32, 0xEA, 0x34]),
    ("176L(B47T)", &[0xD3, 0x89, 0x32, 0xEA, 0x34]),
    ("176L(B47T)", &[0xE3, 0x8A, 0x32, 0xEA, 0x34]),
    ("176L(N48R)", &[0xD3, 0x0C, 0x32, 0xEA, 0x30]),
    ("176L(N48R)", &[0xE3, 0x8D, 0x32, 0xEA, 0x30]),
    ("176L(N48R)", &[0xF3, 0x8E, 0x32, 0xEA, 0x30]),
    ("232L(B57T)", &[0xC3, 0x08, 0x32, 0xE6, 0x30]),
    ("232L(B57T)", &[0xD3, 0x89, 0x32, 0xE6, 0x30]),
    ("232L(B57T)", &[0xE3, 0x8A, 0x32, 0xE6, 0x30]),
    ("232L(B58R)", &[0xD3, 0x08, 0x32, 0xE8, 0x30]),
    ("232L(B58R)", &[0xE3, 0x89, 0x32, 0xE8, 0x30]),
    ("232L(B58R)", &[0xF3, 0x8A, 0x32, 0xE8, 0x30]),
    ("232L(B58R)", &[0xD3, 0x08, 0x32, 0xE8, 0x31]),
    ("232L(B58R)", &[0xE3, 0x89, 0x32, 0xE8, 0x31]),
    ("232L(B58R)", &[0xF3, 0x8A, 0x32, 0xE8, 0x31]),
    ("232L(N58R)", &[0xD3, 0x0C, 0x42, 0xEE, 0x30]),
    ("232L(N58R)", &[0xE3, 0x8D, 0x42, 0xEE, 0x30]),
    ("232L(N58R)", &[0xF3, 0x8E, 0x42, 0xEE, 0x30]),
    ("232L(N58R)", &[0xD3, 0x0C, 0x42, 0xEE, 0x31]),
    ("232L(N58R)", &[0xE3, 0x8D, 0x42, 0xEE, 0x31]),
    ("232L(N58R)", &[0xF3, 0x8E, 0x42, 0xEE, 0x31]),
    ("276L(B68S)", &[0xD3, 0x08, 0x32, 0xE8, 0x34]),
    ("276L(B68S)", &[0xE3, 0x89, 0x32, 0xE8, 0x34]),
    ("276L(B68S)", &[0xF3, 0x8A, 0x32, 0xE8, 0x34]),
    ("276L(B68S)", &[0xD3, 0x08, 0x32, 0xE8, 0x35]),
    ("276L(B68S)", &[0xE3, 0x89, 0x32, 0xE8, 0x35]),
    ("276L(B68S)", &[0xF3, 0x8A, 0x32, 0xE8, 0x35]),
    ("50nm(L52A)", &[0xD5, 0x94, 0x3E, 0x74]),
    ("50nm(L52A)", &[0xD7, 0xD5, 0x3E, 0x78]),
    ("34nm(M62A)", &[0x48, 0x00, 0x26, 0x89]),
    ("34nm(M62A)", &[0x68, 0x01, 0xA6, 0x89]),
    ("34nm(L63B)", &[0x68, 0x04, 0x46, 0x89]),
    ("34nm(L63B)", &[0x88, 0x05, 0xC6, 0x89]),
    ("34nm(L63B)", &[0x68, 0x04, 0x46, 0xA9]),
    ("25nm(M73A)", &[0x68, 0x00, 0x27, 0xA9]),
    ("25nm(M73A)", &[0x88, 0x01, 0xA7, 0xA9]),
    ("25nm(M73A)", &[0x68, 0x20, 0x27, 0xA9]),
    ("25nm(L73A)", &[0x68, 0x04, 0x4A, 0xA9]),
    ("25nm(L73A)", &[0x88, 0x05, 0xCA, 0xA9]),
    ("25nm(L74A)", &[0x88, 0x04, 0x4B, 0xA9, 0x00]),
    ("25nm(L74A)", &[0xA8, 0x05, 0xCB, 0xA9, 0x00]),
    ("25nm(L74A)", &[0x88, 0x24, 0x4B, 0xA9, 0x00]),
    ("20nm(L84A)", &[0x88, 0x24, 0x4B, 0xA9, 0x84]),
    ("20nm(L84A)", &[0x64, 0x44, 0x4B, 0xA9]),
    ("20nm(L84A)", &[0x84, 0xC5, 0x4B, 0xA9]),
    ("20nm(L84C)", &[0x64, 0x64, 0x3C, 0xA1]),
    ("20nm(L84C)", &[0x64, 0x64, 0x3C, 0xA5]),
    ("20nm(L84C)", &[0x84, 0xE5, 0x3C, 0xA5]),
    ("20nm(L85A)", &[0x84, 0x64, 0x3C, 0xA5]),
    ("20nm(L85A)", &[0xA4, 0xE5, 0x3C, 0xA5]),
    ("20nm(L85C)", &[0x84, 0x64, 0x3C, 0xA9]),
    ("20nm(L85C)", &[0xA4, 0xE5, 0x3C, 0xA9]),
    ("16nm(L95B)", &[0x84, 0x64, 0x54, 0xA9]),
    ("16nm(L95B)", &[0xA4, 0xE5, 0x54, 0xA9]),
    ("34nm(B63A)", &[0x68, 0x08, 0x56, 0x8A]),
    ("25nm(B74A)", &[0x88, 0x08, 0x5F, 0xA9]),
    ("25nm(B74A)", &[0x88, 0x08, 0x5F, 0x89]),
    ("25nm(B74A)", &[0x88, 0x28, 0x5F, 0xA9]),
    ("25nm(B74A)", &[0xA8, 0x09, 0xDF, 0x89]),
    ("25nm(B74A)", &[0xA8, 0x09, 0xDF, 0xA9]),
    ("20nm(B85T)", &[0x84, 0x78, 0x63, 0xA9]),
    ("20nm(B85T)", &[0x84, 0x78, 0x7B, 0xA9]),
    ("20nm(B85T)", &[0xA4, 0xF9, 0x63, 0xA9]),
    ("20nm(B85T)", &[0xA4, 0xF9, 0x7B, 0xA9]),
    ("16nm(B95A)", &[0x84, 0x48, 0x63, 0xA9]),
    ("32L(L04A)", &[0x64, 0x44, 0x32, 0xA5]),
    ("32L(L05B)", &[0x84, 0x44, 0x34, 0xAA]),
    ("32L(B05A)", &[0x84, 0x58, 0x32, 0xA1]),
    ("32L(L05A)", &[0xA4, 0x64, 0x34, 0xAA]),
    ("32L(L06A)", &[0xA4, 0xE4, 0x34, 0x8A]),
    ("32L(L06B)", &[0xA4, 0x64, 0x32, 0xAA]),
    ("32L(L06B)", &[0xC4, 0xE5, 0x32, 0xAA]),
    ("32L(B0KB)", &[0xB4, 0x78, 0x32, 0xAA]),
    ("32L(B0KB)", &[0xCC, 0xF9, 0x32, 0xAA]),
    ("64L(B16A)", &[0xA4, 0x08, 0x32, 0xA1]),
    ("64L(B16A)", &[0xA4, 0x88, 0x32, 0xA1]),
    ("64L(B16A)", &[0xC4, 0x89, 0x32, 0xA1]),
    ("64L(B17A)", &[0xC4, 0x08, 0x32, 0xA6]),
    ("64L(B17A)", &[0xD4, 0x89, 0x32, 0xA6]),
    ("64L(B17A)", &[0xE4, 0x8A, 0x32, 0xA6]),
    ("64L(N18A)", &[0xD4, 0x0C, 0x32, 0xAA]),
    ("96L(B27A)", &[0xC4, 0x18, 0x32, 0xA2]),
    ("96L(B27A)", &[0xD4, 0x99, 0x32, 0xA2]),
    ("96L(B27A)", &[0xE4, 0x9A, 0x32, 0xA2]),
    ("96L(B27B)", &[0xC3, 0x08, 0x32, 0xE6, 0x00]),
    ("96L(B27B)", &[0xD3, 0x89, 0x32, 0xE6]),
    ("96L(B27B)", &[0xE3, 0x8A, 0x32, 0xE6]),
    ("96L(N28A)", &[0xD3, 0x1C, 0x32, 0xC6]),
    ("96L(N28A)", &[0xD3, 0x9C, 0x32, 0xC6]),
    ("96L(N28A)", &[0xE3, 0x9D, 0x32, 0xC6]),
    ("96L(N28A)", &[0xF3, 0x9E, 0x32, 0xC6]),
    ("96L(M26A)", &[0xA3, 0x60, 0x32, 0xC6]),
    ("128L(B36R)", &[0xA3, 0x78, 0x32, 0xE5]),
    ("128L(B37R)", &[0xC3, 0x78, 0x32, 0xEA]),
];
/// Intel's own flash, by the whole ID.
const INTEL: &[(&str, &[u8])] = &[
    ("144L(N38A)", &[0x89, 0xD3, 0xAC, 0x32, 0xC6]),
    ("144L(N38A)", &[0x89, 0xE3, 0xAD, 0x32, 0xC6]),
    ("144L(N38B)", &[0x89, 0xD3, 0xAC, 0x32, 0xC2]),
    ("144L(N38B)", &[0x89, 0xE3, 0xAD, 0x32, 0xC2]),
    ("192L(Q5171A)", &[0x89, 0x09, 0x28, 0x32, 0xC2]),
    ("192L(Q5171A)", &[0x89, 0x09, 0x29, 0x32, 0xC2]),
    ("192L(Q5171A)", &[0x89, 0x09, 0x2A, 0x32, 0xC2]),
    ("192L(Q5171A)", &[0x89, 0x09, 0x2B, 0x32, 0xC2]),
    ("192L(N4PA)", &[0x89, 0x05, 0x04, 0x32, 0xC2]),
    ("192L(N4PA)", &[0x89, 0x05, 0x05, 0x32, 0xC2]),
    ("192L(N4PA)", &[0x89, 0x05, 0x06, 0x32, 0xC2]),
    ("192L(N4PA)", &[0x89, 0x05, 0x07, 0x32, 0xC2]),
];
/// The model of a YMTC flash, behind its generation.
const YMTC: &[(&str, &[u8])] = &[
    ("(x1-9050)", &[0xC3, 0x48, 0x25, 0x10]),
    ("(x2-6070)", &[0xD5, 0x58, 0x8D, 0x20]),
    ("(x2-9060)", &[0xC4, 0x28, 0x49, 0x20]),
    ("(x2-9060)", &[0xC5, 0x29, 0x49, 0x20]),
    ("-128L(x3-9060)", &[0xC4, 0x28, 0x49, 0x30]),
    ("-128L(x3-9060)", &[0xC5, 0x29, 0x49, 0x30]),
    ("-232L(x3-9070)", &[0xC5, 0x58, 0x71, 0x30]),
    ("-232L(x3-9070)", &[0xC6, 0x59, 0x71, 0x30]),
    ("-232L(x3-6070)", &[0xC5, 0x5C, 0x55, 0x30]),
];

const YMTC_FLASH: u8 = 0x9B;
const HYNIX: u8 = 0xAD;
const SAMSUNG: u8 = 0xEC;

pub fn maker(first: u8) -> Option<&'static str> {
    Some(match first {
        0x01 => "Spansion",
        0x04 => "Fujitsu",
        0x07 => "Renesas",
        0x20 => "STMicro",
        0x2C => "Micron",
        0x45 => "Sandisk",
        0x4A => "SMIC",
        0x51 => "Qimonda",
        0x89 => "Intel",
        0x92 => "ESMT(PowerChip)",
        0x98 => "Toshiba",
        0x9B => "YMTC",
        0xAD => "Hynix",
        0xB5 => "Spectek",
        0xC2 => "Macronix",
        0xC8 => "ESMT(MIRA-PSC)",
        0xEC => "Samsung",
        0xEF => "Winbond",
        _ => return None,
    })
}

fn listed(list: &[(&'static str, &[u8])], id: &[u8]) -> Option<&'static str> {
    list.iter().find(|(_, bytes)| id.starts_with(bytes)).map(|(name, _)| *name)
}

/// The generation, and whether the ID gives the size of one die instead of that of a chip enable.
fn generation(id: &[u8; 8]) -> (Option<String>, bool) {
    let plain = |name: &str| (Some(name.to_string()), false);
    match id[0] {
        0x2C | 0x89 | 0xB5 => (listed(MICRON, &id[1..]).or_else(|| listed(INTEL, id)).map(str::to_string), matches!(id[1], 0x05 | 0x09)),
        0x45 | 0x98 => match id[5] & 0x27 {
            0x00 => plain("A19nm"),
            0x01 => plain("15nm"),
            0x02 => plain("70nm"),
            0x03 => plain("56nm"),
            0x04 => plain("43nm"),
            0x05 => plain("32nm"),
            0x06 => plain("24nm"),
            0x07 => plain("19nm"),
            0x21 => plain("48L BiCS2"),
            0x22 => plain("64L BiCS3"),
            0x23 => plain("96L BiCS4"),
            0x24 => plain("112L BiCS5"),
            0x25 => plain("162L BiCS6"),
            0x26 => plain("218L BiCS8"),
            _ => (None, false),
        },
        HYNIX => match id[5] {
            0x25 | 0x40 | 0x45 | 0x48 | 0x49 | 0x4A | 0x65 | 0xE5 => plain("16nm"),
            0x41 => plain("41nm"),
            0x42 => plain("32nm"),
            0x43 | 0xC3 => plain("26nm"),
            0x44 | 0xC4 => plain("20nm"),
            0x50 | 0xE0 => plain("14nm"),
            0x60 => plain("3dv1"),
            0x70 => (Some("3dv2-36L".into()), true),
            0x80 => (Some("3dv3-48L".into()), true),
            0x90 => (Some("3dv4-72L".into()), true),
            0xA0 | 0xA2 => (Some("3dv5-96L".into()), true),
            0xB0 | 0xB2 => (Some("3dv6-128L".into()), true),
            0xC0 | 0xC2 => (Some("3dv7-176L".into()), true),
            0xD0 => (Some("3dv8-238L".into()), true),
            _ => (None, false),
        },
        SAMSUNG => match id[5] {
            0x40 | 0xC0 => plain("51nm"),
            0x41 => plain("42nm"),
            0x42 => plain("32nm"),
            0x43 | 0xC3 => plain("27nm"),
            0x44 | 0xC4 => plain("21nm"),
            0xC1 => plain("3dv6e-136L"),
            0xC2 | 0xCE => plain("3dv7-176L"),
            0xC5 => plain("19nm"),
            0xC6 => plain("16nm"),
            0xC7 => plain("3dv1-24L"),
            0xC8 => plain("3dv2-32L"),
            0xC9 => plain("3dv3-48L"),
            0xCA => plain("14nm"),
            0xCB => plain("3dv4-64L"),
            0xCC => plain("3dv5-92L"),
            0xCD => plain("3dv6-136L"),
            0xCF => plain("3dv8-236L"),
            _ => (None, false),
        },
        YMTC_FLASH => {
            let step = match id[4] >> 4 & 7 { 1 => "3dv2-64L", 2 => "3dv3-128L", 3 => "3dv4", 4 => "3dv5", _ => "" };
            let whole = format!("{step}{}", listed(YMTC, &id[1..]).unwrap_or(""));
            ((!whole.is_empty()).then_some(whole), false)
        }
        _ => (None, false),
    }
}

fn cell(id: &[u8; 8]) -> &'static str {
    let code = usize::from(id[2] >> 2 & 3);
    match id {
        // Intel's stacked flash counts from three bits on.
        [0x89, 0x05 | 0x09, ..] if code > 0 => ["", "TLC", "QLC", "PLC"][code],
        [YMTC_FLASH, 0xD5, 0x58, 0x8D, 0x20, ..] => "QLC",
        _ => ["SLC", "MLC", "TLC", "QLC"][code],
    }
}

fn page(id: &[u8; 8]) -> Option<&'static str> {
    match (id[0], id[3] & 3) {
        (0x45 | 0x98 | HYNIX | SAMSUNG, code) => Some(["2k", "4k", "8k", "16k"][usize::from(code)]),
        (YMTC_FLASH, 0) => Some("8k"),
        (YMTC_FLASH, 1) => Some("16k"),
        _ => None,
    }
}

/// 4/3 Tbit, which no whole number of Gbit gives.
const FOUR_THIRDS: u32 = 0x555;

/// The size byte of the ID, in Gbit.
fn gigabits(id: &[u8; 8]) -> Option<u32> {
    Some(match (id[0], id[1]) {
        (0x45 | 0x98 | HYNIX | SAMSUNG, 0xD3) => 8,
        (0x45 | 0x98 | HYNIX | SAMSUNG, 0xD5) => 16,
        (0x45 | 0x98 | HYNIX | SAMSUNG, 0xD7) => 32,
        (0x45 | 0x98 | HYNIX | SAMSUNG, 0xDE) | (HYNIX, 0xEE) => 64,
        (0x45 | 0x98, 0x3A | 0x4A | 0x4C) | (HYNIX, 0x3A | 0x5A) | (SAMSUNG, 0x1A | 0x3A) => 128,
        (0x45 | 0x98, 0x3C | 0x3D) | (HYNIX, 0x3C | 0x5C) | (SAMSUNG, 0x1C | 0x3C | 0x5C) => 256,
        (0x45 | 0x98, 0x3E | 0x4E) | (HYNIX, 0x3E | 0x5E | 0x7E) | (SAMSUNG, 0x1E | 0x5E) => 512,
        (0x45 | 0x98, 0x48) | (HYNIX, 0x89) | (SAMSUNG, 0x1F | 0x5F) => 1024,
        (0x45 | 0x98, 0x49) | (SAMSUNG, 0x11 | 0x51) => 2048,
        (0x45 | 0x98, 0x73 | 0x7A) => FOUR_THIRDS,
        (0x45 | 0x98, 0xFF) => 4096,
        (0x45 | 0x98, 0x40) => 8192,
        (0x2C | 0x89 | 0xB5, size) => match size {
            0x48 | 0xD5 => 16,
            0x68 | 0xD7 => 32,
            0x64 | 0x88 | 0xD9 => 64,
            0x84 | 0xA8 => 128,
            0xA3 | 0xA4 => 256,
            0xB4 => 384,
            0xC3 | 0xC4 => 512,
            0xCC => 768,
            0x05 | 0xD3 | 0xD4 => 1024,
            0x09 => FOUR_THIRDS,
            0xE3 | 0xE4 => 2048,
            0xF3 => 4096,
            _ => return None,
        },
        (YMTC_FLASH, 0xC3) => 256,
        (YMTC_FLASH, 0xC4) => 512,
        (YMTC_FLASH, 0xC5) => 1024,
        (YMTC_FLASH, 0xC6) => 2048,
        (YMTC_FLASH, 0xD5) => FOUR_THIRDS,
        _ => return None,
    })
}

fn planes(id: &[u8; 8]) -> Option<u32> {
    match id[0] {
        0x45 | 0x98 => (id[4] >> 2 & 3).checked_sub(id[2] & 3).map(|power| 1 << power),
        YMTC_FLASH if id[3] & 0xE0 < 0x60 => Some(1 << (id[3] >> 5 & 3)),
        _ => None,
    }
}

/// The rule that gives an ID its generation: the maker byte, the listed bytes where a list names it, and the name.
fn rule(id: &[u8; 8]) -> Option<(u8, Option<&'static [u8]>, String)> {
    let name = generation(id).0?;
    let listed = match id[0] {
        0x2C | 0x89 | 0xB5 => MICRON.iter().find(|(_, bytes)| id[1..].starts_with(bytes)).or_else(|| INTEL.iter().find(|(_, bytes)| id.starts_with(bytes))).map(|(_, bytes)| *bytes),
        _ => None,
    };
    Some((id[0], listed, name))
}

/// What stands behind the generation in an ID's name. None where the name holds no generation.
pub fn level(id: &[u8]) -> Option<Level> {
    let whole = |id: &[u8]| {
        let mut whole = [0u8; 8];
        let length = id.len().min(8);
        whole[..length].copy_from_slice(&id[..length]);
        whole
    };
    Some(evidence::level(&rule(&whole(id))?, |known| rule(&whole(known))))
}

/// Maker, generation, cells, page size, size per chip enable and per die, and planes, as far as the ID tells them.
pub fn name(id: &[u8]) -> Option<String> {
    let mut whole = [0u8; 8];
    let length = id.len().min(8);
    whole[..length].copy_from_slice(&id[..length]);
    let id = &whole;
    let mut words = vec![maker(id[0])?.to_string()];
    let (generation, size_is_one_die) = generation(id);
    words.extend(generation);
    words.push(cell(id).to_string());
    words.extend(page(id).map(str::to_string));
    if let Some(size) = gigabits(id) {
        let dies = 1 << (id[2] & 3);
        let (enable, die) = if size_is_one_die { (size * dies, size) } else { (size, size / dies) };
        let say = |amount: u32, of: &str| if size == FOUR_THIRDS { format!("{:.2}Tb/{of}", f64::from(amount) / 1024.0) } else { format!("{amount}Gb/{of}") };
        words.push(say(enable, "CE"));
        words.push(say(die, "die"));
    }
    words.extend(planes(id).map(|planes| format!("{planes}Plane/die")));
    Some(words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_gets_its_name() {
        assert_eq!(name(&[0x2C, 0xC3, 0x08, 0x32, 0xEA, 0x30]).as_deref(), Some("Micron 176L(B47R) TLC 512Gb/CE 512Gb/die"));
        assert_eq!(name(&[]), None);
        assert_eq!(level(&[0x2C, 0xC3, 0x08, 0x32, 0xEA, 0x30]), Some(Level::Part));
        assert_eq!(level(&[0xEC, 0x3A, 0x94, 0x43, 0xA4, 0xCA]), Some(Level::Print));
        assert_eq!(level(&[0x2C, 0xD3, 0x89, 0x32, 0xEA, 0x34]), Some(Level::Code));
        assert_eq!(level(&[]), None);
    }
}
