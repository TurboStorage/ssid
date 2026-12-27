//! The settings block of a SandForce drive saved to a file, which VLO calls the CDU: 2048 bytes (4 sectors) or 3584 bytes
//! (7 sectors, SF-2000). It is the block the SandForce read takes from a drive, so the meaning of its bytes is shared with it.
use crate::sandforce::{shown, smart_attributes, SETTINGS};
use crate::{text, u32_at, Found};

const SHORT: usize = 0x800;
const LONG: usize = 0xE00;

pub fn read(bytes: &[u8]) -> Option<Found> {
    // Nothing marks the block itself. It is known by its length and the five digits of the drive's signature.
    if !matches!(bytes.len(), SHORT | LONG) || !bytes[0x610..0x615].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut found = Found::default();
    found.fact("Kind of file", "SandForce settings block (CDU)");
    found.fact("Length", format!("{} bytes", bytes.len()));
    found.fact("Signature number", text(&bytes[0x610..0x615]));
    let version = bytes[0x68E] & 0x0F;
    let rows = SETTINGS
        .iter()
        .filter(|setting| !matches!(setting.group, "General" | "Low Level Format Settings"))
        // The first power management version has no lines of its own here.
        .filter(|setting| setting.version.is_none_or(|wanted| wanted == version && wanted != 0))
        .filter(|setting| setting.at < bytes.len())
        .map(|setting| {
            let raw = (u32_at(bytes, setting.at) >> setting.shift) & (u32::MAX >> (32 - setting.width));
            let mut value = shown(setting, raw);
            if setting.name == "Power Management Version" && raw == 0 {
                value = "0 (Disable)".to_string();
            }
            // The temperatures that stand behind "Default" are not part of the file.
            if let Some(at) = value.find(" (Default - ") {
                value.truncate(at);
            }
            vec![setting.group.to_string(), setting.name.to_string(), value]
        })
        .collect();
    found.table("Settings", &["Group", "Setting", "Value"], rows);
    let sizes = ["512B Sectors", "512B Plus DIFF Sectors", "520B Sectors", "524B", "528B", "4096 Sectors", "4096 Plus DIFF Sectors"];
    let counts = sizes.iter().enumerate().map(|(entry, size)| vec![size.to_string(), u32_at(bytes, 0x6B4 + 8 * entry).to_string()]).collect();
    found.table("Most sectors the drive can be formatted to", &["Kind", "Max LBA count"], counts);
    smart_attributes(&mut found, bytes);
    if bytes.len() == SHORT {
        found.notes.push("A block of 2048 bytes ends before the settings for the host protected area and the end of life, so they are not shown. The other settings are read as an SF-2000 lays them out.".to_string());
    }
    Some(found)
}
