//! The parameter page a flash chip keeps about itself, in the ONFI or the JEDEC form.
use crate::{cells, text, u16_at, u32_at, Found};

/// Adds what the page says. False when it is neither form.
pub fn add(found: &mut Found, page: &[u8]) -> bool {
    let form = match page.get(..4) {
        Some(b"ONFI") => "ONFI",
        Some(b"JESD") => "JEDEC",
        _ => return false,
    };
    if page.len() < 256 {
        return false;
    }
    found.fact("Flash describes itself in the form of", form);
    found.fact("Flash maker, by the chip", text(&page[32..44]));
    found.fact("Flash model, by the chip", text(&page[44..64]));
    found.fact("Page size", format!("{} + {} bytes", u32_at(page, 80), u16_at(page, 84)));
    found.fact("Pages per block, by the chip", u32_at(page, 92));
    found.fact("Blocks per die, by the chip", u32_at(page, 96));
    found.fact("Dies per chip enable, by the chip", page[100]);
    if (1..=4).contains(&page[102]) {
        found.fact("Cells, by the chip", cells(page[102] - 1));
    }
    if form == "ONFI" {
        found.fact("Most bad blocks per die", u16_at(page, 103));
        // A value and how often it is multiplied by ten.
        if page[106] < 7 && page[105] != 0 {
            found.fact("Erase cycles, by the chip", u32::from(page[105]) * 10u32.pow(u32::from(page[106])));
        }
        found.fact("Planes per die, by the chip", 1u32 << (page[113] & 0xF));
    } else {
        found.fact("Planes per die, by the chip", 1u32 << (page[104] & 0xF));
    }
    true
}

/// What the page says about one feature, by the bit that stands for it.
type Bits = [(u32, &'static str)];

const ONFI_FEATURES: &Bits = &[(0, "16-bit data bus width"), (1, "multiple LUN operations"), (2, "non-sequential page programming"), (3, "multi-plane program and erase operations"), (4, "odd to even page Copyback"), (5, "NV-DDR"), (6, "multi-plane read operations"), (7, "extended parameter page"), (8, "program page register clear enhancement")];
const ONFI_LATER_FEATURES: &Bits = &[(11, "Volume addressing"), (12, "external Vpp"), (13, "NV-DDR3"), (14, "ZQ calibration"), (15, "Package Electrical Specification")];
const ONFI_COMMANDS: &Bits = &[(0, "Page Cache Program command"), (1, "Read Cache commands"), (2, "Get Features and Set Features"), (3, "Read Status Enhanced"), (4, "Copyback"), (5, "Read Unique ID"), (6, "Change Read Column Enhanced"), (7, "Change Row Address"), (8, "Small Data Move"), (9, "Reset LUN"), (10, "Volume Select"), (11, "ODT Configure"), (12, "LUN Get and LUN Set Features"), (13, "ZQ calibration (Long and Short)")];
const ADVANCED: &Bits = &[(0, "Random Data Out"), (1, "Multi-plane Page Program"), (2, "Multi-plane Copyback Program"), (3, "Multi-plane Block Erase")];
const TRAINING: &Bits = &[(0, "Explicit DCC Training"), (1, "Implicit (command based) DCC training"), (2, "Read DQ training"), (3, "Write TX DQ training"), (4, "Write RX DQ training"), (5, "Internal vrefq Training"), (6, "Per-Pin Vrefq Training (offset method)"), (7, "Per-Pin Vrefq Training (Absolute Value method)")];
const TRAINING_15: &Bits = &[(0, "Write Duty Cycle Adjustment Training (WDCA)")];
const ONFI_PLANES: &Bits = &[(0, "Overlapped / concurrent multi-plane support"), (1, "no block address restrictions"), (2, "program cache supported"), (3, "Address restrictions for cache operations"), (4, "read cache supported"), (5, "lower bit XNOR block address restriction")];
const EZ_NAND: &Bits = &[(0, "enable/disable of automatic retries"), (1, "Copyback for other planes & LUNs"), (2, "Requires Copyback Adjacency")];
const JEDEC_FEATURES: &Bits = &[(0, "16-bit data bus width"), (1, "multiple LUN operations"), (2, "non-sequential page programming"), (3, "multi-plane program and erase operations"), (4, "multi-plane read operations"), (5, "Synchronous DDR"), (6, "Toggle Mode DDR"), (7, "external Vpp"), (8, "program page register clear enhancement"), (9, "changing pin function between WP_n and ODT_n")];
const JEDEC_COMMANDS: &Bits = &[(0, "Page Cache Program command"), (1, "Read Cache commands"), (2, "Get Features and Set Features"), (3, "Read Status Enhanced (Primary)"), (4, "Copyback"), (5, "Read Unique ID"), (6, "Random Data Out (Primary)"), (7, "Multi-plane Copyback Program (Primary)"), (8, "Small Data Move"), (9, "Reset LUN (Primary)"), (10, "Synchronous Reset")];
const JEDEC_SECONDARY: &Bits = &[(0, "Multi-plane Read"), (1, "Multi-plane Read Cache Random"), (2, "Multi-plane Copyback Read"), (3, "Random Data Out"), (4, "Multi-plane Program"), (5, "Multi-plane Copyback Program"), (6, "Multi-plane Block Erase"), (7, "Read Status Enhanced")];
const JEDEC_PLANES: &Bits = &[(0, "No multi-plane block address restrictions"), (1, "program cache supported"), (2, "read cache supported")];
const JEDEC_SYNC: &Bits = &[(0, "tCAD value to use"), (1, "Device supports CK stopped for data input")];
const DRIVE_STRENGTH: &Bits = &[(0, "35 Ohm and 50 Ohm, default 35 Ohm"), (1, "25 Ohm"), (2, "18 Ohm"), (3, "37.5 Ohm and 50 Ohm, default 37.5 Ohm"), (4, "35 Ohm, 37.5 Ohm and 50 Ohm, default 35 Ohm")];

// The speed that each bit of a timing word stands for, from the lowest bit up.
const ASYNC: &[u16] = &[10, 20, 28, 33, 40, 50];
const NV_DDR: &[u16] = &[40, 66, 100, 133, 166, 200];
const NV_DDR2: &[u16] = &[66, 80, 133, 166, 200, 266, 333, 400, 533, 667, 800];
const NV_DDR3: &[u16] = &[166, 200, 266, 333, 400, 533, 667, 800, 1066, 1200, 1333, 1466, 1600, 1800, 2000, 2200, 2400];
const TOGGLE_DDR2: &[u16] = &[33, 40, 66, 83, 100, 133, 166, 200, 266, 333, 400, 533, 667, 800];
const SYNC_DDR: &[u16] = &[20, 33, 50, 66, 83, 100];
const TOGGLE_DDR3: &[u16] = &[33, 40, 66, 83, 100, 133, 166, 200, 266, 333, 400, 533, 600, 800, 900, 1000, 1100, 1200, 1400, 1600, 1800];

/// The check value of a page: CRC-16 with the polynomial 8005h, started at 4F4Eh.
fn check_value(bytes: &[u8]) -> u16 {
    let mut value = 0x4F4Eu16;
    for byte in bytes {
        value ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            value = if value & 0x8000 == 0 { value << 1 } else { value << 1 ^ 0x8005 };
        }
    }
    value
}

struct Page<'a>(&'a [u8]);

impl Page<'_> {
    fn u8(&self, at: usize) -> u8 {
        self.0.get(at).copied().unwrap_or(0)
    }
    fn u16(&self, at: usize) -> u16 {
        u16_at(self.0, at)
    }
    fn u32(&self, at: usize) -> u32 {
        u32_at(self.0, at)
    }
}

fn supported(rows: &mut Vec<Vec<String>>, group: &str, mask: u32, names: &Bits) {
    rows.extend(names.iter().filter(|(bit, _)| mask >> bit & 1 != 0).map(|(_, name)| vec![group.to_string(), name.to_string()]));
}

/// The fastest speed a timing word names. Bits that stand for no known speed leave the word as it is.
fn speed(found: &mut Found, name: &str, mask: u32, speeds: &[u16], unit: &str) {
    if mask == 0 {
        return;
    }
    let fastest = speeds.iter().enumerate().rev().find(|(bit, _)| mask >> bit & 1 != 0);
    found.fact(name, fastest.map_or(format!("0x{mask:X} (no known speed)"), |(_, speed)| format!("up to {speed} {unit} (0x{mask:X})")));
}

fn tenths(value: u16) -> String {
    format!("{}.{}", value / 10, value % 10)
}

/// A count of erase cycles: a value and how often it is multiplied by ten.
fn cycles(value: u8, power: u8) -> String {
    let all = 10u64.checked_pow(u32::from(power)).and_then(|factor| factor.checked_mul(u64::from(value)));
    let number = all.map_or(format!("{value} x 10^{power}"), |all| all.to_string());
    if power < 6 && all.is_some_and(|all| all <= 100_000) { number } else { format!("{number} (doubtful)") }
}

/// Everything a flash parameter page says: what `add` shows and the rest. False when it is neither form.
pub fn add_all(found: &mut Found, bytes: &[u8]) -> bool {
    if !add(found, bytes) {
        return false;
    }
    let page = Page(bytes);
    let mut rows = Vec::new();
    let onfi = bytes.starts_with(b"ONFI");
    if page.u8(0x40) != 0 || !onfi {
        found.fact("JEDEC maker number, by the chip", format!("0x{:02X}", page.u8(0x40)));
    }
    let planes = page.u8(if onfi { 0x71 } else { 0x68 }) & 0xF;
    found.fact("Plane address bits, by the chip", planes);
    match page.u8(0x66) {
        5 => found.fact("Cells, by the chip", "PLC"),
        0xFF => found.fact("Cells, by the chip", "Not specified"),
        _ => {}
    }
    found.fact("Row and column address cycles", format!("{} + {}", page.u8(0x65) & 0xF, page.u8(0x65) >> 4));
    if onfi {
        onfi_rest(found, &page, &mut rows);
    } else {
        jedec_rest(found, &page, &mut rows);
    }
    let end = if onfi { 0xFE } else { 0x1FE };
    if (onfi || page.u16(4) & 4 != 0) && bytes.len() >= end + 2 {
        let written = page.u16(end);
        let result = if written == check_value(&bytes[..end]) { "correct" } else { "wrong" };
        found.fact("Check value of the page", format!("0x{written:04X}, {result}"));
    }
    found.table("What the chip says it can do", &["Group", "Feature"], rows);
    true
}

fn onfi_rest(found: &mut Found, page: &Page, rows: &mut Vec<Vec<String>>) {
    if page.u8(0x41) != 0 || page.u8(0x42) != 0 {
        found.fact("Date code, by the chip", format!("20{:02}-{:02}", page.u8(0x41), page.u8(0x42)));
    }
    let versions = page.u16(4);
    let version = [(13, "5.1"), (12, "5.0"), (11, "4.2"), (10, "4.1"), (9, "4.0"), (8, "3.2"), (7, "3.1"), (6, "3.0"), (5, "2.3"), (4, "2.2"), (3, "2.1"), (2, "2.0"), (1, "1.0")].iter().find(|(bit, _)| versions >> bit & 1 != 0);
    found.fact("ONFI version", version.map_or(format!("0x{versions:X}"), |(_, version)| format!("{version} (0x{versions:X})")));
    let features = u32::from(page.u16(6));
    found.fact("Features word", format!("0x{features:04X}"));
    supported(rows, "Features", features, ONFI_FEATURES);
    // Byte 7 bit 1 means another thing in the newer form of the page, which byte 5 bit 4 marks.
    let newer = page.u8(5) & 0x10 != 0;
    if features & 0x200 != 0 {
        rows.push(vec!["Features".to_string(), if newer { "NV-LPDDR4" } else { "EZ NAND" }.to_string()]);
    }
    if features & 0x400 != 0 {
        rows.push(vec!["Features".to_string(), "NV-DDR2".to_string()]);
    }
    supported(rows, "Features", features, ONFI_LATER_FEATURES);
    let commands = u32::from(page.u16(8));
    found.fact("Optional commands word", format!("0x{commands:04X}"));
    supported(rows, "Optional commands", commands, ONFI_COMMANDS);
    for (name, at, names) in [("Advanced commands", 10, ADVANCED), ("Training commands", 11, TRAINING), ("Second training commands", 15, TRAINING_15)] {
        found.fact(&format!("{name} byte"), format!("0x{:02X}", page.u8(at)));
        supported(rows, name, u32::from(page.u8(at)), names);
    }
    found.fact("Extended parameter page length", u32::from(page.u16(12)) * 16);
    found.fact("Parameter pages", page.u8(14));
    // The partial page is a data length of four bytes and a spare length of two.
    let (data, spare) = (page.u32(0x56), page.u16(0x5A));
    if !newer && (data != 0 || spare != 0) {
        found.fact("Partial page size", format!("{data} + {spare} bytes"));
        found.fact("Partial programming attributes", page.u8(0x6F));
    }
    found.fact("Programs per page", page.u8(0x6E));
    // `add` leaves out a count of zero and a very large one, and says nothing about a doubtful one.
    if page.u8(0x69) == 0 || cycles(page.u8(0x69), page.u8(0x6A)).ends_with("(doubtful)") {
        found.fact("Erase cycles as written", cycles(page.u8(0x69), page.u8(0x6A)));
    }
    found.fact("Good blocks at the start", page.u8(0x6B));
    found.fact("Erase cycles of the good blocks at the start", power_of_ten(page.u8(0x6C), page.u8(0x6D)));
    found.fact("Bits the error correction must repair", if page.u8(0x70) == 0xFF { "see the extended page".to_string() } else { page.u8(0x70).to_string() });
    found.fact("Multi-plane attributes byte", format!("0x{:02X}", page.u8(0x72)));
    supported(rows, "Multi-plane", u32::from(page.u8(0x72)), ONFI_PLANES);
    if page.u8(5) & 0x70 == 0 {
        found.fact("EZ NAND byte", format!("0x{:02X}", page.u8(0x73)));
        supported(rows, "EZ NAND", u32::from(page.u8(0x73)), EZ_NAND);
    }
    speed(found, "Asynchronous speed", u32::from(page.u16(0x81)), ASYNC, "MHz");
    speed(found, "NV-DDR speed", u32::from(page.u8(0x8D)), NV_DDR, "MT/s");
    speed(found, "NV-DDR2 speed", u32::from(page.u8(0xA2)) << 8 | u32::from(page.u8(0x8E)), NV_DDR2, "MT/s");
    let high = if page.u8(5) & 0x70 != 0 { u32::from(page.u16(0x74)) << 16 } else { 0 };
    speed(found, "NV-DDR3 speed", high | u32::from(page.u16(0xA0)), NV_DDR3, "MT/s");
    speed(found, "NV-LPDDR4 speed", u32::from(page.u8(0x78)) << 16 | u32::from(page.u16(0xEC)), NV_DDR3, "MT/s");
    found.fact("Warm-up cycles", format!("{}/{}", page.u8(0x9F) >> 4, page.u8(0x9F) & 0xF));
    for (name, at) in [("Longest page program time (tProg)", 0x85), ("Longest block erase time (tBERS)", 0x87), ("Longest page read time (tR)", 0x89), ("Shortest column change time (tCCS)", 0x8B), ("Shortest tRMP", 0x98), ("Shortest tADL", 0x9A)] {
        found.fact(name, page.u16(at));
    }
    found.fact("Most pin capacitance of the data lines", page.u8(0x80));
    for (name, at) in [("Usual clock pin capacitance", 0x90), ("Usual data pin capacitance", 0x92), ("Usual input pin capacitance", 0x94)] {
        found.fact(name, tenths(page.u16(at)));
    }
    found.fact("Most input pin capacitance", page.u8(0x96));
    found.fact("Vendor revision", page.u16(0xA4));
    found.fact("Parameter page revision", page.u8(0xFD));
    found.fact("Read retry byte", page.u8(0xB4));
}

/// A value times a power of ten, as far as it can be counted.
fn power_of_ten(value: u8, power: u8) -> String {
    10u64.checked_pow(u32::from(power)).and_then(|factor| factor.checked_mul(u64::from(value))).map_or(format!("{value} x 10^{power}"), |all| all.to_string())
}

fn jedec_rest(found: &mut Found, page: &Page, rows: &mut Vec<Vec<String>>) {
    let versions = page.u16(4);
    let version = if versions & 4 != 0 { " (parameter page rev 1.0)" } else if versions & 2 != 0 { " (vendor specific parameter page)" } else { "" };
    found.fact("JEDEC version", format!("0x{versions:X}{version}"));
    let features = u32::from(page.u16(6));
    if features != 0 {
        found.fact("Features word", format!("0x{features:04X}"));
        supported(rows, "Features", features, JEDEC_FEATURES);
    }
    let commands = page.u32(8) & 0xFF_FFFF;
    if commands != 0 {
        found.fact("Optional commands word", format!("0x{commands:04X}"));
        supported(rows, "Optional commands", commands, JEDEC_COMMANDS);
    }
    let secondary = u32::from(page.u16(11));
    if secondary != 0 {
        found.fact("Secondary commands word", format!("0x{secondary:04X}"));
        supported(rows, "Secondary commands", secondary, JEDEC_SECONDARY);
    }
    found.fact("Parameter pages", page.u8(13));
    found.fact("Programs per page", page.u8(0x67));
    if page.u8(0x69) != 0 {
        found.fact("Multi-plane attributes byte", format!("0x{:02X}", page.u8(0x69)));
        supported(rows, "Multi-plane", u32::from(page.u8(0x69)), JEDEC_PLANES);
    }
    speed(found, "Asynchronous speed", u32::from(page.u16(0x90)), ASYNC, "MHz");
    speed(found, "Toggle DDR2 speed", u32::from(page.u16(0x92)), TOGGLE_DDR2, "MHz");
    speed(found, "Synchronous DDR speed", u32::from(page.u16(0x94)), SYNC_DDR, "MHz");
    speed(found, "Toggle DDR3 speed", page.u32(0xAC), TOGGLE_DDR3, "MHz");
    speed(found, "Toggle DDR4 speed", page.u32(0xB0), TOGGLE_DDR3, "MHz");
    if page.u8(0x98) != 0 {
        found.fact("Synchronous DDR features byte", format!("0x{:02X}", page.u8(0x98)));
        supported(rows, "Synchronous DDR", u32::from(page.u8(0x98)), JEDEC_SYNC);
    }
    for (name, at) in [("Longest page program time (tProg)", 0x99), ("Longest block erase time (tBERS)", 0x9B), ("Longest page read time (tR)", 0x9D), ("Shortest tRMP", 0x9F), ("Shortest column change time (tCCS)", 0xA1), ("Address to data loading time (tADL), ns", 0xAA)] {
        found.fact(name, page.u16(at));
    }
    for (name, at) in [("Usual data pin capacitance", 0xA3), ("Usual input pin capacitance", 0xA5), ("Usual clock pin capacitance", 0xA7)] {
        found.fact(name, tenths(page.u16(at)));
    }
    if page.u8(0xA9) != 0 {
        found.fact("Drive strength byte", format!("0x{:02X}", page.u8(0xA9)));
        supported(rows, "Drive strength", u32::from(page.u8(0xA9)), DRIVE_STRENGTH);
    }
    found.fact("Good blocks at the start", page.u8(0xD0));
    found.fact("Erase cycles of the good blocks at the start", power_of_ten(page.u8(0xD1), page.u8(0xD2)));
    let blocks = (0..4usize)
        .filter_map(|number| {
            let at = 0xD3 + 8 * number;
            let block = page.0.get(at..at + 8)?;
            block.iter().any(|byte| *byte != 0).then(|| vec![number.to_string(), block[0].to_string(), block[1].to_string(), u16_at(block, 2).to_string(), cycles(block[4], block[5])])
        })
        .collect();
    found.table("Error correction and endurance", &["Block", "Bits to repair", "Codeword size", "Most bad blocks per die", "Erase cycles"], blocks);
    if page.0.len() >= 0x1A6 {
        found.fact("Vendor revision", page.u16(0x1A4));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_forms_are_read_and_anything_else_is_not() {
        let mut page = vec![0u8; 512];
        page[..4].copy_from_slice(b"ONFI");
        page[32..44].copy_from_slice(b"MADE UP     ");
        page[80..86].copy_from_slice(&[0, 0x40, 0, 0, 0xA0, 8]);
        page[92..101].copy_from_slice(&[0, 9, 0, 0, 0xF8, 3, 0, 0, 1]);
        (page[102], page[103], page[105], page[106], page[113]) = (3, 40, 3, 3, 2);
        let mut found = Found::default();
        assert!(add(&mut found, &page));
        let value = |found: &Found, name: &str| found.facts.iter().find(|(known, _)| known == name).map(|(_, value)| value.clone());
        for (name, wanted) in [("Flash maker, by the chip", "MADE UP"), ("Page size", "16384 + 2208 bytes"), ("Pages per block, by the chip", "2304"), ("Blocks per die, by the chip", "1016"), ("Cells, by the chip", "TLC"), ("Erase cycles, by the chip", "3000"), ("Planes per die, by the chip", "4")] {
            assert_eq!(value(&found, name).as_deref(), Some(wanted), "{name}");
        }
        page[..4].copy_from_slice(b"JESD");
        page[104] = 1;
        let mut found = Found::default();
        assert!(add(&mut found, &page));
        assert_eq!(value(&found, "Planes per die, by the chip").as_deref(), Some("2"));
        page[0] = 0;
        assert!(!add(&mut Found::default(), &page) && !add(&mut Found::default(), b"ONFI"));
    }
}
