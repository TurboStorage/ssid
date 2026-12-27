//! Decodes what was read from a drive, or saved by a VLO tool, into the records the app shows.
//! Nothing here opens a device, starts a program or uses the network.

mod nvme_detail;
mod flash_ids;
mod flash_names;
use maker_reads::evidence::Level;
mod vlo_files;

use serde_json::{json, Value};

fn err(message: impl Into<String>) -> Value {
    json!({"ok": false, "error": message.into()})
}

fn disk_string(disk: &Value, key: &str) -> Option<String> {
    disk.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}
fn parse_pci_id(raw: &str) -> Option<(String, String)> {
    let mut parts = raw.trim().split(':');
    let vid = parts.next()?;
    let did = parts.next()?;
    if parts.next().is_some() || vid.len() != 4 || did.len() != 4 {
        return None;
    }
    if !vid.chars().all(|c| c.is_ascii_hexdigit()) || !did.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some((vid.to_ascii_uppercase(), did.to_ascii_uppercase()))
}
fn exact_controller(vid: &str, did: &str) -> Option<&'static str> {
    match (vid, did) {
        ("1987", "5012") => Some("Phison PS5012-E12"),
        ("1987", "5016") => Some("Phison PS5016-E16"),
        ("1987", "5018") => Some("Phison PS5018-E18"),
        ("1987", "5026") => Some("Phison PS5026-E26"),
        ("1987", "5027") => Some("Phison PS5027-E27T"),
        ("1B4B", "1092") => Some("Marvell 88SS1092"),
        ("144D", "A80A") => Some("Samsung Elpis"),
        ("1C44", "1100") => Some("Phison PS5012-E12S (Enmotus FuzeDrive)"),
        _ => None,
    }
}
/// Whose number the first half of a PCI number is. A brand can put its own there.
pub fn controller_maker(pci: (u16, u16)) -> Option<&'static str> {
    vendor_hint(&format!("{:04X}", pci.0))
}
fn vendor_hint(vid: &str) -> Option<&'static str> {
    Some(match vid {
        "1987" => "Phison",
        "126F" => "Silicon Motion",
        "1E4B" => "Maxio",
        "1DBE" => "InnoGrit",
        "10EC" => "Realtek",
        "144D" => "Samsung",
        "15B7" => "Western Digital",
        "1344" => "Micron",
        "1E0F" => "Kioxia",
        "1C5C" => "SK hynix",
        "1B4B" => "Marvell",
        "8086" => "Intel",
        "14A4" => "Lite-On",
        "1C44" => "Enmotus",
        _ => return None,
    })
}
fn maker_hint(first_byte: u8) -> Option<&'static str> {
    Some(match first_byte {
        0x2C => "Micron",
        0x98 => "Kioxia / Toshiba",
        0xEC => "Samsung",
        0xAD => "SK hynix",
        0x45 => "SanDisk / WD",
        0x89 => "Intel",
        0x9B => "YMTC",
        0xB5 => "SpecTek",
        _ => return None,
    })
}
fn live_components(request: &Value) -> Value {
    let Some(disk) = request.get("disk") else {
        return err("components requires a disk object");
    };
    if !disk.is_object() || disk.as_object().is_none_or(|o| o.is_empty()) {
        return err("components disk must be a non-empty object");
    }
    let bus = disk_string(disk, "bus").unwrap_or_default();
    let pci_raw = disk_string(disk, "pciController");
    let mut controller: Option<String> = None;
    let mut pci_controller: Option<String> = None;
    if bus.eq_ignore_ascii_case("NVMe") {
        if let Some((vid, did)) = pci_raw.as_deref().and_then(parse_pci_id) {
            pci_controller = Some(format!("{vid}:{did}"));
            // Many brands build on the controller maker's own board, whose numbers name the chip.
            let board = disk_string(disk, "boardController").as_deref().and_then(parse_pci_id);
            controller = exact_controller(&vid, &did).or_else(|| board.and_then(|(vid, did)| exact_controller(&vid, &did))).map(str::to_string).or_else(|| {
                vendor_hint(&vid).map(|v| format!("{v} (vendor-only evidence from PCI vendor ID {vid})"))
            });
        } else if let Some(vid) = disk_string(disk, "controllerVendor") {
            // The storage driver hides the drive's PCI ID, but the drive names its own maker.
            controller = vendor_hint(&vid).map(|v| format!("{v} (vendor-only evidence from the drive's own vendor ID {vid})"));
        }
    }
    let mut limitations = vec![
        "NAND ID and DRAM are unavailable from the live Windows inventory; no vendor tool was launched.".to_string(),
    ];
    if controller.is_none() {
        limitations.push("Controller could not be identified from observed NVMe PCI data.".to_string());
    }
    json!({
        "ok": true,
        "source": "inventory",
        "controller": controller,
        "pciController": pci_controller,
        "firmware": disk_string(disk, "firmware"),
        "nand": [],
        "dram": [],
        "labels": [],
        "channels": null,
        "ces_per_channel": null,
        "dies_per_ce": null,
        "derived_die_count": null,
        "limitations": limitations,
    })
}
fn imported_components(request: &Value) -> Value {
    let Some(text) = request.get("text").and_then(Value::as_str) else {
        return err("components requires text as a string");
    };
    if text.is_empty() || text.len() > 1024 * 1024 {
        return err("components text must be non-empty and at most 1 MiB");
    }
    let report = ssid_vlo::parse("import", &[("import.txt".to_string(), text.as_bytes().to_vec())]);
    let mut nand = Vec::new();
    let mut dram = Vec::new();
    let mut labels = Vec::new();
    for obs in &report.observations {
        let rid = obs.rule_id.to_ascii_lowercase();
        let scope = obs.scope.to_ascii_lowercase();
        if rid.contains("defect") || scope.contains("defect") {
            continue;
        }
        if rid == "memory.dram" || scope == "memory.dram" {
            if !obs.original_value.trim().is_empty() {
                dram.push(obs.original_value.clone());
            }
            continue;
        }
        if rid == "nand.part_label" || scope == "nand.part_label" {
            if !obs.original_value.trim().is_empty() {
                labels.push(obs.original_value.clone());
            }
            continue;
        }
        if !(rid.starts_with("nand_id.") || scope.starts_with("nand_id.")) {
            continue;
        }
        let Some((line, _)) = obs.line_span else { continue };
        let cleaned: String = obs.original_value.chars().filter(|c| !c.is_whitespace()).collect();
        if cleaned.is_empty() || cleaned.len() % 2 != 0 || !cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let width = (cleaned.len() / 2) as u32;
        if !(6..=8).contains(&width) {
            continue;
        }
        let decoded: Option<Vec<u8>> = (0..cleaned.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&cleaned[i..i + 2], 16).ok())
            .collect();
        let Some(decoded) = decoded else { continue };
        if decoded.iter().all(|b| *b == 0) || decoded.iter().all(|b| *b == 0xFF) {
            continue;
        }
        nand.push(json!({
            "hex": cleaned.to_ascii_uppercase(),
            "width": width,
            "scope": obs.scope.clone(),
            "line": line,
            "maker": maker_hint(decoded[0]),
        }));
    }
    let has_evidence = report.controller.is_some()
        || report.controller_firmware.is_some()
        || report.channels.is_some()
        || report.ces_per_channel.is_some()
        || report.dies_per_ce.is_some()
        || report.derived_die_count.is_some()
        || !nand.is_empty()
        || !dram.is_empty()
        || !labels.is_empty();
    if !has_evidence {
        return err("unrecognizable imported report");
    }
    let mut limitations = report.limitations.clone();
    if nand.is_empty() {
        limitations.push("NAND ID not found in imported report.".to_string());
    }
    json!({
        "ok": true,
        "source": "import",
        "controller": report.controller,
        "pciController": null,
        "firmware": report.controller_firmware,
        "nand": nand,
        "dram": dram,
        "labels": labels,
        "channels": report.channels,
        "ces_per_channel": report.ces_per_channel,
        "dies_per_ce": report.dies_per_ce,
        "derived_die_count": report.derived_die_count,
        "limitations": limitations,
    })
}
/// Dies per chip enable from bits 0-1 of the third flash ID byte. None when banks disagree or the maker is not covered.
fn dies_from_ids(ids: &[[u8; 3]]) -> Option<u32> {
    let mut dies = ids.iter().map(|id| match id[0] {
        0x2C | 0x89 | 0x98 => Some(1u32 << (id[2] & 0b11)),
        _ => None,
    });
    let first = dies.next()??;
    dies.all(|d| d == Some(first)).then_some(first)
}

const EXPERIMENTAL: &str = "Experimental: SSID has had too little testing on this controller, so its values can still be wrong.";

/// The answer for a page that came back but fits no layout SSID knows.
fn unknown_page(controller: Option<String>, firmware: Option<String>) -> Value {
    json!({"ok": false, "unknownPage": true, "error": "SSID read the page but does not know this controller yet.", "controller": controller, "firmware": firmware})
}

fn page_text(page: &[u8], start: usize, end: usize) -> Option<String> {
    let value: String = page[start..end].iter().take_while(|b| b.is_ascii_graphic()).map(|b| *b as char).collect();
    (!value.is_empty()).then_some(value)
}

/// A controller name such as PS5026 or SM2263EN: the maker's letters, four digits, then letters or digits.
fn page_name(page: &[u8], start: usize, maker: &str) -> Option<String> {
    page_text(page, start, start + 8).filter(|name| {
        name.strip_prefix(maker).is_some_and(|rest| rest.len() >= 4 && rest[..4].bytes().all(|b| b.is_ascii_digit()) && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
    })
}

/// A Silicon Motion page that is not from the SM2262 family. Its flash IDs are shown when they all name one known
/// maker and their number is the channels times the chip enables. Nothing else on the page is read.
fn other_smi_page(bytes: &[u8]) -> Value {
    let (controller, firmware) = (page_name(bytes, 0x1F0, "SM"), page_text(bytes, 0x1F8, 0x200));
    let ids: Vec<(usize, &[u8])> = bytes[0x30..0x130].chunks_exact(8).enumerate().filter(|(_, id)| id.iter().any(|b| *b != 0) && id.iter().any(|b| *b != 0xFF)).collect();
    let (channels, ces) = (bytes[0x418].count_ones(), bytes[0x419].count_ones());
    let one_maker = ids.first().is_some_and(|(_, first)| maker_hint(first[0]).is_some() && ids.iter().all(|(_, id)| id[0] == first[0]));
    if controller.is_none() || !one_maker || (channels * ces) as usize != ids.len() {
        return unknown_page(controller, firmware);
    }
    let dies_per_ce = dies_from_ids(&ids.iter().map(|(_, id)| [id[0], id[1], id[2]]).collect::<Vec<_>>());
    json!({
        "ok": true,
        "experimental": true,
        "source": "page",
        "controller": controller,
        "firmware": firmware,
        "channels": channels,
        "ces_per_channel": ces,
        "dies_per_ce": dies_per_ce,
        "derived_die_count": dies_per_ce.map(|dies| dies * ids.len() as u32),
        "limitations": [EXPERIMENTAL],
        "settings": {},
        "nand": ids.iter().map(|(bank, id)| json!({
            "hex": id.iter().map(|b| format!("{b:02X}")).collect::<String>(), "width": 8, "bank": bank,
            "byteRange": [0x30 + bank * 8, 0x38 + bank * 8], "maker": maker_hint(id[0]),
        })).collect::<Vec<_>>(),
    })
}

/// The name of a flash ID, and whether nothing but VLO's program says so.
fn flash_name(hex: &str) -> Option<(String, bool)> {
    let byte = |at: usize| u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok();
    let flash = flash_ids::named(&(0..6).map(byte).collect::<Option<Vec<u8>>>()?)?;
    Some((flash.name, flash.level == Level::Code))
}

fn page_components(request: &Value) -> Value {
    let Some(page) = request.get("page").and_then(Value::as_array) else {
        return err("components page must be an array");
    };
    if page.len() != 2048 {
        return err("components page must contain exactly 2048 integers");
    }
    let mut bytes: Vec<u8> = Vec::with_capacity(2048);
    for value in page {
        let Some(byte) = value.as_u64().filter(|v| *v <= 255) else {
            return err("components page entries must be integers in 0..=255");
        };
        bytes.push(byte as u8);
    }
    let report = ssid_vlo::parse("page", &[("smi_page.bin".to_string(), bytes.clone())]);
    let Some(controller) = report.controller.clone() else {
        return other_smi_page(&bytes);
    };
    let mut nand = Vec::new();
    let mut ids = Vec::new();
    for obs in &report.observations {
        let rid = obs.rule_id.to_ascii_lowercase();
        let scope = obs.scope.to_ascii_lowercase();
        if rid != "nand_id.binary" && scope != "nand_id.binary" {
            continue;
        }
        let Some((start_raw, end_raw)) = obs.byte_range else {
            continue;
        };
        let start = start_raw as usize;
        let end = end_raw as usize;
        if start < 0x30 || end <= start || end > bytes.len() || end - start != 8 {
            continue;
        }
        ids.push([bytes[start], bytes[start + 1], bytes[start + 2]]);
        let hex: String = bytes[start..end].iter().map(|b| format!("{:02X}", b)).collect();
        nand.push(json!({
            "hex": hex,
            "width": 8,
            "bank": (start - 0x30) / 8,
            "byteRange": [start, end],
            "maker": maker_hint(bytes[start]),
        }));
    }
    let setting = |scope_name: &str| -> Value {
        report
            .observations
            .iter()
            .find(|obs| obs.scope.eq_ignore_ascii_case(scope_name))
            .map(|obs| Value::String(obs.original_value.clone()))
            .unwrap_or(Value::Null)
    };
    let settings = json!({
        "romVersion": setting("smi.rom_version"),
        "dramType": setting("smi.dram.type"),
        "dramVendor": setting("smi.dram.vendor"),
        "pagesPerBlock": le_u16(&bytes, 0x43A).filter(|pages| *pages > 0),
    });
    let mut limitations = report.limitations.clone();
    let dram_limitation = "The DRAM type and maker are settings reported by the controller.";
    if !limitations.iter().any(|l| l == dram_limitation) {
        limitations.push(dram_limitation.to_string());
    }
    // One generation is named only when every ID names the same one.
    let mut names = nand.iter().map(|row| row["hex"].as_str().and_then(flash_name));
    let family = names.next().flatten().filter(|(first, _)| names.all(|name| name.is_some_and(|(name, _)| name == *first)));
    let mut settings = settings;
    if let Some((family, _)) = family {
        settings["nandFamily"] = json!(family);
        // Banks of one name can come from different rules, so one unchecked rule marks the whole.
        if nand.iter().any(|row| row["hex"].as_str().and_then(flash_name).is_some_and(|(_, code_only)| code_only)) {
            settings["nandFamilyCodeOnly"] = json!(true);
        }
    }
    let dies_per_ce = dies_from_ids(&ids);
    if dies_per_ce.is_some() {
        limitations.push("Dies per chip enable come from the third flash ID byte.".to_string());
    }
    json!({
        "ok": true,
        "source": "page",
        "controller": controller,
        "firmware": report.controller_firmware,
        "channels": report.channels,
        "ces_per_channel": report.ces_per_channel,
        "dies_per_ce": dies_per_ce,
        "derived_die_count": dies_per_ce.map(|dies| dies * ids.len() as u32),
        "limitations": limitations,
        "settings": settings,
        "nand": nand,
    })
}
/// Decode the system information page of a PS5018 or PS5027. The chip enable count, its bit mask and
/// the channel layout must agree with each other before anything is shown.
fn do_ps_system(request: &Value) -> Value {
    let Some(page) = parse_byte_array(request, "page") else {
        return err("ps_system page must be an array of integers in 0..=255");
    };
    if page.len() != 4096 {
        return err("ps_system page must contain exactly 4096 integers");
    }
    let e18 = match &page[0x190..0x196] {
        b"PS5018" => true,
        b"PS5027" => false,
        _ => return other_ps_system(&page, request.get("driveFirmware").and_then(Value::as_str)),
    };
    let (chip_enables, channels, interleave) = (u32::from(page[0]), u32::from(page[1]), u32::from(page[2]));
    let word = |offset: usize| le_u16(&page, offset).filter(|value| *value > 0 && *value != 0xFFFF);
    let double = |offset: usize| u32::from_le_bytes([page[offset], page[offset + 1], page[offset + 2], page[offset + 3]]);
    let bits_per_cell = u32::from(page[if e18 { 0x08 } else { 0x06 }]);
    let mask = double(if e18 { 0x18 } else { 0x20 });
    if channels == 0 || channels * interleave != chip_enables || mask.count_ones() != chip_enables || !(1..=5).contains(&bits_per_cell) {
        return unknown_page(page_name(&page, 0x190, "PS"), page_text(&page, 0x19A, 0x1A2));
    }
    let text = |start: usize, end: usize| -> Option<String> {
        let value: String = page[start..end].iter().take_while(|b| b.is_ascii_graphic()).map(|b| *b as char).collect();
        (!value.is_empty()).then_some(value)
    };
    let cell_type = ["SLC", "MLC", "TLC", "QLC", "PLC"][bits_per_cell as usize - 1];
    let dies_per_ce = Some(u32::from(page[if e18 { 0x0F } else { 0x0E }])).filter(|dies| (1..=16).contains(dies));
    let planes = Some(page[0x0F]).filter(|planes| !e18 && (1..=8).contains(planes));
    // The PS5027 counts the pages of a block at 0x08 and the blocks of a chip enable at 0x0A.
    let (blocks, pages) = if e18 { (word(0x0C), word(0x0A)) } else { (word(0x0A), word(0x08)) };
    let family = flash_names::family(page[3], bits_per_cell, dies_per_ce, blocks, pages);
    let note = family.is_none().then(|| maker_hint(page[3]).map(|maker| flash_names::unnamed(maker, cell_type, blocks, pages))).flatten();
    let mut limitations = vec!["Values come from the controller's own information page. Clocks, flash speed and memory are settings, not measurements."];
    if !e18 {
        limitations.push("This controller has no DRAM and borrows memory from the computer.");
    }
    if family.is_some() {
        limitations.push("The flash family is named by comparing the maker, cell type and pages per block with drives whose flash ID is known. The die size is worked out from the block count. Neither is read from a flash ID.");
    }
    let dram_type = Some(page[0x45]).filter(|kind| e18 && (3..=5).contains(kind)).map(|kind| format!("DDR{kind}"));
    let mut read = json!({
        "ok": true,
        "source": "page",
        "controller": if e18 { "PS5018-E18" } else { "PS5027-E27T" },
        "firmware": text(0x19A, 0x1A2),
        "channels": channels,
        "ces_per_channel": interleave,
        "dies_per_ce": dies_per_ce,
        "derived_die_count": dies_per_ce.map(|dies| dies * chip_enables),
        "nand": [],
        "settings": {
            "layoutPage": true,
            "dramless": !e18,
            "cpuMHz": word(if e18 { 0x38 } else { 0x6A }),
            "flashMTs": word(if e18 { 0xB80 } else { 0x70 }),
            "nandMaker": maker_hint(page[3]),
            "nandFamily": family,
            "nandFamilyNote": note,
            "cellType": cell_type,
            "blocksPerCe": blocks,
            "pagesPerBlock": pages,
            "planesPerDie": planes,
            "cycleLimit": word(if e18 { 0x28C } else { 0x16 }),
            "dramType": dram_type,
            "dramSizeMB": Some(double(0x48)).filter(|size| e18 && (1..=65536).contains(size)),
            "dramMHz": word(0x40).filter(|_| e18),
            "hostMemoryMB": request.get("hostMemoryMB").and_then(Value::as_u64).filter(|_| !e18),
        },
        "limitations": limitations,
    });
    // The import of VLO's PS5027 erase counts takes its number of super blocks from the word at 0x08.
    if !e18 {
        read["settings"]["eraseTableBlocks"] = json!(word(0x08));
    }
    read
}

/// The flash ID from the ID page of a PS controller: eight bytes, the same for every chip enable. It is shown only when the page
/// has its known form and the ID agrees with what the information page of the same controller says about its flash.
fn do_ps_flash_id(request: &Value) -> Value {
    const FORM: &[u8] = &[0x49, 0x44, 0x01, 0x00];
    let unknown = || err("The answer does not have a form SSID knows, so no flash ID is shown.");
    let Some(page) = parse_byte_array(request, "page").filter(|page| page.len() == 4096 && page.starts_with(FORM)) else { return unknown() };
    let id = &page[0xEA0..0xEA8];
    if matches!(id[0], 0 | 0xFF) || id[1..6].iter().all(|byte| matches!(byte, 0 | 0xFF)) {
        return unknown();
    }
    // An ID of a maker SSID has no name for is still shown.
    let maker = maker_hint(id[0]);
    // The third byte holds the dies per chip enable in bits 0 and 1, and the bits per cell less one in bits 2 and 3.
    let dies = dies_from_ids(&[[id[0], id[1], id[2]]]);
    let cells = dies.map(|_| ["SLC", "MLC", "TLC", "QLC"][usize::from(id[2] >> 2 & 3)]);
    let same = |name: &str, value: Value| value.is_null() || request.get(name).is_none_or(|said| said.is_null() || *said == value);
    if request.get("nandMaker").unwrap_or(&Value::Null) != &json!(maker) || !same("diesPerCe", json!(dies)) || !same("cellType", json!(cells)) {
        return err("The answer does not agree with the controller's information page, so no flash ID is shown.");
    }
    let named = flash_ids::named(id);
    let mut told = json!({"ok": true, "hex": id.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(" "), "maker": maker.unwrap_or("maker not known"),
        "name": named.as_ref().map(|flash| &flash.name), "planesPerDie": named.as_ref().and_then(|flash| flash.planes_per_die)});
    if named.is_some_and(|flash| flash.level == Level::Code) {
        told["codeOnly"] = json!(true);
    }
    told
}

/// The page of another PS controller. Its chip enable mask tells which of the two known layouts it follows, if any,
/// and each value has to be a possible one. Blocks and pages are left out: the two layouts keep them in swapped
/// places, so a wrong pick would go unnoticed.
fn other_ps_system(page: &[u8], drive_firmware: Option<&str>) -> Value {
    let controller = page_name(page, 0x190, "PS");
    let firmware = page_text(page, 0x19A, 0x1A2).filter(|text| drive_firmware.is_some_and(|known| known.trim() == text));
    let (chip_enables, channels, interleave) = (u32::from(page[0]), u32::from(page[1]), u32::from(page[2]));
    let double = |offset: usize| u32::from_le_bytes([page[offset], page[offset + 1], page[offset + 2], page[offset + 3]]);
    let fits = |mask: usize| channels > 0 && channels * interleave == chip_enables && double(mask).count_ones() == chip_enables;
    let e18 = match (fits(0x18), fits(0x20)) {
        (true, false) => true,
        (false, true) => false,
        _ => return unknown_page(controller, firmware),
    };
    if controller.is_none() {
        return unknown_page(controller, firmware);
    }
    let between = |offset: usize, low: u16, high: u16| le_u16(page, offset).filter(|value| (low..=high).contains(value));
    let dies_per_ce = Some(u32::from(page[if e18 { 0x0F } else { 0x0E }])).filter(|dies| dies.is_power_of_two() && *dies <= 16);
    let cell_type = match page[if e18 { 0x08 } else { 0x06 }] { 1 => Some("SLC"), 2 => Some("MLC"), 3 => Some("TLC"), 4 => Some("QLC"), _ => None };
    let note = maker_hint(page[3]).zip(cell_type).map(|(maker, cells)| format!("{} {cells}: SSID does not read the block and page counts of this controller yet, so it names no generation", maker.split(" / ").next().unwrap_or(maker)));
    json!({
        "ok": true,
        "experimental": true,
        "source": "page",
        "controller": controller,
        "firmware": firmware,
        "channels": channels,
        "ces_per_channel": interleave,
        "dies_per_ce": dies_per_ce,
        "derived_die_count": dies_per_ce.map(|dies| dies * chip_enables),
        "nand": [],
        "settings": {
            "layoutPage": true,
            "cpuMHz": between(if e18 { 0x38 } else { 0x6A }, 200, 3000),
            "flashMTs": between(if e18 { 0xB80 } else { 0x70 }, 200, 4800),
            "nandMaker": maker_hint(page[3]),
            "cellType": cell_type,
            "nandFamilyNote": note,
            "planesPerDie": Some(page[0x0F]).filter(|planes| !e18 && matches!(planes, 1 | 2 | 4 | 6 | 8)),
            "cycleLimit": between(if e18 { 0x28C } else { 0x16 }, 100, 50_000),
            "dramType": Some(page[0x45]).filter(|kind| e18 && (3..=5).contains(kind)).map(|kind| format!("DDR{kind}")),
            "dramSizeMB": Some(double(0x48)).filter(|size| e18 && size.is_power_of_two() && (64..=16384).contains(size)),
            "dramMHz": between(0x40, 200, 4800).filter(|_| e18),
        },
        "limitations": [EXPERIMENTAL, "Blocks and pages are left out, because Phison controllers keep them in different places."],
    })
}

fn do_components(request: &Value) -> Value {
    let has_disk = request.get("disk").is_some();
    let has_text = request.get("text").is_some();
    let has_page = request.get("page").is_some();
    if has_disk as u8 + has_text as u8 + has_page as u8 != 1 {
        return err("components requires exactly one of disk, text or page");
    }
    if has_disk {
        if !request.get("disk").is_some_and(Value::is_object) {
            return err("components disk must be an object");
        }
        live_components(request)
    } else if has_text {
        if !request.get("text").is_some_and(Value::is_string) {
            return err("components text must be a string");
        }
        imported_components(request)
    } else {
        page_components(request)
    }
}

fn parse_byte_array(request: &Value, key: &str) -> Option<Vec<u8>> {
    let array = request.get(key)?.as_array()?;
    let mut bytes = Vec::with_capacity(array.len());
    for value in array {
        let byte = value.as_u64().filter(|v| *v <= 255)?;
        bytes.push(byte as u8);
    }
    Some(bytes)
}

fn le_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*bytes.get(offset)?, *bytes.get(offset + 1)?]))
}

fn le_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *bytes.get(offset)?,
        *bytes.get(offset + 1)?,
        *bytes.get(offset + 2)?,
        *bytes.get(offset + 3)?,
    ]))
}

fn group_stats(blocks: u64, min: Option<u32>, max: Option<u32>, sum: u64) -> Value {
    if blocks == 0 {
        return Value::Null;
    }
    json!({
        "blocks": blocks,
        "min": min.unwrap_or(0),
        "max": max.unwrap_or(0),
        "average": sum / blocks,
    })
}

fn do_smi_wear(request: &Value) -> Value {
    let Some(page) = parse_byte_array(request, "page") else {
        return err("smi_wear page must be an array of integers in 0..=255");
    };
    if page.len() != 2048 {
        return err("smi_wear page must contain exactly 2048 integers");
    }
    let Some(erase) = parse_byte_array(request, "erase") else {
        return err("smi_wear erase must be an array of integers in 0..=255");
    };
    if erase.len() != 4096 {
        return err("smi_wear erase must contain exactly 4096 integers");
    }
    let Some(types) = parse_byte_array(request, "types") else {
        return err("smi_wear types must be an array of integers in 0..=255");
    };
    if !(1024..=32768).contains(&types.len()) {
        return err("smi_wear types must contain between 1024 and 32768 integers");
    }
    let report = ssid_vlo::parse("page", &[("smi_page.bin".to_string(), page.clone())]);
    let Some(controller) = report.controller.as_deref() else {
        return err("unrecognized SMI page");
    };
    if !controller.starts_with("SM2262") {
        return err("unrecognized SMI page");
    }
    let Some(total_blocks) = le_u16(&page, 0x440) else {
        return err("invalid SMI block count");
    };
    if total_blocks == 0 || total_blocks > 1024 {
        return err("invalid SMI block count");
    }
    let mut bad_blocks: u64 = 0;
    let mut system_blocks: u64 = 0;
    let mut unknown_blocks: u64 = 0;
    let mut tlc_blocks: u64 = 0;
    let mut tlc_min: Option<u32> = None;
    let mut tlc_max: Option<u32> = None;
    let mut tlc_sum: u64 = 0;
    let mut slc_blocks: u64 = 0;
    let mut slc_min: Option<u32> = None;
    let mut slc_max: Option<u32> = None;
    let mut slc_sum: u64 = 0;
    let mut type_counts: std::collections::BTreeMap<u8, u64> = std::collections::BTreeMap::new();
    for i in 0..total_blocks as usize {
        let Some(erase_count) = le_u32(&erase, 4 * i) else {
            return err("smi_wear erase entry out of range");
        };
        let Some(&block_type) = types.get(i) else {
            return err("smi_wear types entry out of range");
        };
        let is_bad_type = block_type == 0x7F;
        let is_bad_erase = erase_count == 0xFFFFFFFF;
        if is_bad_type ^ is_bad_erase {
            return err("erase count and block type pages disagree");
        }
        if is_bad_type {
            bad_blocks += 1;
        }
        *type_counts.entry(block_type).or_insert(0) += 1;
        if block_type == 0x20 || block_type == 0x00 {
            tlc_blocks += 1;
            tlc_sum += erase_count as u64;
            tlc_min = Some(tlc_min.map_or(erase_count, |m: u32| m.min(erase_count)));
            tlc_max = Some(tlc_max.map_or(erase_count, |m: u32| m.max(erase_count)));
        } else if matches!(block_type, 0xA0 | 0x80 | 0x60 | 0x68 | 0x06 | 0x07 | 0x08) {
            slc_blocks += 1;
            slc_sum += erase_count as u64;
            slc_min = Some(slc_min.map_or(erase_count, |m: u32| m.min(erase_count)));
            slc_max = Some(slc_max.map_or(erase_count, |m: u32| m.max(erase_count)));
        } else if block_type == 0x01 {
            system_blocks += 1;
        } else if block_type != 0x7F {
            unknown_blocks += 1;
        }
    }
    let types_array: Vec<Value> = type_counts
        .into_iter()
        .map(|(code, blocks)| {
            let label = match code {
                0x00 => "TLC, empty",
                0x01 => "System",
                0x06 => "Link",
                0x07 => "Write protect",
                0x08 => "Log",
                0x20 => "TLC, data",
                0x60 => "Map",
                0x68 => "Map info",
                0x7F => "Bad",
                0x80 => "SLC, empty",
                0xA0 => "SLC, data",
                _ => "Unknown",
            };
            json!({"code": code, "label": label, "blocks": blocks})
        })
        .collect();
    json!({
        "ok": true,
        "op": "smi_wear",
        "totalBlocks": total_blocks,
        "badBlocks": bad_blocks,
        "goodBlocks": total_blocks as u64 - bad_blocks,
        "unknownBlocks": unknown_blocks,
        "tlc": group_stats(tlc_blocks, tlc_min, tlc_max, tlc_sum),
        "slc": group_stats(slc_blocks, slc_min, slc_max, slc_sum),
        "systemBlocks": system_blocks,
        "types": types_array,
        "limitations": ["Erase counts are per super block, as recorded by the controller."]
    })
}

/// Compare the factory and current bad block maps. One bit is one block. The byte is the channel and its high half is chip enable 1.
fn do_smi_bad_blocks(request: &Value) -> Value {
    let (Some(original), Some(current)) = (parse_byte_array(request, "original"), parse_byte_array(request, "current")) else {
        return err("smi_bad_blocks needs original and current byte arrays");
    };
    if original.len() != 4096 || current.len() != 4096 {
        return err("smi_bad_blocks maps must contain exactly 4096 integers");
    }
    let count = |map: &[u8]| map.iter().map(|byte| byte.count_ones()).sum::<u32>();
    let mut added = Vec::new();
    let mut cleared = 0;
    for (offset, (before, now)) in original.iter().zip(&current).enumerate() {
        cleared += (before & !now).count_ones();
        for bit in 0..8 {
            if now & !before & (1 << bit) != 0 && added.len() < 64 {
                added.push(json!({"channel": offset % 8, "chipEnable": bit / 4}));
            }
        }
    }
    json!({
        "ok": true,
        "op": "smi_bad_blocks",
        "original": count(&original),
        "current": count(&current),
        "addedInUse": original.iter().zip(&current).map(|(before, now)| (now & !before).count_ones()).sum::<u32>(),
        "clearedSinceFactory": cleared,
        "added": added,
        "limitations": ["Each map bit is counted as one block. Block numbers are not shown because their order is not confirmed."]
    })
}

fn le_u128(bytes: &[u8], offset: usize) -> u128 {
    let mut value = [0u8; 16];
    value.copy_from_slice(&bytes[offset..offset + 16]);
    u128::from_le_bytes(value)
}

fn nvme_smart(log: &[u8]) -> Value {
    let kelvin = i32::from(u16::from_le_bytes([log[1], log[2]]));
    let minutes = |offset: usize| le_u32(log, offset).unwrap_or(0);
    json!({
        "criticalWarning": log[0],
        "temperatureC": if kelvin == 0 { Value::Null } else { json!(kelvin - 273) },
        "availableSparePercent": log[3],
        "spareThresholdPercent": log[4],
        "percentageUsed": log[5],
        "groupWarning": log[6],
        "hostReadBytes": (le_u128(log, 32).saturating_mul(512_000)).to_string(),
        "hostWrittenBytes": (le_u128(log, 48).saturating_mul(512_000)).to_string(),
        "powerCycles": le_u128(log, 112).to_string(),
        "powerOnHours": le_u128(log, 128).to_string(),
        "unsafeShutdowns": le_u128(log, 144).to_string(),
        "mediaErrors": le_u128(log, 160).to_string(),
        "errorLogEntries": le_u128(log, 176).to_string(),
        "warningTemperatureMinutes": minutes(192),
        "criticalTemperatureMinutes": minutes(196),
    })
}

fn nvme_errors(log: &[u8]) -> Value {
    let entries: Vec<Value> = log
        .chunks_exact(64)
        .filter(|entry| entry[..8].iter().any(|byte| *byte != 0))
        .map(|entry| {
            let status = u16::from_le_bytes([entry[12], entry[13]]) >> 1;
            json!({
                "errorNumber": (le_u128(entry, 0) as u64).to_string(),
                "queue": u16::from_le_bytes([entry[8], entry[9]]),
                "statusCodeType": (status >> 8) & 0x7,
                "statusCode": status & 0xFF,
            })
        })
        .collect();
    json!({"entries": entries})
}

/// An entry numbered above the drive's own lifetime error count was never logged: some drives leave
/// uninitialized bytes in unused slots. Such entries are counted in "ignored" and not shown as errors.
fn drop_impossible_errors(logs: &mut serde_json::Map<String, Value>) {
    let Some(total) = logs.get("smart").and_then(|smart| smart["errorLogEntries"].as_str()).and_then(|text| text.parse::<u128>().ok()) else {
        return;
    };
    let Some(errors) = logs.get_mut("errors") else { return };
    let Some(entries) = errors.get_mut("entries").and_then(Value::as_array_mut) else { return };
    let before = entries.len();
    entries.retain(|entry| entry["errorNumber"].as_str().and_then(|text| text.parse::<u128>().ok()).is_some_and(|number| number <= total));
    let ignored = before - entries.len();
    errors["ignored"] = json!(ignored);
}

fn nvme_firmware(log: &[u8]) -> Value {
    let slots: Vec<Value> = (0..7)
        .filter_map(|index| {
            let text: String = log[8 + index * 8..16 + index * 8].iter().filter(|b| (0x20..0x7F).contains(*b)).map(|b| *b as char).collect();
            let text = text.trim().to_string();
            (!text.is_empty()).then(|| json!({"slot": index + 1, "revision": text}))
        })
        .collect();
    json!({"activeSlot": log[0] & 0x7, "nextSlot": (log[0] >> 4) & 0x7, "slots": slots})
}

fn nvme_self_test(log: &[u8]) -> Value {
    let results: Vec<Value> = (0..20)
        .map(|index| &log[4 + index * 28..32 + index * 28])
        .filter(|entry| entry[0] & 0xF != 0xF && entry[0] >> 4 != 0)
        .map(|entry| {
            let result = match entry[0] & 0xF {
                0 => "Passed",
                1 => "Stopped by command",
                2 => "Stopped by controller reset",
                3 => "Stopped, namespace removed",
                4 => "Stopped by format",
                5 => "Failed, could not finish",
                6 | 7 => "Failed",
                8 => "Stopped, unknown reason",
                9 => "Stopped by sanitize",
                _ => "Unknown",
            };
            json!({
                "test": match entry[0] >> 4 { 1 => "Short", 2 => "Extended", 0xE => "Vendor", _ => "Unknown" },
                "result": result,
                "powerOnHours": (le_u128(&[&entry[4..12], &[0u8; 8][..]].concat(), 0) as u64).to_string(),
            })
        })
        .collect();
    json!({"running": log[0] & 0xF != 0, "percentComplete": if log[0] & 0xF != 0 { log[1] & 0x7F } else { 0 }, "results": results})
}

fn nvme_effects(log: &[u8]) -> Value {
    let supported = |start: usize| -> Vec<usize> { (0..256).filter(|op| log[start + op * 4] & 1 != 0).collect() };
    json!({"admin": supported(0), "io": supported(1024)})
}

/// Decode the standard NVMe logs. Each key is a byte array, or {"error": text} when the drive or Windows did not return it.
fn do_nvme_logs(request: &Value) -> Value {
    let mut out = serde_json::Map::new();
    let known: [(&str, fn(usize) -> bool, fn(&[u8]) -> Value); 5] = [
        ("smart", |n| n == 512, nvme_smart),
        ("errors", |n| n <= 4096 && n % 64 == 0, nvme_errors),
        ("firmware", |n| n == 512, nvme_firmware),
        ("effects", |n| n == 4096, nvme_effects),
        ("selfTest", |n| n == 564, nvme_self_test),
    ];
    for (key, length_ok, decode) in known {
        let value = match request.get(key) {
            None | Some(Value::Null) => json!({"ok": false, "error": "not supported by this drive"}),
            Some(Value::Array(_)) => match parse_byte_array(request, key) {
                Some(log) if length_ok(log.len()) => {
                    let mut value = decode(&log);
                    value["ok"] = json!(true);
                    value
                }
                _ => return err(format!("nvme_logs {key} has an invalid length or value")),
            },
            Some(other) => match other.get("error").and_then(Value::as_str) {
                Some(message) => json!({"ok": false, "error": message}),
                None => return err(format!("nvme_logs {key} must be a byte array")),
            },
        };
        out.insert(key.to_string(), value);
    }
    drop_impossible_errors(&mut out);
    // Only the filled part of the error log is read, so its size comes from the drive's Identify page.
    if out["errors"]["ok"] == json!(true) {
        out["errors"]["slots"] = request.get("errorSlots").cloned().unwrap_or(Value::Null);
    }
    out.insert("ok".into(), json!(true));
    out.insert("op".into(), json!("nvme_logs"));
    Value::Object(out)
}

fn do_smi_health(request: &Value) -> Value {
    let Some(log) = parse_byte_array(request, "log") else {
        return err("smi_health log must be an array of integers in 0..=255");
    };
    if !(1024..=4096).contains(&log.len()) || log.len() % 8 != 0 {
        return err("smi_health log must contain between 1024 and 4096 integers and a multiple of 8");
    }
    let counter = |index: usize| -> u64 {
        let offset = index * 8;
        let mut bytes = [0u8; 8];
        for (i, byte) in bytes.iter_mut().enumerate() {
            if let Some(value) = log.get(offset + i) {
                *byte = *value;
            } else {
                return 0;
            }
        }
        u64::from_le_bytes(bytes)
    };
    let version = counter(0);
    if version != 8 {
        return err("unsupported SMI health log version");
    }
    let tlc_average = counter(46);
    let tlc_max = counter(47);
    let tlc_min = counter(48);
    let slc_average = counter(49);
    let slc_max = counter(50);
    let slc_min = counter(51);
    if tlc_min > tlc_average || tlc_average > tlc_max || slc_min > slc_average || slc_average > slc_max {
        return err("inconsistent SMI health log");
    }
    json!({
        "ok": true,
        "op": "smi_health",
        "version": version,
        "powerOnHours": counter(3),
        "temperatureC": counter(10),
        "hostWrittenBytes": (counter(12) as u128 * 512).to_string(),
        "hostReadBytes": (counter(13) as u128 * 512).to_string(),
        "reallocated": {"tlc": counter(1), "slc": counter(2)},
        "uncorrectable": {"tlc": counter(4), "slc": counter(5)},
        "spareBlocks": {"tlc": counter(17), "slc": counter(18)},
        "programFailures": {"tlc": counter(42), "slc": counter(43)},
        "eraseFailures": {"tlc": counter(44), "slc": counter(45)},
        "temperatureRangeC": {"min": counter(22), "average": counter(23), "max": counter(21)},
        "readRetries": counter(72),
        "softDecodes": counter(73),
        "linkErrors": {"lcrc": counter(61), "ecrc": counter(60)},
        "memoryBitErrors": {"dram": counter(64), "sram": counter(65)},
        "throttleEvents": {"light": counter(68), "heavy": counter(69)},
        "throttleSeconds": {"light": counter(70), "heavy": counter(71)},
        "eraseCycles": {
            "tlc": {"average": tlc_average, "min": tlc_min, "max": tlc_max},
            "slc": {"average": slc_average, "min": slc_min, "max": slc_max},
        },
        "limitations": ["Counters are as recorded by the controller. Host totals assume 512-byte units."]
    })
}

pub fn dispatch_value(request: Value) -> Value {
    let Some(op) = request.get("op").and_then(Value::as_str) else {
        return err("request requires op");
    };
    match op {
        "components" => do_components(&request),
        "smi_wear" => do_smi_wear(&request),
        "nvme_sanitize" => match parse_byte_array(&request, "log").filter(|log| log.len() == 512) {
            Some(log) => nvme_detail::sanitize(&log),
            None => err("nvme_sanitize log must be 512 bytes"),
        },
        "ps_system" => do_ps_system(&request),
        "ps_flash_id" => do_ps_flash_id(&request),
        "vlo_files" => vlo_files::do_vlo_files(&request),
        "smi_health" => do_smi_health(&request),
        "smi_bad_blocks" => do_smi_bad_blocks(&request),
        "nvme_logs" => do_nvme_logs(&request),
        "nvme_detail" => nvme_detail::decode(&request),
        other => err(format!("unknown op {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_block_maps_report_growth() {
        let (mut before, mut now) = (vec![0u8; 4096], vec![0u8; 4096]);
        before[8] = 0x33;
        now[8] = 0x33;
        now[0x544] = 0x20;
        let r = dispatch_value(json!({"op": "smi_bad_blocks", "original": before, "current": now}));
        assert_eq!((&r["original"], &r["current"], &r["addedInUse"], &r["clearedSinceFactory"]), (&json!(4), &json!(5), &json!(1), &json!(0)));
        assert_eq!(r["added"], json!([{"channel": 4, "chipEnable": 1}]));
        assert_eq!(dispatch_value(json!({"op": "smi_bad_blocks", "original": [1], "current": [1]}))["ok"], json!(false));
    }

    #[test]
    fn standard_logs_decode() {
        let mut smart = vec![0u8; 512];
        smart[1..3].copy_from_slice(&304u16.to_le_bytes());
        (smart[3], smart[4], smart[5]) = (100, 10, 6);
        smart[48..64].copy_from_slice(&2u128.to_le_bytes());
        smart[112..128].copy_from_slice(&800u128.to_le_bytes());
        smart[176] = 7;
        smart[0] = 2;
        smart[6] = 4;
        let mut errors = vec![0u8; 192];
        errors[0] = 7;
        errors[128..136].copy_from_slice(&[0xFF, 0xFF, 0x23, 0x14, 0xFF, 0xFF, 0xFF, 0xFF]);
        errors[12..14].copy_from_slice(&((0x2u16 << 9) | (0x81 << 1) | 1).to_le_bytes());
        let mut firmware = vec![0u8; 512];
        firmware[0] = 0x21;
        firmware[8..16].copy_from_slice(b"001C    ");
        let mut effects = vec![0u8; 4096];
        effects[0xC2 * 4] = 1;
        effects[1024 + 8] = 1;
        let mut test = vec![0u8; 564];
        for index in 0..20 { test[4 + index * 28] = 0x0F; }
        test[4] = 0x10;
        test[8] = 42;
        let r = dispatch_value(json!({"op": "nvme_logs", "smart": smart, "errors": errors, "errorSlots": 256, "firmware": firmware, "effects": effects, "selfTest": test}));
        assert_eq!(r["ok"], json!(true), "{r}");
        assert_eq!((&r["smart"]["temperatureC"], &r["smart"]["percentageUsed"], &r["smart"]["powerCycles"], &r["smart"]["hostWrittenBytes"]),
            (&json!(31), &json!(6), &json!("800"), &json!("1024000")));
        assert_eq!((&r["smart"]["criticalWarning"], &r["smart"]["groupWarning"]), (&json!(2), &json!(4)));
        assert_eq!(r["errors"], json!({"ok": true, "slots": 256, "ignored": 1, "entries": [{"errorNumber": "7", "queue": 0, "statusCodeType": 2, "statusCode": 0x81}]}));
        assert_eq!(r["firmware"], json!({"ok": true, "activeSlot": 1, "nextSlot": 2, "slots": [{"slot": 1, "revision": "001C"}]}));
        assert_eq!(r["effects"], json!({"ok": true, "admin": [0xC2], "io": [2]}));
        assert_eq!(r["selfTest"]["results"], json!([{"test": "Short", "result": "Passed", "powerOnHours": "42"}]));
        let partial = dispatch_value(json!({"op": "nvme_logs", "smart": {"error": "refused"}}));
        assert_eq!((&partial["smart"]["error"], &partial["errors"]["ok"]), (&json!("refused"), &json!(false)));
        assert_eq!(dispatch_value(json!({"op": "nvme_logs", "smart": [1, 2]}))["ok"], json!(false));
    }

    #[test]
    fn dies_follow_the_third_id_byte() {
        assert_eq!(dies_from_ids(&[[0x89, 0xA4, 0x08], [0x89, 0xA4, 0x08]]), Some(1));
        assert_eq!(dies_from_ids(&[[0x2C, 0xE3, 0x89]]), Some(2));
        assert_eq!(dies_from_ids(&[[0x98, 0x3E, 0x9A]]), Some(4));
        assert_eq!(dies_from_ids(&[[0x2C, 0xE3, 0x89], [0x2C, 0xE3, 0x08]]), None);
        assert_eq!(dies_from_ids(&[[0xAD, 0x5E, 0x28]]), None);
        assert_eq!(dies_from_ids(&[]), None);
    }

    #[test]
    fn health_counters_keep_their_places() {
        let mut counters: Vec<u64> = (0..128).map(|i| 1000 + i).collect();
        counters[0] = 8;
        for (index, value) in [(46, 5), (47, 9), (48, 1), (49, 6), (50, 8), (51, 2)] { counters[index] = value; }
        let log: Vec<u8> = counters.iter().flat_map(|c| c.to_le_bytes()).collect();
        let h = dispatch_value(json!({"op": "smi_health", "log": log}));
        assert_eq!(h["ok"], json!(true), "{h}");
        assert_eq!(h["temperatureRangeC"], json!({"min": 1022, "average": 1023, "max": 1021}));
        assert_eq!((&h["readRetries"], &h["softDecodes"]), (&json!(1072), &json!(1073)));
        assert_eq!(h["linkErrors"], json!({"lcrc": 1061, "ecrc": 1060}));
        assert_eq!(h["memoryBitErrors"], json!({"dram": 1064, "sram": 1065}));
        assert_eq!(h["throttleEvents"], json!({"light": 1068, "heavy": 1069}));
        assert_eq!(h["throttleSeconds"], json!({"light": 1070, "heavy": 1071}));
        assert_eq!(h["hostWrittenBytes"], json!((1012u64 * 512).to_string()));
    }

    #[test]
    fn ps_system_names_a_flash_from_its_page_count_or_says_what_it_read() {
        let mut page = vec![0u8; 4096];
        page[..4].copy_from_slice(&[32, 8, 4, 0x98]);
        page[0x08] = 3;
        page[0x0A..0x0C].copy_from_slice(&1344u16.to_le_bytes());
        page[0x0C..0x0E].copy_from_slice(&3324u16.to_le_bytes());
        page[0x0F] = 1;
        page[0x18..0x1C].copy_from_slice(&[0xFF; 4]);
        page[0x28C..0x28E].copy_from_slice(&1700u16.to_le_bytes());
        page[0xB80..0xB82].copy_from_slice(&1200u16.to_le_bytes());
        page[0x190..0x196].copy_from_slice(b"PS5018");
        page[0x19A..0x1A2].copy_from_slice(b"EXAMPLE3");
        let read = |page: &[u8]| dispatch_value(json!({"op": "ps_system", "page": page}));
        let r = read(&page);
        assert_eq!((&r["channels"], &r["derived_die_count"], &r["firmware"]), (&json!(8), &json!(32), &json!("EXAMPLE3")));
        let s = &r["settings"];
        assert_eq!((&s["nandFamily"], &s["nandFamilyNote"]), (&json!("BiCS5, 112 layers, 512 Gb dies"), &json!(null)));
        assert_eq!((&s["blocksPerCe"], &s["pagesPerBlock"], &s["cycleLimit"], &s["flashMTs"]), (&json!(3324), &json!(1344), &json!(1700), &json!(1200)));
        page[0x0A..0x0C].copy_from_slice(&999u16.to_le_bytes());
        let s = &read(&page)["settings"];
        assert_eq!((&s["nandFamily"], &s["nandFamilyNote"]), (&json!(null), &json!("Kioxia TLC, 3,324 blocks, 999 pages: generation not in our list yet")));
    }

    #[test]
    fn ps_system_reads_the_dramless_page_and_refuses_others() {
        let mut page = vec![0u8; 4096];
        page[..14].copy_from_slice(&[16, 4, 4, 0x98, 0, 0, 3, 0, 0x7E, 0x09, 0x98, 0x1C, 0, 0]);
        page[0x0E..0x10].copy_from_slice(&[2, 4]);
        page[0x16..0x18].copy_from_slice(&2000u16.to_le_bytes());
        page[0x20..0x24].copy_from_slice(&[0xFF, 0xFF, 0, 0]);
        page[0x6A..0x6C].copy_from_slice(&900u16.to_le_bytes());
        page[0x70..0x72].copy_from_slice(&2000u16.to_le_bytes());
        page[0x190..0x196].copy_from_slice(b"PS5027");
        page[0x19A..0x1A2].copy_from_slice(b"EXAMPLE2");
        let read = |page: &[u8]| dispatch_value(json!({"op": "ps_system", "page": page, "hostMemoryMB": 64}));
        let r = read(&page);
        assert_eq!(r["ok"], json!(true));
        assert_eq!((&r["channels"], &r["ces_per_channel"], &r["firmware"]), (&json!(4), &json!(4), &json!("EXAMPLE2")));
        assert_eq!((&r["dies_per_ce"], &r["derived_die_count"]), (&json!(2), &json!(32)));
        assert_eq!(
            r["settings"],
            json!({"layoutPage": true, "dramless": true, "dramType": null, "dramSizeMB": null, "dramMHz": null, "cpuMHz": 900, "flashMTs": 2000, "nandMaker": "Kioxia / Toshiba", "nandFamily": "BiCS6, 162 layers, 1 Tb dies", "nandFamilyNote": null, "cellType": "TLC",
                "blocksPerCe": 7320, "pagesPerBlock": 2430, "eraseTableBlocks": 2430, "planesPerDie": 4, "cycleLimit": 2000, "hostMemoryMB": 64})
        );
        let mut unknown_layout = page.clone();
        unknown_layout[0x08] ^= 1;
        assert_eq!(read(&unknown_layout)["settings"]["nandFamily"], json!(null));
        let mut torn = page.clone();
        torn[0] = 15;
        assert_eq!(read(&torn)["ok"], json!(false));
        assert_eq!(read(&torn)["unknownPage"], json!(true));
        assert_eq!(read(&page[..2048])["ok"], json!(false));
    }

    #[test]
    fn a_flash_id_is_shown_only_from_a_known_page_that_agrees() {
        let mut page = vec![0u8; 4096];
        page[..4].copy_from_slice(&[0x49, 0x44, 1, 0]);
        page[0xEA0..0xEA6].copy_from_slice(&[0x2C, 0xC3, 0x08, 0x32, 0xEA, 0x30]);
        let read = |page: &[u8], maker: Value, dies: Value, cells: Value| dispatch_value(json!({"op": "ps_flash_id", "page": page, "nandMaker": maker, "diesPerCe": dies, "cellType": cells}));
        let good = |page: &[u8]| read(page, json!("Micron"), json!(1), json!("TLC"));
        assert_eq!(good(&page), json!({"ok": true, "hex": "2C C3 08 32 EA 30 00 00", "maker": "Micron", "name": "B47R, 176 layers, 512 Gb dies", "planesPerDie": null}));
        assert_eq!(read(&page, json!("Micron"), Value::Null, Value::Null)["ok"], json!(true), "a value the information page left out is no disagreement");
        for (maker, dies, cells) in [(json!("Intel"), json!(1), json!("TLC")), (Value::Null, json!(1), json!("TLC")), (json!("Micron"), json!(2), json!("TLC")), (json!("Micron"), json!(1), json!("QLC"))] {
            let told = read(&page, maker, dies, cells);
            assert!(told["ok"] == json!(false) && told["hex"].is_null() && told["error"].as_str().unwrap().contains("does not agree"), "{told}");
        }
        let changed = |at: usize, bytes: &[u8]| { let mut other = page.clone(); other[at..at + bytes.len()].copy_from_slice(bytes); other };
        for other in [changed(0, &[0x50]), changed(2, &[2]), changed(0xEA0, &[0; 8]), changed(0xEA0, &[0xFF; 8]), changed(0xEA0, &[0x00]), changed(0xEA1, &[0; 5]), vec![0; 4096], vec![0x2C; 4096], page[..2048].to_vec(), Vec::new()] {
            let told = good(&other);
            assert!(told["ok"] == json!(false) && told["hex"].is_null() && told["error"].as_str().unwrap().contains("a form SSID knows"), "{told}");
        }
        // A maker without a name, on a page that names none either, and SpecTek.
        let unnamed = changed(0xEA0, &[0x11]);
        assert_eq!(read(&unnamed, Value::Null, Value::Null, Value::Null)["maker"], json!("maker not known"));
        assert_eq!(read(&unnamed, json!("Micron"), json!(1), json!("TLC"))["ok"], json!(false));
        assert_eq!(read(&changed(0xEA0, &[0xB5]), json!("SpecTek"), Value::Null, json!("TLC"))["maker"], json!("SpecTek"));
        // Two dies per chip enable, another maker.
        let kioxia = changed(0xEA0, &[0x98, 0x49, 0xA9, 0x03, 0x7E, 0xE5]);
        assert_eq!(read(&kioxia, json!("Kioxia / Toshiba"), json!(2), json!("TLC"))["hex"], json!("98 49 A9 03 7E E5 00 00"));
        assert_eq!(read(&kioxia, json!("Kioxia / Toshiba"), json!(1), json!("TLC"))["ok"], json!(false));
    }

    #[test]
    fn another_ps_controller_is_experimental_or_unknown() {
        let mut page = vec![0u8; 4096];
        page[..4].copy_from_slice(&[32, 8, 4, 0x2C]);
        page[0x06] = 3;
        page[0x08..0x0C].copy_from_slice(&[0xE0, 0x0A, 0x10, 0x09]);
        page[0x0E..0x10].copy_from_slice(&[2, 6]);
        page[0x16..0x18].copy_from_slice(&3000u16.to_le_bytes());
        page[0x20..0x24].copy_from_slice(&[0xFF; 4]);
        page[0x6A..0x6C].copy_from_slice(&60_000u16.to_le_bytes());
        page[0x70..0x72].copy_from_slice(&2400u16.to_le_bytes());
        page[0x190..0x198].copy_from_slice(b"PS5099AA");
        page[0x19A..0x1A2].copy_from_slice(b"TEST01.0");
        let read = |page: &[u8], firmware: &str| dispatch_value(json!({"op": "ps_system", "page": page, "hostMemoryMB": 0, "driveFirmware": firmware}));
        let r = read(&page, "TEST01.0 ");
        assert_eq!((&r["ok"], &r["experimental"], &r["controller"], &r["firmware"]), (&json!(true), &json!(true), &json!("PS5099AA"), &json!("TEST01.0")));
        assert_eq!((&r["channels"], &r["ces_per_channel"], &r["derived_die_count"]), (&json!(8), &json!(4), &json!(64)));
        let s = &r["settings"];
        assert_eq!((&s["nandMaker"], &s["cellType"], &s["flashMTs"], &s["cycleLimit"]), (&json!("Micron"), &json!("TLC"), &json!(2400), &json!(3000)));
        assert!(s["cpuMHz"].is_null(), "60,000 MHz is not a possible clock");
        assert!(s["blocksPerCe"].is_null() && s["pagesPerBlock"].is_null() && s["dramless"].is_null() && s["dramType"].is_null());
        assert!(r["limitations"][0].as_str().unwrap().starts_with("Experimental"));
        assert!(read(&page, "OTHER")["firmware"].is_null(), "the page has to name the drive's own firmware");

        let mut e18_like = page.clone();
        e18_like[0x20..0x24].fill(0);
        e18_like[0x18..0x1C].fill(0xFF);
        e18_like[0x45] = 4;
        assert_eq!(read(&e18_like, "")["settings"]["dramType"], json!("DDR4"));
        let mut both = page.clone();
        both[0x18..0x1C].fill(0xFF);
        let mut neither = page.clone();
        neither[1] = 7;
        let mut nameless = page.clone();
        nameless[0x190..0x198].fill(0);
        for (page, name) in [(both, json!("PS5099AA")), (neither, json!("PS5099AA")), (nameless, Value::Null), (vec![0u8; 4096], Value::Null), (vec![0xFFu8; 4096], Value::Null)] {
            let r = read(&page, "TEST01.0");
            assert_eq!((&r["ok"], &r["unknownPage"], &r["controller"]), (&json!(false), &json!(true), &name));
            assert_eq!(r["error"], json!("SSID read the page but does not know this controller yet."));
        }
    }

    #[test]
    fn another_smi_controller_is_experimental_or_unknown() {
        let mut page = vec![0u8; 2048];
        for bank in 0..4 {
            page[0x30 + bank * 8..0x33 + bank * 8].copy_from_slice(&[0x2C, 0xA3, 0x08]);
        }
        page[0x1F0..0x1F6].copy_from_slice(b"SM2999");
        page[0x1F8..0x200].copy_from_slice(b"TEST01.0");
        page[0x418..0x41A].copy_from_slice(&[0x0F, 0x01]);
        let read = |page: &[u8]| dispatch_value(json!({"op": "components", "page": page}));
        let r = read(&page);
        assert_eq!((&r["ok"], &r["experimental"], &r["controller"], &r["channels"]), (&json!(true), &json!(true), &json!("SM2999"), &json!(4)));
        assert_eq!((r["nand"].as_array().unwrap().len(), &r["nand"][0]["maker"]), (4, &json!("Micron")));
        let mut wrong_count = page.clone();
        wrong_count[0x418] = 0x07;
        let mut mixed = page.clone();
        mixed[0x38] = 0x98;
        let mut nameless = page.clone();
        nameless[0x1F0..0x1F8].fill(0);
        for page in [wrong_count, mixed, nameless, vec![0u8; 2048], vec![0xFFu8; 2048]] {
            assert_eq!(read(&page)["unknownPage"], json!(true));
        }
    }

    #[test]
    fn ps_system_reads_the_e18_page_with_its_own_offsets() {
        let mut page = vec![0u8; 4096];
        page[..16].copy_from_slice(&[32, 8, 4, 0x2C, 0, 0, 0, 0, 3, 0, 0x40, 0x08, 0xA0, 0x08, 0, 1]);
        page[0x18..0x1C].copy_from_slice(&[0xFF; 4]);
        page[0x38..0x3A].copy_from_slice(&900u16.to_le_bytes());
        page[0x40..0x42].copy_from_slice(&1200u16.to_le_bytes());
        page[0x45] = 4;
        page[0x48..0x4C].copy_from_slice(&1024u32.to_le_bytes());
        page[0x190..0x198].copy_from_slice(b"PS5018AA");
        page[0x19A..0x1A2].copy_from_slice(b"EXAMPLE1");
        page[0x28C..0x28E].copy_from_slice(&2000u16.to_le_bytes());
        page[0xB80..0xB82].copy_from_slice(&1400u16.to_le_bytes());
        let read = |page: &[u8]| dispatch_value(json!({"op": "ps_system", "page": page, "hostMemoryMB": 0}));
        let r = read(&page);
        assert_eq!((&r["ok"], &r["controller"], &r["firmware"]), (&json!(true), &json!("PS5018-E18"), &json!("EXAMPLE1")));
        assert_eq!((&r["channels"], &r["ces_per_channel"], &r["dies_per_ce"], &r["derived_die_count"]), (&json!(8), &json!(4), &json!(1), &json!(32)));
        assert_eq!(
            r["settings"],
            json!({"layoutPage": true, "dramless": false, "cpuMHz": 900, "flashMTs": 1400, "nandMaker": "Micron", "nandFamily": "B47R, 176 layers, 512 Gb dies", "nandFamilyNote": null,
                "cellType": "TLC", "blocksPerCe": 2208, "pagesPerBlock": 2112, "planesPerDie": null, "cycleLimit": 2000,
                "dramType": "DDR4", "dramSizeMB": 1024, "dramMHz": 1200, "hostMemoryMB": null})
        );
        page[0x18] = 0xFE;
        assert_eq!((&read(&page)["ok"], &read(&page)["controller"]), (&json!(false), &json!("PS5018AA")));
    }

    /// Checks the decoder against a saved page. Run with SSID_PS_PAGE set and `--ignored`.
    #[test]
    #[ignore = "needs a saved information page"]
    fn ps_system_prints_a_saved_page() {
        let page = std::fs::read(std::env::var("SSID_PS_PAGE").expect("SSID_PS_PAGE")).expect("page");
        let read = dispatch_value(json!({"op": "ps_system", "page": page}));
        println!("{}", serde_json::to_string_pretty(&read).unwrap());
        if let Ok(path) = std::env::var("SSID_PS_ID_PAGE") {
            let page = std::fs::read(path).expect("flash ID page");
            println!("flash ID {}", dispatch_value(json!({"op": "ps_flash_id", "page": page, "nandMaker": read["settings"]["nandMaker"], "cellType": read["settings"]["cellType"], "diesPerCe": read["dies_per_ce"]})));
        }
    }
}
