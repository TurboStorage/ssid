//! A file that holds firmware of Phison controllers: an image on its own, or an update program with many of them. Each image
//! starts with a header of 512 bytes that begins with "PS" and ends with "U" and AAh.
use crate::{text, u16_at, u32_at, Found};

const HEADER: usize = 512;
/// A file can name any number of images. Only this many are listed.
const SHOWN: usize = 64;
/// The entries of a list of parts that fit in the header behind its first 128 bytes.
const PARTS: usize = (HEADER - 0x80) / 32;

/// Whether a header starts here: its two marks, a controller number of Phison's kind, and a date and time written in digits.
fn is_header(bytes: &[u8]) -> bool {
    bytes.len() >= HEADER
        && bytes.starts_with(b"PS")
        && bytes[0x1FE] == b'U'
        && bytes[0x1FF] == 0xAA
        && (2000..=9999).contains(&be16(bytes, 2))
        && bytes[0x1F7..0x1FE].iter().all(|byte| byte >> 4 <= 9 && byte & 0xF <= 9)
}

fn be16(bytes: &[u8], at: usize) -> u16 {
    u16_at(bytes, at).swap_bytes()
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32_at(bytes, at).swap_bytes()
}

/// The characters as they are written, with a space for each byte that is none.
fn letters(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| if (0x20..0x7F).contains(byte) { char::from(*byte) } else { ' ' }).collect()
}

struct Image<'a> {
    offset: usize,
    header: &'a [u8],
}

impl Image<'_> {
    fn byte(&self, at: usize) -> u8 {
        self.header[at]
    }
    fn controller(&self) -> String {
        format!("PS{:04}", be16(self.header, 2))
    }
    fn version(&self) -> String {
        let h = self.header;
        let parts = [h[0x15], h[0x16], b'F', h[4], h[5], h[6], h[0x14], h[0x1C]];
        letters(&parts).trim().to_string()
    }
    fn date(&self) -> String {
        let h = self.header;
        format!("{:02x}{:02x}-{:02x}-{:02x} {:02x}:{:02x}:{:02x}", h[0x1F7], h[0x1F8], h[0x1F9], h[0x1FA], h[0x1FB], h[0x1FC], h[0x1FD])
    }
    fn boot(&self) -> u32 {
        be32(self.header, 7)
    }
    fn main(&self) -> u32 {
        be32(self.header, 0xE)
    }
    /// Where the main part starts, when the header says it. CDCDCDh stands for nothing.
    fn main_start(&self) -> u32 {
        match be32(self.header, 0x20) & 0xFF_FFFF {
            0xCD_CDCD => 0,
            start => start,
        }
    }
    fn full(&self) -> u32 {
        be32(self.header, 0x79)
    }
    /// The length of the whole image: what the header says, or what its parts add up to.
    fn size(&self) -> u64 {
        let (full, start) = (u64::from(self.full()), u64::from(self.main_start()));
        match (start, full) {
            (0, 0) => u64::from(self.boot()) + u64::from(self.main()) + HEADER as u64,
            (0, full) => full,
            (start, full) => full.max(start + u64::from(self.main())),
        }
    }
}

fn number(value: impl Into<u64>) -> String {
    let value = value.into();
    format!("{value} (0x{value:X})")
}

pub fn read(bytes: &[u8]) -> Option<Found> {
    let mut images = Vec::new();
    let (mut count, mut at) = (0usize, 0usize);
    while at + HEADER <= bytes.len() {
        if is_header(&bytes[at..]) {
            count += 1;
            if images.len() < SHOWN {
                images.push(Image { offset: at, header: &bytes[at..at + HEADER] });
            }
            at += HEADER;
        } else {
            at += 1;
        }
    }
    let first = images.first()?;
    let mut found = Found::default();
    if count == 1 {
        found.controller = Some(format!("Phison {}", first.controller()));
        found.firmware = Some(first.version());
    }
    found.fact("Kind of file", "Phison firmware");
    found.fact("Firmware images", count);
    if count > SHOWN {
        found.notes.push(format!("The file holds {count} images. The first {SHOWN} are listed."));
    }
    let rows = images
        .iter()
        .enumerate()
        .map(|(index, image)| vec![index.to_string(), format!("0x{:X}", image.offset), image.controller(), image.version(), image.date(), number(image.size())])
        .collect();
    found.table("Firmware images", &["Image", "Place in the file", "Controller", "Version", "Date", "Size"], rows);
    let (mut details, mut parts) = (Vec::new(), Vec::new());
    for (index, image) in images.iter().enumerate() {
        describe_image(index, image, &mut details, &mut parts);
    }
    found.table("Image details", &["Image", "Field", "Value"], details);
    found.table("Parts of the firmware", &["Image", "Entry", "Version", "Sub version", "Type", "Priority", "Offset", "Size", "CRC", "AES number"], parts);
    Some(found)
}

fn describe_image(index: usize, image: &Image, details: &mut Vec<Vec<String>>, parts: &mut Vec<Vec<String>>) {
    let h = image.header;
    let mut add = |name: &str, value: String| details.push(vec![index.to_string(), name.to_string(), value]);
    add("Boot part size", number(image.boot()));
    add("Boot part check sum (CRC16)", format!("{:02X}{:02X}", h[0xB], h[0xC]));
    if image.main_start() != 0 {
        add("Main part start", number(image.main_start()));
    }
    add("Main part size", number(image.main()));
    add("Main part check sum (CRC16)", format!("{:02X}{:02X}", h[0x12], h[0x13]));
    let full = image.full();
    let joined = u64::from(image.main_start()) + u64::from(image.main());
    match (image.main_start(), full) {
        (0, 0) => add("Full size, from the parts and the header", number(u64::from(image.boot()) + u64::from(image.main()) + HEADER as u64)),
        (0, full) => add("Full size", number(full)),
        (_, full) => {
            add("Full size", number(full));
            add("Full size, to the end of the main part", number(joined));
        }
    }
    // The rest is only laid out this way in a header whose image is longer than 1536 bytes.
    if full <= 0x600 {
        return;
    }
    match be16(h, 2) {
        // PS5008
        5008 => {
            for (name, at) in [("use_infoblock", 0x0D), ("have_packetage_infoblock", 0x17), ("rsa_enable", 0x1F), ("have_expansion_rom", 0x19), ("infoblock_need_crc", 0x18), ("have_andes_fpu", 0x1A), ("have_boot_loader_icmm0_exp", 0x1B)] {
                add(name, image.byte(at).to_string());
            }
        }
        5007 => e7_layout(image, &mut add),
        3112 | 5012 | 5016 | 5018 | 5026 => {
            let count = image.byte(0x7F);
            add("project_binary_count", count.to_string());
            for entry in 0..usize::from(count).min(PARTS) {
                let at = 0x80 + 32 * entry;
                let part = &h[at..at + 32];
                parts.push(vec![index.to_string(), entry.to_string(), text(&part[..8]), text(&part[8..12]), format!("{:02X}", part[0x10]), format!("{:02X}", part[0x11]),
                    format!("{:04X}", u32_at(part, 0x14)), format!("{:04X}", u16_at(part, 0x12)), format!("{:08X}", u32_at(part, 0x18)), part[0x1C].to_string()]);
            }
            if usize::from(count) > PARTS {
                add("Parts listed", format!("{PARTS} of {count}, as many as the header holds"));
            }
            add("ap_version", format!("{} {}", image.byte(0x1EA), image.byte(0x1EB)));
            for (name, at) in [("infoblock_version", 0x0D), ("have_infoblock", 0x17), ("special_test", 0x25), ("restote_rut_block", 0x5F), ("auto_preformat", 0x60)] {
                add(name, image.byte(at).to_string());
            }
        }
        3113 | 3117 | 5013 | 5017 | 5019 | 5021 => {
            if u32_at(h, 0x60) != 0 {
                add("FW type", h[0x60..0x64].iter().filter(|byte| (0x20..0x7F).contains(*byte)).map(|byte| char::from(*byte)).collect());
            }
            for entry in 0..4 {
                let at = 0x80 + 32 * entry;
                let part = &h[at..at + 32];
                if part[0] == 0 {
                    break;
                }
                parts.push(vec![index.to_string(), entry.to_string(), text(&part[..8]), text(&part[8..12]), format!("{:02X}", part[0x10]), String::new(),
                    format!("{:04X}", be16(part, 0x16)), format!("{:04X}", be16(part, 0x12)), String::new(), String::new()]);
            }
        }
        _ => {}
    }
}

/// What the header of a PS5007 image says about its parts.
fn e7_layout(image: &Image, add: &mut impl FnMut(&str, String)) {
    let h = image.header;
    let [burner, firmware, total] = [image.boot(), image.main(), image.full()].map(u64::from);
    let (second_burner, second_firmware) = (u64::from(be32(h, 0x7D)), u64::from(be32(h, 0x83)));
    let all = second_burner + second_firmware + burner + firmware;
    for (name, value) in [("burner_bin_size", burner), ("fw_bin_size", firmware), ("total_size", total), ("boot2_burner_bin_size", second_burner), ("boot2_fw_bin_size", second_firmware), ("all4_size", all)] {
        add(name, value.to_string());
    }
    add("total_size-all4_size", (i128::from(total) - i128::from(all)).to_string());
    let start = HEADER as u64;
    for (name, value) in [("boot2_burner_offset", start), ("boot2_offset", start + second_burner), ("burner_offset", start + second_burner + second_firmware),
        ("fw_offset", start + second_burner + second_firmware + burner), ("infoblock_offset", start + all)] {
        add(name, format!("{value:08X}"));
    }
    for (name, at) in [("all_bin_crc", 0xA0), ("boot2_burner_crc", 0xA4), ("boot2_crc", 0xA8), ("burner_crc", 0xAC), ("fw_crc", 0xB0), ("infoblock_crc", 0xB4)] {
        add(name, format!("{:08X}", u32_at(h, at)));
    }
    for (name, at) in [("boot2_burner_size", 0xB8), ("boot2_size", 0xBA), ("burner_size", 0xBC), ("fw_size", 0xBE), ("infoblock_size", 0xC0), ("boot2_burner_offset (short)", 0xC2),
        ("boot2_offset (short)", 0xC4), ("burner_offset (short)", 0xC6), ("fw_offset (short)", 0xC8), ("infoblock_offset (short)", 0xCA)] {
        add(name, be16(h, at).to_string());
    }
    for (name, at) in [("have_packetage_infoblock", 0x17), ("infoblock_check_crc", 0x18), ("scramble_enable_bit", 0xCC), ("crc_check_enable_bit", 0xCD), ("dlmc_settings", 0xCE)] {
        add(name, image.byte(at).to_string());
    }
}
