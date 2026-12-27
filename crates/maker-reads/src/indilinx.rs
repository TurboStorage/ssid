//! Indilinx's SATA controllers. A vendor command (FEh) gives the Everest code and its health values, and READ LOG EXT gives the
//! logs with the erase counts and bad blocks of each bank. Taken from idx_info 0.123a.
use crate::{text, u16_at, u32_at, Ata, Bus, Command, Data, Found, Recipe, Session};

pub const SATA: Recipe = Recipe {
    id: "indilinx-sata",
    maker: "Indilinx",
    chips: "drives with a BF3 flash type, and Everest",
    bus: Bus::Sata,
    sends: "SSID sends one maker's command that asks for the Everest code, then reads the maker's logs with erase counts and bad blocks. Up to 70 reads, and nothing is unlocked or loaded. A drive with neither an Everest code nor a BF3 flash type gets the first command only. Experimental: never tried on a real drive, and it is not known whether the maker's command changes anything.",
    // The two BF3 flash types the tool knows by name, and the one Everest drive its history names.
    fits: |drive| {
        let flash = bf3(&drive.identify).unwrap_or_default();
        flash.contains("DDJ") || flash.contains("DDK") || drive.model.starts_with("OCZ-OCTANE")
    },
    allows,
    read,
};

pub(crate) fn allows(command: &Command) -> bool {
    let Command::Ata(Ata { registers, upper, dma: false, data: Data::In(length) }) = command else { return false };
    match (*registers, *upper, *length) {
        ([0x04 | 0x02, 1, 0, 0, 0, 0, 0xFE], None, 512) => true,
        ([0, 0x21, 0xA2, bank, 0, 0x40, 0x2F], Some([0, 0, 0, 0, 0]), 0x4200) => bank < 32,
        ([0, 1, 0xA0, 0, 0, 0x40, 0x2F], Some([0, 0, 0, 0, 0]), 512) => true,
        ([0, 0x30, 0xA1, 0x00 | 0x10, 0, 0x40, 0x2F], Some([0, 0, 0, 0, 0]), 0x6000) => true,
        ([0, 2, 0xA1, bank, 0, 0x40, 0x2F], Some([0, 0, 0, 0, 0]), 1024) => bank < 32,
        _ => false,
    }
}

pub(crate) fn everest(session: &mut Session, what: u8) -> Result<Vec<u8>, String> {
    session.ata(Ata { registers: [what, 1, 0, 0, 0, 0, 0xFE], upper: None, dma: false, data: Data::In(512) }).map(|reply| reply.data)
}

/// Pages of a log. `number` says which bank.
fn log(session: &mut Session, address: u8, number: u8, sectors: u8) -> Result<Vec<u8>, String> {
    let data = Data::In(usize::from(sectors) * 512);
    session.ata(Ata { registers: [0, sectors, address, number, 0, 0x40, 0x2F], upper: Some([0; 5]), dma: false, data }).map(|reply| reply.data)
}

/// The BF3 flash type stands from word 129 of the drive's own description.
pub(crate) fn bf3(identify: &[u8]) -> Option<String> {
    let swapped: Vec<u8> = identify.get(258..320)?.chunks_exact(2).flat_map(|pair| [pair[1], pair[0]]).collect();
    swapped[..4].iter().any(|byte| *byte != 0).then(|| text(&swapped))
}

fn read(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    let flash = bf3(&session.drive.identify);
    let answer = everest(session, 0x04);
    let code = session.kept(&mut found, "Everest code", answer).filter(|page| page[0] != 0xCF && page[1] != 0).map(|page| text(&page));
    if session.lost().is_some() {
        return Ok(found);
    }
    found.fact("BF3 flash type", flash.as_deref().unwrap_or("not found"));
    found.fact("Everest identify code", code.as_deref().unwrap_or("not found"));
    if flash.is_none() && code.is_none() {
        found.notes.push("SSID stops here. For such a drive VLO's tool goes on with a command that loads firmware into the drive, and this read does not send it.".to_string());
        return Ok(found);
    }
    let kind = flash.as_deref().unwrap_or_default();
    let blocks = if kind.contains("DDK") { 0x428 } else if kind.contains("DDJ") { 0x420 } else { 0x800 };
    erase_counts(session, &mut found, blocks, 32);
    let banks = bad_block_counts(session, &mut found);
    if flash.is_some() {
        bad_block_list(session, &mut found, banks);
    }
    if code.is_some() {
        health(session, &mut found);
    }
    Ok(found)
}

/// One log for each bank, up to the first bank without the mark that starts its counts.
pub(crate) fn erase_counts(session: &mut Session, found: &mut Found, blocks: usize, banks: u8) {
    let mut rows = Vec::new();
    for bank in 0..banks.min(32) {
        let answer = log(session, 0xA2, bank, 0x21);
        let Some(page) = session.kept(found, &format!("Erase counts, bank {bank}"), answer) else { break };
        let Some(start) = (0..=32).find(|at| u32_at(&page, at * 4) == 0xAA55_AA55) else {
            found.notes.push(format!("Bank {bank} holds no erase counts, so SSID asked for no further bank."));
            break;
        };
        let counts: Vec<u32> = (start + 1..start + blocks).map(|at| u32_at(&page, at * 4)).collect();
        if counts.iter().any(|count| count & 0x07FF_0000 != 0) {
            found.notes.push(format!("Bank {bank} holds erase counts that cannot be right, so SSID asked for no further bank."));
            break;
        }
        let counts: Vec<u32> = counts.iter().map(|count| count & 0x07FF_FFFF).collect();
        let sum = counts.iter().fold(0u32, |sum, count| sum.wrapping_add(*count));
        let least = counts.iter().copied().filter(|count| *count != 0).min().map_or("none".to_string(), |count| count.to_string());
        let most = counts.iter().copied().max().unwrap_or(0);
        rows.push([u32::from(bank), start as u32, sum / blocks as u32].iter().map(u32::to_string).chain([least, most.to_string(), sum.to_string()]).collect());
    }
    found.table("Erase counts of each bank", &["Bank", "Start", "Average", "Least", "Most", "Sum"], rows);
}

/// Returns how many banks have counts here, or 0 when that is not known.
pub(crate) fn bad_block_counts(session: &mut Session, found: &mut Found) -> u8 {
    let answer = log(session, 0xA0, 0, 1);
    let Some(page) = session.kept(found, "Bad block counts", answer) else { return 0 };
    let (mut rows, mut kinds, mut bits, mut banks) = (Vec::new(), [0u16; 4], [0u32; 2], 0u8);
    for (slot, entry) in page.chunks_exact(16).enumerate() {
        if entry.iter().all(|byte| *byte == 0) {
            continue;
        }
        let four: [u16; 4] = std::array::from_fn(|at| u16_at(entry, at * 2));
        let two = [u32_at(entry, 8), u32_at(entry, 12)];
        kinds.iter_mut().zip(four).for_each(|(sum, value)| *sum = sum.wrapping_add(value));
        bits.iter_mut().zip(two).for_each(|(sum, value)| *sum = sum.wrapping_add(value));
        rows.push(std::iter::once(slot.to_string()).chain(four.map(|value| value.to_string())).chain(two.map(|value| value.to_string())).collect::<Vec<_>>());
        banks = slot as u8 + 1;
    }
    rows.push(std::iter::once("All".to_string()).chain(kinds.map(|value| value.to_string())).chain(bits.map(|value| value.to_string())).collect());
    found.table("Bad blocks of each bank", &["Bank", "When new", "Failed programs", "Failed erases", "Failed reads", "Error bits", "Error sectors"], rows);
    found.fact("Bad blocks of all kinds", kinds.iter().map(|value| u32::from(*value)).sum::<u32>());
    found.fact("Banks with bad block counts", banks);
    banks
}

pub(crate) fn bad_block_list(session: &mut Session, found: &mut Found, banks: u8) {
    for (start, wanted) in [(0x00, true), (0x10, banks > 0x10)] {
        if !wanted {
            continue;
        }
        let answer = log(session, 0xA1, start, 0x30);
        let refused = answer.is_err();
        session.kept(found, &format!("Bad block list from bank {start}"), answer);
        if refused {
            return;
        }
    }
    let mut rows = Vec::new();
    for bank in 0..if banks == 0 { 32 } else { banks.min(32) } {
        let answer = log(session, 0xA1, bank, 2);
        let Some(page) = session.kept(found, &format!("Bad block list, bank {bank}"), answer) else { break };
        if u32_at(&page, 0) != 0x3FC7_2B8A {
            break;
        }
        let count = u16_at(&page, 0x0C);
        let sums: Vec<String> = (0..4).map(|at| u16_at(&page, 0x0E + at * 2).to_string()).collect();
        let list: String = page[0x18..].chunks_exact(4).take(usize::from(count)).map(|entry| {
            let kind = match entry[2] {
                1 => "I ".to_string(),
                2 => "P ".to_string(),
                3 => "E ".to_string(),
                4 => "R ".to_string(),
                other @ 5..=9 => format!("{other} "),
                _ => String::new(),
            };
            format!("{}:{kind}", u16_at(entry, 0))
        }).collect();
        rows.push(vec![bank.to_string(), count.to_string(), sums.join("+"), list.trim_end().to_string()]);
    }
    found.table("Bad block list", &["Bank", "Bad blocks", "New + programs + erases + reads", "Block and kind"], rows);
}

fn health(session: &mut Session, found: &mut Found) {
    let answer = everest(session, 0x02);
    let Some(page) = session.kept(found, "Maker's extra health values", answer) else { return };
    let sum: u32 = page.iter().map(|byte| u32::from(*byte)).sum();
    if sum == 0 || sum & 0xFF != 0 {
        found.notes.push("The checksum of the maker's extra health values is wrong, so they are not shown.".to_string());
        return;
    }
    let rows = page[2..2 + 30 * 12].chunks_exact(12).take_while(|entry| entry[0] != 0).map(|entry| {
        let raw = entry[5..11].iter().rev().fold(0u64, |raw, byte| raw << 8 | u64::from(*byte));
        vec![entry[0].to_string(), name(entry[0]).to_string(), entry[3].to_string(), entry[4].to_string(), raw.to_string()]
    }).collect();
    found.table("Maker's extra health values", &["ID", "Name", "Value", "Worst", "Raw"], rows);
}

fn name(id: u8) -> &'static str {
    match id {
        1 => "Raw Read Error Rate",
        9 => "Power On Hours",
        12 => "Power Cycle Count",
        184 => "Init Bad Block Count",
        195 => "Program Failure Block Count",
        196 => "Erase Failure Block Count",
        197 => "Read Failure Block Count",
        198 => "Total count of read sectors",
        199 => "Total count of write sectors",
        200 => "Total count of read commands",
        201 => "Total count of write commands",
        202 => "Total count of error bits from Flash",
        203 => "Total count of read sectors with correctable bit errors",
        204 => "Bad Block Full Flag",
        205 => "Max PE Count Spec",
        206 => "Erase Count Min",
        207 => "Erase Count Max",
        208 => "Erase Count Average",
        233 => "Remaining Life",
        _ => "Unknown",
    }
}
