//! Decodes the standard NVMe pages a drive returns: Identify Controller and Namespace, power states,
//! current feature settings, the wider health counters and the sanitize log.
//! Serial numbers and other unique identifiers are never returned, and are blanked in the raw pages.
use crate::{err, le_u128, parse_byte_array};
use serde_json::{json, Map, Value};

fn u16_at(page: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([page[offset], page[offset + 1]])
}
fn u32_at(page: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([page[offset], page[offset + 1], page[offset + 2], page[offset + 3]])
}
fn u64_at(page: &[u8], offset: usize) -> u64 {
    u64::from(u32_at(page, offset)) | u64::from(u32_at(page, offset + 4)) << 32
}
fn celsius(kelvin: u16) -> Value {
    if kelvin == 0 { Value::Null } else { json!(i32::from(kelvin) - 273) }
}
fn flags(value: u32, names: &[(u32, &str)]) -> Value {
    names.iter().map(|(bit, name)| json!({"name": name, "on": value >> bit & 1 == 1})).collect()
}

const ADMIN_COMMANDS: [(u32, &str); 11] = [
    (0, "Security Send and Receive"), (1, "Format NVM"), (2, "Firmware update"), (3, "Namespace management"), (4, "Device self-test"), (5, "Directives"),
    (6, "NVMe-MI send and receive"), (7, "Virtualization"), (8, "Doorbell buffer"), (9, "Get LBA status"), (10, "Command lockdown"),
];
const IO_COMMANDS: [(u32, &str); 9] = [
    (0, "Compare"), (1, "Write Uncorrectable"), (2, "Dataset Management (TRIM)"), (3, "Write Zeroes"), (4, "Save and Select in features"), (5, "Reservations"),
    (6, "Timestamp"), (7, "Verify"), (8, "Copy"),
];

fn controller(page: &[u8]) -> Value {
    let (updates, sanitize, format) = (page[260], u32_at(page, 328), page[524]);
    let transfer = page[77];
    json!({
        "boardVendorId": format!("{:04X}", u16_at(page, 2)),
        "ieeeOui": format!("{:02X}-{:02X}-{:02X}", page[75], page[74], page[73]),
        "maxTransferKiB": if transfer == 0 || transfer > 20 { Value::Null } else { json!(4u64 << transfer) },
        "adminCommands": flags(u32::from(u16_at(page, 256)), &ADMIN_COMMANDS),
        "ioCommands": flags(u32::from(u16_at(page, 520)), &IO_COMMANDS),
        "firmwareSlots": updates >> 1 & 7,
        "slot1ReadOnly": updates & 1 == 1,
        "activateWithoutReset": updates >> 4 & 1 == 1,
        "errorLogEntries": u32::from(page[262]) + 1,
        "warningC": celsius(u16_at(page, 266)),
        "criticalC": celsius(u16_at(page, 268)),
        "capacityBytes": le_u128(page, 280).to_string(),
        // Only a drive that can add and remove namespaces has space to assign. Others may fill this in with their full size.
        "unallocatedBytes": if u16_at(page, 256) >> 3 & 1 == 1 { json!(le_u128(page, 296).to_string()) } else { Value::Null },
        "selfTestMinutes": u16_at(page, 316),
        "hostMemoryPreferredKiB": u64::from(u32_at(page, 272)) * 4,
        "hostMemoryMinimumKiB": u64::from(u32_at(page, 276)) * 4,
        "sanitizeCrypto": sanitize & 1 == 1,
        "sanitizeBlock": sanitize >> 1 & 1 == 1,
        "sanitizeOverwrite": sanitize >> 2 & 1 == 1,
        "formatCrypto": format >> 2 & 1 == 1,
        "formatAllNamespaces": format & 1 == 1,
        "writeCache": page[525] & 1 == 1,
        "autoPowerStates": page[265] & 1 == 1,
        "hostThermal": u16_at(page, 322) & 1 == 1,
        "hostThermalMinC": celsius(u16_at(page, 324)),
        "hostThermalMaxC": celsius(u16_at(page, 326)),
        "atomicWriteBlocks": u32::from(u16_at(page, 526)) + 1,
        "atomicWritePowerFailBlocks": u32::from(u16_at(page, 528)) + 1,
        "resumeMicroseconds": u32_at(page, 84),
    })
}

fn power_states(page: &[u8]) -> Value {
    let count = (usize::from(page[263]) + 1).min(32);
    (0..count).map(|index| {
        let entry = &page[2048 + index * 32..2080 + index * 32];
        let step = if entry[3] & 1 == 1 { 0.0001 } else { 0.01 };
        // The scale bits say whether a value is in 0.0001 W or 0.01 W steps. Zero means not reported.
        let watts = |offset: usize, scale: u8| match scale >> 6 {
            1 => json!(f64::from(u16_at(entry, offset)) * 0.0001),
            2 => json!(f64::from(u16_at(entry, offset)) * 0.01),
            _ => Value::Null,
        };
        json!({
            "state": index, "maxWatts": f64::from(u16_at(entry, 0)) * step, "sleeps": entry[3] >> 1 & 1 == 1,
            "enterUs": u32_at(entry, 4), "exitUs": u32_at(entry, 8), "idleWatts": watts(16, entry[18]), "activeWatts": watts(20, entry[22]),
        })
    }).collect()
}

fn namespace(page: &[u8]) -> Value {
    let formats = page[26];
    let current = usize::from(formats & 0xF | formats >> 1 & 0x30);
    let list: Vec<Value> = (0..(usize::from(page[25]) + 1).min(64)).filter(|index| page[130 + index * 4] != 0).map(|index| {
        let at = 128 + index * 4;
        json!({"index": index, "bytes": 1u64 << page[at + 2].min(20), "metadata": u16_at(page, at), "speed": page[at + 3] & 3, "inUse": index == current})
    }).collect();
    let optimal = page[24] >> 4 & 1 == 1;
    let hint = |offset: usize| if optimal { json!(u32::from(u16_at(page, offset)) + 1) } else { Value::Null };
    json!({
        "sizeBlocks": u64_at(page, 0), "capacityBlocks": u64_at(page, 8), "usedBlocks": u64_at(page, 16),
        "formats": list, "thinProvisioned": page[24] & 1 == 1,
        "readsAfterTrim": match page[33] & 7 { 1 => "Zeroes", 2 => "Ones", _ => "Not reported" },
        "protection": page[29] & 7, "writeProtected": page[99] & 1 == 1,
        "writeGranularity": hint(64), "trimGranularity": hint(68), "optimalWrite": hint(72),
    })
}

/// The identifier that a card with an SD Express Speed Class lists (SD Physical Layer Specification 9.10, 8.4.10.1),
/// in the byte order of RFC 9562. A card without it can still be an SD Express card.
const SD_EXPRESS_SPEED_CLASS: [u8; 16] = [0x72, 0x4E, 0x2D, 0xB4, 0x85, 0x69, 0x40, 0x6B, 0x8E, 0xCC, 0xB3, 0xF2, 0x7F, 0x89, 0x16, 0x9E];

/// The UUID List: 32 bytes for each entry behind a first empty one, the identifier in the second half, up to an entry of zeros.
fn sd_express_speed_class(page: &[u8]) -> bool {
    page.chunks_exact(32).skip(1).map(|entry| &entry[16..]).take_while(|uuid| uuid.iter().any(|byte| *byte != 0)).any(|uuid| uuid == SD_EXPRESS_SPEED_CLASS)
}

fn health(log: &[u8]) -> Value {
    let sensors: Vec<Value> = (0..8).filter(|index| u16_at(log, 200 + index * 2) != 0).map(|index| json!({"sensor": index + 1, "celsius": celsius(u16_at(log, 200 + index * 2))})).collect();
    json!({
        "readCommands": le_u128(log, 64).to_string(), "writeCommands": le_u128(log, 80).to_string(), "busyMinutes": le_u128(log, 96).to_string(),
        "sensors": sensors,
        "lightThrottles": u32_at(log, 216), "heavyThrottles": u32_at(log, 220), "lightThrottleSeconds": u32_at(log, 224), "heavyThrottleSeconds": u32_at(log, 228),
    })
}

pub(crate) fn sanitize(log: &[u8]) -> Value {
    let status = u16_at(log, 2);
    let estimate = |offset: usize| match u32_at(log, offset) { u32::MAX => Value::Null, seconds => json!(seconds) };
    // Bits 2-0 of the command that started it: 2 erases blocks, 3 overwrites, 4 changes the key.
    let expected = match u32_at(log, 4) & 7 { 2 => estimate(12), 3 => estimate(8), 4 => estimate(16), _ => Value::Null };
    json!({
        "running": status & 7 == 2, "progress": u16_at(log, 0), "estimateSeconds": expected,
        "status": match status & 7 { 0 => "Never sanitized", 1 => "Finished", 2 => "Running", 3 => "Failed", 4 => "Finished, blocks kept mapped", _ => "Unknown" },
        "failed": status & 7 == 3, "nothingWrittenSince": status >> 8 & 1 == 1,
        "overwriteSeconds": estimate(8), "blockSeconds": estimate(12), "cryptoSeconds": estimate(16),
    })
}

/// The current setting of one feature: its name, what it is set to and whether it counts as on or off.
fn feature(id: u64, value: u32, data: &[u8]) -> Option<(&'static str, String, Option<bool>)> {
    let on = value & 1 == 1;
    let word = |on: bool| if on { "On".to_string() } else { "Off".to_string() };
    let temperature = |kelvin: u32| if kelvin == 0 { "off".to_string() } else { format!("{} °C", kelvin as i32 - 273) };
    Some(match id {
        0x01 => ("Command arbitration", if value & 7 == 7 { "No burst limit".into() } else if value & 7 == 0 { "1 command at a time".into() } else { format!("{} commands at a time", 1u32 << (value & 7)) }, None),
        0x02 => ("Power state now", format!("State {}", value & 0x1F), None),
        0x04 => ("Temperature alarm", temperature(value & 0xFFFF), None),
        0x06 => ("Volatile write cache", word(on), Some(on)),
        0x07 => ("I/O queues", format!("{} submit, {} complete", (value & 0xFFFF) + 1, (value >> 16) + 1), None),
        0x08 => ("Interrupt grouping", if value & 0xFFFF == 0 { "Off".into() } else { format!("{} at a time, up to {} µs", (value & 0xFF) + 1, (value >> 8 & 0xFF) * 100) }, None),
        0x0A => ("Atomic writes limited to power loss", word(on), None),
        0x0B => ("Health alerts to the host", if value & 0xFF == 0 { "Off".into() } else { format!("On, {} kinds", (value & 0xFF).count_ones()) }, Some(value & 0xFF != 0)),
        0x0C => ("Automatic power saving", word(on), Some(on)),
        0x0D => ("Host memory buffer", match host_memory(value, data)["gotKiB"].as_u64() {
            Some(got) if got >= 1024 => format!("On, {} MB", got / 1024),
            Some(got) => format!("On, {got} KB"),
            None => word(on),
        }, Some(on)),
        0x0E if data.len() >= 8 => {
            let milliseconds = u64_at(data, 0) & 0xFFFF_FFFF_FFFF;
            // Below the year 2000 the drive is counting from its own reset, not from a set clock.
            if milliseconds < 946_684_800_000 { ("Drive clock", format!("{} hours since it started", milliseconds / 3_600_000), None) } else { ("Drive clock", "Set by the host".into(), None) }
        }
        0x10 => ("Host thermal limits", format!("light {}, heavy {}", temperature(value >> 16), temperature(value & 0xFFFF)), None),
        _ => return None,
    })
}

/// The drive's own answer about host memory. The Host Memory Buffer Attributes start with the size in memory pages, and the
/// fourth word is the number of pieces. Windows and Linux both set drives up with 4 KiB pages.
fn host_memory(value: u32, data: &[u8]) -> Value {
    let on = value & 1 == 1;
    let sized = on && data.len() >= 16 && u32_at(data, 0) != 0;
    json!({"on": on, "gotKiB": sized.then(|| u64::from(u32_at(data, 0)) * 4), "pieces": sized.then(|| u32_at(data, 12)), "source": "drive"})
}

fn power_table(data: &[u8]) -> Vec<Value> {
    data.chunks_exact(8).take(32).enumerate().filter_map(|(from, entry)| {
        let value = u64_at(entry, 0);
        let idle = value >> 8 & 0xFF_FFFF;
        (idle != 0).then(|| json!({"from": from, "to": value >> 3 & 0x1F, "idleMs": idle}))
    }).collect()
}

/// Lower-case hexadecimal text of a page with the given ranges, and every copy of the serial number, blanked.
fn raw_page(page: &[u8], hidden: &[std::ops::Range<usize>], serial: &[u8]) -> String {
    let mut page = page.to_vec();
    for range in hidden {
        page[range.clone()].fill(0);
    }
    if serial.len() >= 6 {
        while let Some(at) = page.windows(serial.len()).position(|part| part == serial) {
            page[at..at + serial.len()].fill(0);
        }
    }
    page.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn decode(request: &Value) -> Value {
    let Some(identify) = parse_byte_array(request, "identify").filter(|page| page.len() == 4096) else {
        return err("nvme_detail identify must be 4096 bytes");
    };
    let serial: Vec<u8> = identify[4..24].iter().copied().skip_while(|byte| *byte == b' ').collect();
    let end = serial.iter().rposition(|byte| *byte != b' ' && *byte != 0).map_or(0, |last| last + 1);
    let serial = &serial[..end];
    let mut out = Map::new();
    let mut pages = vec![json!({"title": "Identify Controller", "id": "Identify, CNS 01h", "hex": raw_page(&identify, &[4..24, 112..128, 768..1024], serial)})];
    out.insert("controller".into(), controller(&identify));
    out.insert("powerStates".into(), power_states(&identify));
    let sections: [(&str, usize, fn(&[u8]) -> Value, &str, &str); 3] = [
        ("namespace", 4096, namespace, "Identify Namespace", "Identify, CNS 00h"),
        ("health", 512, health, "SMART and health", "Log page 02h"),
        ("sanitize", 512, sanitize, "Sanitize status", "Log page 81h"),
    ];
    for (key, length, decode, title, id) in sections {
        if let Some(page) = parse_byte_array(request, key).filter(|page| page.len() == length) {
            out.insert(key.into(), decode(&page));
            let hidden: &[std::ops::Range<usize>] = if key == "namespace" { &[104..128] } else { &[] };
            pages.push(json!({"title": title, "id": id, "hex": raw_page(&page, hidden, serial)}));
        }
    }
    if let Some(page) = parse_byte_array(request, "uuids").filter(|page| page.len() == 4096) {
        out.insert("sdExpressSpeedClass".into(), json!(sd_express_speed_class(&page)));
        pages.push(json!({"title": "UUID List", "id": "Identify, CNS 17h", "hex": raw_page(&page, &[], serial)}));
    }
    for (key, title, id) in [("errors", "Error log", "Log page 01h"), ("firmware", "Firmware slots", "Log page 03h"), ("effects", "Commands supported", "Log page 05h"), ("selfTest", "Self-test results", "Log page 06h"), ("supportedLogs", "Log pages supported", "Log page 00h")] {
        if let Some(page) = parse_byte_array(request, key).filter(|page| !page.is_empty() && page.len() <= 4096) {
            pages.push(json!({"title": title, "id": id, "hex": raw_page(&page, &[], serial)}));
            if key == "supportedLogs" && page.len() == 1024 {
                out.insert(key.into(), (0..256).filter(|id| page[id * 4] & 1 == 1).collect());
            }
        }
    }
    let mut features = Vec::new();
    for entry in request.get("features").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = entry.get("id").and_then(Value::as_u64) else { continue };
        let data = parse_byte_array(entry, "data").unwrap_or_default();
        let Some(value) = entry.get("value").and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok()) else {
            if let Some((name, _, _)) = feature(id, 0, &[0; 8]) {
                features.push(json!({"id": id, "name": name, "value": "Not passed on by the storage driver", "on": Value::Null}));
            }
            continue;
        };
        if let Some((name, text, on)) = feature(id, value, &data) {
            features.push(json!({"id": id, "name": name, "value": text, "on": on, "raw": format!("{value:08X}")}));
        }
        if id == 0x0D {
            out.insert("hostMemory".into(), host_memory(value, &data));
        }
        if id == 0x0C {
            out.insert("powerTable".into(), json!(power_table(&data)));
        }
    }
    // Linux keeps note of whether the drive took its memory, for when the drive itself could not be asked.
    if let Some(on) = request.get("systemHostMemory").and_then(Value::as_bool).filter(|_| !out.contains_key("hostMemory")) {
        out.insert("hostMemory".into(), json!({"on": on, "gotKiB": Value::Null, "pieces": Value::Null, "source": "system"}));
    }
    out.insert("features".into(), json!(features));
    out.insert("pages".into(), json!(pages));
    out.insert("ok".into(), json!(true));
    out.insert("op".into(), json!("nvme_detail"));
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identify() -> Vec<u8> {
        let mut page = vec![0u8; 4096];
        page[4..24].copy_from_slice(b"SECRET12345         ");
        page[3500..3511].copy_from_slice(b"SECRET12345");
        page[768..776].copy_from_slice(b"nqn.2014");
        page[112..128].fill(0xCD);
        page[77] = 5;
        page[256] = 0b1_0111;
        page[520] = 0b1100;
        (page[260], page[262], page[263], page[265], page[525]) = (0x16, 62, 1, 1, 1);
        page[266..268].copy_from_slice(&348u16.to_le_bytes());
        page[328] = 0b011;
        // State 0: 8.25 W. State 1: 0.0500 W in the small step, does not run commands, 2 ms in and 40 ms out.
        page[2048..2050].copy_from_slice(&825u16.to_le_bytes());
        page[2080..2082].copy_from_slice(&500u16.to_le_bytes());
        page[2083] = 0b11;
        page[2084..2088].copy_from_slice(&2000u32.to_le_bytes());
        page[2088..2092].copy_from_slice(&40000u32.to_le_bytes());
        page
    }

    #[test]
    fn controller_and_power_states_decode() {
        let r = decode(&json!({"identify": identify()}));
        assert_eq!(r["ok"], json!(true), "{r}");
        let c = &r["controller"];
        assert_eq!((&c["maxTransferKiB"], &c["firmwareSlots"], &c["slot1ReadOnly"], &c["activateWithoutReset"], &c["errorLogEntries"]), (&json!(128), &json!(3), &json!(false), &json!(true), &json!(63)));
        assert_eq!((&c["warningC"], &c["criticalC"], &c["sanitizeBlock"], &c["sanitizeOverwrite"]), (&json!(75), &Value::Null, &json!(true), &json!(false)));
        assert_eq!((&c["adminCommands"][1], &c["adminCommands"][3]), (&json!({"name": "Format NVM", "on": true}), &json!({"name": "Namespace management", "on": false})));
        assert_eq!(c["ioCommands"][2]["on"], json!(true));
        assert_eq!((&r["powerStates"][0]["maxWatts"], &r["powerStates"][0]["sleeps"]), (&json!(8.25), &json!(false)));
        assert_eq!((&r["powerStates"][1]["maxWatts"], &r["powerStates"][1]["sleeps"], &r["powerStates"][1]["exitUs"]), (&json!(0.05), &json!(true), &json!(40000)));
        assert!(r["powerStates"].as_array().unwrap().len() == 2);
    }

    #[test]
    fn identifiers_never_leave() {
        let mut namespace = vec![0u8; 4096];
        namespace[104..128].fill(0xAB);
        let r = decode(&json!({"identify": identify(), "namespace": namespace}));
        let text = r.to_string();
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert!(!text.contains(&hex(b"SECRET12345")) && !text.contains("SECRET") && !text.contains(&hex(b"nqn.")) && !text.contains("abab") && !text.contains("cdcd"));
        assert_eq!(r["pages"][0]["hex"].as_str().unwrap().len(), 8192);
    }

    #[test]
    fn namespace_features_and_logs_decode() {
        let mut namespace = vec![0u8; 4096];
        namespace[0..8].copy_from_slice(&1000u64.to_le_bytes());
        namespace[16..24].copy_from_slice(&250u64.to_le_bytes());
        (namespace[25], namespace[26], namespace[33]) = (1, 1, 1);
        (namespace[130], namespace[131], namespace[134], namespace[135]) = (9, 2, 12, 1);
        let mut health = vec![0u8; 512];
        health[64] = 9;
        health[200..202].copy_from_slice(&313u16.to_le_bytes());
        health[216] = 4;
        let mut sanitize = vec![0u8; 512];
        sanitize[2..4].copy_from_slice(&0x101u16.to_le_bytes());
        sanitize[8..12].fill(0xFF);
        sanitize[12] = 60;
        let mut running = sanitize.clone();
        running[..8].copy_from_slice(&[0xBC, 0x02, 2, 0, 2, 0, 0, 0]);
        running[12..16].copy_from_slice(&60u32.to_le_bytes());
        let r = super::sanitize(&running);
        assert_eq!((&r["running"], &r["failed"], &r["progress"], &r["estimateSeconds"], &r["status"]), (&json!(true), &json!(false), &json!(700), &json!(60), &json!("Running")));
        running[2] = 3;
        assert_eq!((&super::sanitize(&running)["running"], &super::sanitize(&running)["failed"]), (&json!(false), &json!(true)));
        let mut table = vec![0u8; 256];
        table[24..32].copy_from_slice(&((4u64 << 3) | (500 << 8)).to_le_bytes());
        let mut logs = vec![0u8; 1024];
        logs[2 * 4] = 1;
        let r = decode(&json!({"identify": identify(), "namespace": namespace, "health": health, "sanitize": sanitize, "supportedLogs": logs, "features": [
            {"id": 6, "value": 1}, {"id": 12, "value": 1, "data": table}, {"id": 4, "value": 348}, {"id": 13, "error": "refused"}, {"id": 200, "value": 1}]}));
        let n = &r["namespace"];
        assert_eq!((&n["usedBlocks"], &n["readsAfterTrim"], &n["trimGranularity"]), (&json!(250), &json!("Zeroes"), &Value::Null));
        assert_eq!(n["formats"], json!([{"index": 0, "bytes": 512, "metadata": 0, "speed": 2, "inUse": false}, {"index": 1, "bytes": 4096, "metadata": 0, "speed": 1, "inUse": true}]));
        assert_eq!((&r["health"]["readCommands"], &r["health"]["sensors"], &r["health"]["lightThrottles"]), (&json!("9"), &json!([{"sensor": 1, "celsius": 40}]), &json!(4)));
        assert_eq!((&r["sanitize"]["status"], &r["sanitize"]["nothingWrittenSince"], &r["sanitize"]["overwriteSeconds"], &r["sanitize"]["blockSeconds"]), (&json!("Finished"), &json!(true), &Value::Null, &json!(60)));
        assert_eq!(r["powerTable"], json!([{"from": 3, "to": 4, "idleMs": 500}]));
        assert_eq!(r["supportedLogs"], json!([2]));
        let f = r["features"].as_array().unwrap();
        assert_eq!(f.len(), 4);
        assert_eq!((&f[0]["value"], &f[0]["on"], &f[2]["value"], &f[3]["value"]), (&json!("On"), &json!(true), &json!("75 °C"), &json!("Not passed on by the storage driver")));
        assert_eq!(decode(&json!({"identify": [1, 2]}))["ok"], json!(false));
        assert!(r.get("hostMemory").is_none(), "a refused question is no answer");
    }
    #[test]
    fn an_sd_express_speed_class_card_is_told_by_its_identifier() {
        let list = |uuids: &[[u8; 16]]| {
            let mut page = vec![0u8; 4096];
            for (index, uuid) in uuids.iter().enumerate() {
                page[48 + index * 32..64 + index * 32].copy_from_slice(uuid);
            }
            page
        };
        let card = |page: Vec<u8>| decode(&json!({"identify": identify(), "uuids": page}))["sdExpressSpeedClass"].clone();
        let (other, empty) = ([0x11; 16], [0; 16]);
        assert_eq!(card(list(&[SD_EXPRESS_SPEED_CLASS])), json!(true));
        assert_eq!(card(list(&[other, SD_EXPRESS_SPEED_CLASS])), json!(true), "the list may be in any order");
        assert_eq!(card(list(&[other])), json!(false));
        assert_eq!(card(list(&[other, empty, SD_EXPRESS_SPEED_CLASS])), json!(false), "zeros end the list");
        let mut swapped = SD_EXPRESS_SPEED_CLASS;
        swapped[..4].reverse();
        assert_eq!(card(list(&[swapped])), json!(false), "only the standard's byte order counts");
        assert_eq!((card(list(&[])), card(vec![0; 512])), (json!(false), Value::Null));
        let text: String = SD_EXPRESS_SPEED_CLASS.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(text, "724e2db48569406b8eccb3f27f89169e");
    }
    #[test]
    fn host_memory_is_what_the_drive_says() {
        // 16,384 pages of 4 KiB in one piece.
        let mut data = vec![0u8; 4096];
        data[..16].copy_from_slice(&[0x00, 0x40, 0, 0, 0x00, 0x00, 0x00, 0x10, 0, 0, 0, 0, 1, 0, 0, 0]);
        let ask = |feature: Value, system: Value| decode(&json!({"identify": identify(), "features": [feature], "systemHostMemory": system}));
        let on = ask(json!({"id": 13, "value": 1, "data": data}), json!(true));
        assert_eq!(on["hostMemory"], json!({"on": true, "gotKiB": 65536, "pieces": 1, "source": "drive"}));
        assert_eq!(on["features"][0]["value"], json!("On, 64 MB"));
        let off = ask(json!({"id": 13, "value": 0, "data": vec![0u8; 4096]}), Value::Null);
        assert_eq!((&off["hostMemory"], &off["features"][0]["value"]), (&json!({"on": false, "gotKiB": null, "pieces": null, "source": "drive"}), &json!("Off")));
        assert_eq!(ask(json!({"id": 13, "value": 1}), Value::Null)["hostMemory"]["gotKiB"], Value::Null);
        assert_eq!(ask(json!({"id": 13, "error": "refused"}), json!(true))["hostMemory"], json!({"on": true, "gotKiB": null, "pieces": null, "source": "system"}));
    }
}
