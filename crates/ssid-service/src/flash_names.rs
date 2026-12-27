//! Names a flash from its layout, for pages that carry no flash ID. Every row is a layout that a flash ID
//! reader reported together with the full ID of the flash.

const PAGE_BYTES: u64 = 16_384;

struct Layout {
    maker: u8,
    bits_per_cell: u32,
    pages_per_block: u16,
    name: &'static str,
    /// Set where another generation could share the page count with a different die size.
    only_die_gbit: Option<u64>,
}

const fn row(maker: u8, bits_per_cell: u32, pages_per_block: u16, name: &'static str) -> Layout {
    Layout { maker, bits_per_cell, pages_per_block, name, only_die_gbit: None }
}

const LAYOUTS: &[Layout] = &[
    row(0x98, 3, 768, "BiCS3, 64 layers"),
    row(0x98, 3, 1152, "BiCS4, 96 layers"),
    row(0x98, 3, 1344, "BiCS5, 112 layers"),
    row(0x98, 3, 2430, "BiCS6, 162 layers"),
    Layout { only_die_gbit: Some(256), ..row(0x2C, 3, 2304, "B16A, 64 layers") },
    row(0x2C, 3, 2112, "B47R, 176 layers"),
    row(0x2C, 3, 2784, "B58R, 232 layers"),
    row(0x2C, 3, 3456, "B27B, 96 layers"),
    row(0x2C, 3, 5184, "B27A, 96 layers"),
    row(0x2C, 4, 4608, "N28A, 96 layers"),
    row(0xAD, 3, 4224, "V7, 176 layers"),
];

/// The die size in Gbit. A die holds its rated size plus spare blocks, so the blocks and pages come to a
/// little over it, never to a quarter more.
fn die_gbit(blocks_per_die: u32, pages_per_block: u16) -> Option<u64> {
    let bytes = u64::from(blocks_per_die) * u64::from(pages_per_block) * PAGE_BYTES;
    [256, 512, 1024, 2048].into_iter().find(|gbit| {
        let rated = gbit << 27;
        rated <= bytes && bytes * 4 <= rated * 5
    })
}

/// The generation, with the die size when the block and die counts give one. None for a layout not in the list.
pub(crate) fn family(maker: u8, bits_per_cell: u32, dies_per_ce: Option<u32>, blocks_per_ce: Option<u16>, pages: Option<u16>) -> Option<String> {
    let pages = pages?;
    let layout = LAYOUTS.iter().find(|row| row.maker == maker && row.bits_per_cell == bits_per_cell && row.pages_per_block == pages)?;
    let die = dies_per_ce
        .zip(blocks_per_ce.map(u32::from))
        .filter(|(dies, blocks)| *dies > 0 && blocks % dies == 0)
        .and_then(|(dies, blocks)| die_gbit(blocks / dies, pages));
    if layout.only_die_gbit.is_some_and(|only| die != Some(only)) {
        return None;
    }
    Some(match die {
        Some(gbit) if gbit >= 1024 => format!("{}, {} Tb dies", layout.name, gbit / 1024),
        Some(gbit) => format!("{}, {gbit} Gb dies", layout.name),
        None => layout.name.to_string(),
    })
}

fn grouped(value: u16) -> String {
    let text = value.to_string();
    match text.len() {
        4.. => format!("{},{}", &text[..text.len() - 3], &text[text.len() - 3..]),
        _ => text,
    }
}

/// What to say instead of a name: what was read, and why no generation follows from it.
pub(crate) fn unnamed(maker: &str, cell_type: &str, blocks_per_ce: Option<u16>, pages: Option<u16>) -> String {
    let maker = maker.split(" / ").next().unwrap_or(maker);
    let mut read = vec![format!("{maker} {cell_type}")];
    read.extend(blocks_per_ce.map(|blocks| format!("{} blocks", grouped(blocks))));
    read.extend(pages.map(|pages| format!("{} pages", grouped(pages))));
    format!("{}: generation not in our list yet", read.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_named_from_its_layout() {
        // Each from a reader's report, but for the 3,324 blocks, whose die size is worked out. Maker, bits per cell, dies per chip enable, blocks per chip enable, pages per block, name.
        for (maker, bits, dies, blocks, pages, name) in [
            (0x98, 3, 1, 2956, 768, "BiCS3, 64 layers, 256 Gb dies"),
            (0x98, 3, 1, 5916, 768, "BiCS3, 64 layers, 512 Gb dies"),
            (0x98, 3, 1, 1980, 1152, "BiCS4, 96 layers, 256 Gb dies"),
            (0x98, 3, 1, 3916, 1152, "BiCS4, 96 layers, 512 Gb dies"),
            (0x98, 3, 2, 7832, 1152, "BiCS4, 96 layers, 512 Gb dies"),
            (0x98, 3, 1, 3324, 1344, "BiCS5, 112 layers, 512 Gb dies"),
            (0x98, 3, 2, 12888, 1344, "BiCS5, 112 layers, 1 Tb dies"),
            (0x98, 3, 2, 7320, 2430, "BiCS6, 162 layers, 1 Tb dies"),
            (0x2C, 3, 1, 1008, 2304, "B16A, 64 layers, 256 Gb dies"),
            (0x2C, 3, 1, 2208, 2112, "B47R, 176 layers, 512 Gb dies"),
            (0x2C, 3, 2, 4448, 2112, "B47R, 176 layers, 512 Gb dies"),
            (0x2C, 3, 1, 3402, 2784, "B58R, 232 layers, 1 Tb dies"),
            (0x2C, 3, 1, 1352, 3456, "B27B, 96 layers, 512 Gb dies"),
            (0x2C, 3, 1, 944, 5184, "B27A, 96 layers, 512 Gb dies"),
            (0x2C, 4, 1, 1968, 4608, "N28A, 96 layers, 1 Tb dies"),
            (0x2C, 4, 2, 3936, 4608, "N28A, 96 layers, 1 Tb dies"),
            (0xAD, 3, 1, 1084, 4224, "V7, 176 layers, 512 Gb dies"),
        ] {
            assert_eq!(family(maker, bits, Some(dies), Some(blocks), Some(pages)).as_deref(), Some(name), "{maker:X} {pages}");
        }
    }

    #[test]
    fn missing_counts_leave_the_die_size_open_and_unlisted_layouts_unnamed() {
        assert_eq!(family(0x98, 3, None, None, Some(1344)).as_deref(), Some("BiCS5, 112 layers"));
        assert_eq!(family(0x98, 3, Some(2), Some(3), Some(1344)).as_deref(), Some("BiCS5, 112 layers"));
        assert_eq!(family(0x2C, 3, Some(1), Some(2000), Some(2304)), None);
        assert_eq!(family(0x2C, 4, Some(1), Some(2208), Some(2112)), None);
        assert_eq!(family(0x98, 3, Some(1), Some(2000), Some(999)), None);
        assert_eq!(family(0x98, 3, Some(1), Some(2000), None), None);
        assert_eq!(unnamed("Kioxia / Toshiba", "TLC", Some(3324), Some(1344)), "Kioxia TLC, 3,324 blocks, 1,344 pages: generation not in our list yet");
        assert_eq!(unnamed("Micron", "QLC", None, None), "Micron QLC: generation not in our list yet");
    }
}
