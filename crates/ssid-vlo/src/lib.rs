//! Pure VLO text/binary parser for packet 01.
//!
//! Accepts `(logical_file_name, original_bytes)` pairs only. No I/O, no
//! subprocess, no vendor execution. Line spans are 1-based and preserve
//! evidence line numbers from the supplied artifacts.

use ssid_core::{DriveReport, Method, Observation, ObservationState, UnknownReason};

pub const PARSER_VERSION: &str = "ssid-vlo/1.0.0-packet01";

fn obs(
    artifact_id: &str,
    line_span: Option<(usize, usize)>,
    byte_range: Option<(u64, u64)>,
    original_value: String,
    unit: Option<&str>,
    scope: &str,
    method: Method,
    rule_id: &str,
    state: ObservationState,
    unknown_reason: Option<UnknownReason>,
) -> Observation {
    Observation {
        observation_id: format!("{}:{}:{}", artifact_id, scope, rule_id),
        artifact_id: artifact_id.to_string(),
        line_span,
        byte_range,
        original_value,
        unit: unit.map(|u| u.to_string()),
        scope: scope.to_string(),
        method,
        parser_version: PARSER_VERSION.to_string(),
        rule_id: rule_id.to_string(),
        state,
        unknown_reason,
    }
}

fn line_span(n: usize) -> Option<(usize, usize)> {
    Some((n, n))
}

fn after_colon(line: &str) -> Option<&str> {
    line.split_once(':').map(|(_, v)| v.trim())
}

fn parse_u32_after_colon(line: &str) -> Option<u32> {
    after_colon(line)?.split_whitespace().next()?.parse().ok()
}

fn split_tokens(value: &str) -> Vec<String> {
    value
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

fn parse_hex_token(tok: &str) -> Option<u8> {
    let t = tok.strip_prefix("0x").or_else(|| tok.strip_prefix("0X")).unwrap_or(tok);
    if t.is_empty() || t.len() > 2 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u8::from_str_radix(t, 16).ok()
}

fn parse_hex_tokens(value: &str) -> Option<Vec<u8>> {
    let toks = split_tokens(value);
    if toks.is_empty() {
        return None;
    }
    toks.iter().map(|t| parse_hex_token(t)).collect()
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02X}", b)).collect()
}

fn first_number(text: &str) -> Option<u64> {
    let mut cur = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            return cur.parse().ok();
        }
    }
    if cur.is_empty() { None } else { cur.parse().ok() }
}

fn detect_family(name: &str, text: &str) -> &'static str {
    let lname = name.to_ascii_lowercase();
    let ltext = text.to_ascii_lowercase();
    if lname.contains("phison") || ltext.contains("ps5026") || ltext.contains("ps5000") {
        "phison"
    } else if lname.contains("smi") || ltext.contains("sm2262") || ltext.contains("silicon motion") {
        "smi"
    } else if lname.contains("maxio") || ltext.contains("map16") {
        "maxio"
    } else if lname.contains("innogrit") || ltext.contains("innogrit") {
        "innogrit"
    } else if lname.contains("rtl") || ltext.contains("realtek") {
        "realtek"
    } else {
        "generic"
    }
}

/// The controller as some reports only name it inside another line: the firmware's own text or the drive's SMART.
fn controller_from_text(text: &str) -> Option<String> {
    let digits = |word: &str, count: usize| word.len() >= count && word.as_bytes()[..count].iter().all(u8::is_ascii_digit);
    for line in text.lines() {
        let Some((name, value)) = line.split_once(':') else { continue };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        if name == "ctrl/did" && value.len() == 4 && digits(value, 4) {
            return Some(format!("InnoGrit IG{value}"));
        }
        if name == "fw str" {
            if let Some(chip) = value.split("REALTEK_RL").nth(1).filter(|rest| digits(rest, 4)) {
                return Some(format!("Realtek RL{}", &chip[..4]));
            }
        }
        if name == "from smart" {
            if let Some(chip) = value.split(['[', ']']).find(|word| word.strip_prefix("JMF").is_some_and(|rest| rest.len() == 3 && digits(rest, 3))) {
                return Some(chip.to_string());
            }
        }
        if name.starts_with("firmware id string") {
            // The third or fourth part names the chip: 662D is a JMF662, MK8215 stands as it is, MA1102 is a MAS1102.
            for word in value.split(',').skip(1).map(str::trim) {
                if value.starts_with("JMSSD") && word.len() == 4 && digits(word, 3) && word.as_bytes()[3].is_ascii_uppercase() {
                    return Some(format!("JMF{}", &word[..3]));
                }
                if word.len() == 6 && word.is_ascii() && digits(&word[2..], 4) {
                    match &word[..2] {
                        "MK" => return Some(word.to_string()),
                        "MA" => return Some(format!("MAS{}", &word[2..])),
                        _ => {}
                    }
                }
                if word.strip_prefix("MAP").is_some_and(|rest| rest.len() == 4 && digits(rest, 4)) {
                    return Some(word.to_string());
                }
            }
        }
    }
    None
}

fn parse_text_artifact(
    report: &mut DriveReport,
    name: &str,
    bytes: &[u8],
    total_ce: &mut Option<u32>,
    primary_id: &mut Option<Vec<u8>>,
    primary_len: &mut Option<usize>,
) {
    let text = String::from_utf8_lossy(bytes);
    let family = detect_family(name, &text);
    let is_ppg = name.to_ascii_lowercase().contains("ppg");
    let mut in_defects = false;

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();

        // Defect-table header: later BankNN rows are counters, not IDs.
        if lower.contains("defect") && (lower.contains("early") || lower.contains("read")) {
            in_defects = true;
            report.observations.push(obs(
                name,
                line_span(line_no),
                None,
                line.to_string(),
                Some("count"),
                "defect.table",
                Method::ToolText,
                &format!("{family}.defect.header"),
                ObservationState::Reported,
                None,
            ));
            continue;
        }

        // An explicit label counts first. `controller_from_text` looks for a name elsewhere when there is none.
        if lower.starts_with("controller") || lower.starts_with("ctrl") || lower.starts_with("controller:") {
            if let Some(v) = after_colon(line) {
                if !v.is_empty() {
                    if report.controller.is_none() {
                        report.controller = Some(v.to_string());
                    }
                    report.observations.push(obs(
                        name,
                        line_span(line_no),
                        None,
                        v.to_string(),
                        None,
                        "controller",
                        Method::ToolText,
                        &format!("{family}.controller"),
                        ObservationState::Reported,
                        None,
                    ));
                }
            }
            continue;
        }
        if family == "phison" && line.contains("PS5026-E26") && report.controller.is_none() {
            report.observations.push(obs(
                name,
                line_span(line_no),
                None,
                line.to_string(),
                None,
                "controller",
                Method::ToolText,
                "phison.controller.token",
                ObservationState::Reported,
                None,
            ));
            report.controller = Some("PS5026-E26".to_string());
            continue;
        }

        if lower.starts_with("flash channel") {
            if let Some(v) = parse_u32_after_colon(line) {
                report.channels = Some(v);
                report.observations.push(obs(
                    name,
                    line_span(line_no),
                    None,
                    v.to_string(),
                    None,
                    "topology.channels",
                    Method::ToolText,
                    &format!("{family}.flash_channel"),
                    ObservationState::Reported,
                    None,
                ));
            }
            continue;
        }
        if lower.starts_with("flash ce") {
            if let Some(v) = parse_u32_after_colon(line) {
                *total_ce = Some(v);
                report.observations.push(obs(
                    name,
                    line_span(line_no),
                    None,
                    v.to_string(),
                    None,
                    "topology.ce_total",
                    Method::ToolText,
                    &format!("{family}.flash_ce"),
                    ObservationState::Reported,
                    None,
                ));
            }
            continue;
        }
        if lower.contains("die per ce") || lower.contains("dies per ce") {
            if let Some(v) = parse_u32_after_colon(line) {
                report.dies_per_ce = Some(v);
                report.observations.push(obs(
                    name,
                    line_span(line_no),
                    None,
                    v.to_string(),
                    None,
                    "topology.dies_per_ce",
                    Method::ToolText,
                    &format!("{family}.die_per_ce"),
                    ObservationState::Reported,
                    None,
                ));
            }
            continue;
        }
        if lower.starts_with("flash ce mask") {
            if let Some(v) = after_colon(line) {
                report.observations.push(obs(
                    name,
                    line_span(line_no),
                    None,
                    v.to_string(),
                    None,
                    "topology.ce_mask",
                    Method::ToolText,
                    &format!("{family}.ce_mask"),
                    ObservationState::Reported,
                    None,
                ));
            }
            continue;
        }
        if lower.contains("dram") {
            if let Some(v) = first_number(line) {
                let unit = if lower.contains("mb") { "MB" } else if lower.contains("gb") { "GB" } else { "MB" };
                report.observations.push(obs(
                    name,
                    line_span(line_no),
                    None,
                    line.to_string(),
                    Some(unit),
                    "memory.dram",
                    Method::ToolText,
                    &format!("{family}.dram"),
                    ObservationState::Reported,
                    None,
                ));
                let _ = v;
            }
            continue;
        }
        if is_ppg && (lower.contains("onfi") || lower.contains("part")) {
            report.observations.push(obs(
                name,
                line_span(line_no),
                None,
                line.to_string(),
                None,
                "nand.ppg",
                Method::ToolText,
                "ppg.onfi_part",
                ObservationState::Reported,
                None,
            ));
            continue;
        }
        // Part label, e.g. Micron 232L(B58R) TLC ... Preserve separately.
        // Prefixed ID rows are handled first so a delimited suffix such as
        // " - Micron ..." does not hide the byte evidence on the same line.
        if let Some(colon) = line.find(':') {
            let prefix_raw = &line[..colon];
            let prefix = prefix_raw.trim();
            let prefix_lower = prefix.to_ascii_lowercase();
            let value = line[colon + 1..].trim();
            let pb = prefix.as_bytes();
            let prefix_is_ascii = prefix.is_ascii();

            // Byte-safe, ASCII-only prefix grammar. Non-ASCII prefixes are
            // rejected without slicing at a non-character boundary.
            let is_bank = prefix_is_ascii
                && pb.len() > 4
                && pb[0..4].eq_ignore_ascii_case(b"bank")
                && pb[4..].iter().all(|b| b.is_ascii_digit());
            let is_ch = if prefix_is_ascii && pb.len() >= 6 && pb[0..2].eq_ignore_ascii_case(b"ch") {
                let mut i = 2usize;
                let digit_start = i;
                while i < pb.len() && pb[i].is_ascii_digit() {
                    i += 1;
                }
                if i == digit_start {
                    false
                } else if i + 2 <= pb.len() && pb[i..i + 2].eq_ignore_ascii_case(b"ce") {
                    i += 2;
                    let digit_start = i;
                    while i < pb.len() && pb[i].is_ascii_digit() {
                        i += 1;
                    }
                    i > digit_start && i == pb.len()
                } else {
                    false
                }
            } else {
                false
            };
            let is_flashid = prefix_lower == "flashid";
            let is_did = prefix_lower == "did";

            if is_bank {
                if in_defects {
                    // Defect-section BankNN rows are counters, never IDs,
                    // including malformed counters.
                    let toks = split_tokens(value);
                    if toks.len() == 4 && toks.iter().all(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())) {
                        report.observations.push(obs(
                            name,
                            line_span(line_no),
                            None,
                            toks.join(","),
                            Some("count"),
                            &format!("defect.{}", prefix_lower),
                            Method::ToolText,
                            &format!("{family}.defect.bank"),
                            ObservationState::Reported,
                            None,
                        ));
                    } else {
                        report.observations.push(obs(
                            name,
                            line_span(line_no),
                            None,
                            value.to_string(),
                            Some("count"),
                            &format!("defect.{}", prefix_lower),
                            Method::ToolText,
                            &format!("{family}.defect.bank"),
                            ObservationState::Conflict,
                            Some(UnknownReason::Malformed),
                        ));
                        report.limitations.push(format!(
                            "{name} line {line_no}: defect row for {prefix} has {} values, expected 4",
                            toks.len()
                        ));
                    }
                    continue;
                }
                let (id_part, suffix) = match value.split_once(" - ") {
                    Some((before, after)) => (before.trim(), Some(after.trim())),
                    None => (value, None),
                };
                if let Some(bytes_id) = parse_hex_tokens(id_part) {
                    handle_id(report, name, line_span(line_no), prefix, &bytes_id, family, primary_id, primary_len);
                    if let Some(suffix) = suffix {
                        if !suffix.is_empty() {
                            report.observations.push(obs(
                                name,
                                line_span(line_no),
                                None,
                                suffix.to_string(),
                                None,
                                "nand.part_label",
                                Method::ToolText,
                                &format!("{family}.nand_part_label"),
                                ObservationState::Reported,
                                None,
                            ));
                        }
                    }
                }
                continue;
            }
            if is_ch || is_flashid || is_did {
                let display_prefix = if is_flashid {
                    "FlashID"
                } else if is_did {
                    "DID"
                } else {
                    prefix
                };
                let (id_part, suffix) = match value.split_once(" - ") {
                    Some((before, after)) => (before.trim(), Some(after.trim())),
                    None => (value, None),
                };
                if let Some(bytes_id) = parse_hex_tokens(id_part) {
                    handle_id(report, name, line_span(line_no), display_prefix, &bytes_id, family, primary_id, primary_len);
                    if let Some(suffix) = suffix {
                        if !suffix.is_empty() {
                            report.observations.push(obs(
                                name,
                                line_span(line_no),
                                None,
                                suffix.to_string(),
                                None,
                                "nand.part_label",
                                Method::ToolText,
                                &format!("{family}.nand_part_label"),
                                ObservationState::Reported,
                                None,
                            ));
                        }
                    }
                }
                continue;
            }
        }

        if is_ppg && (lower.contains("onfi") || lower.contains("part")) {
            report.observations.push(obs(
                name,
                line_span(line_no),
                None,
                line.to_string(),
                None,
                "nand.ppg",
                Method::ToolText,
                "ppg.onfi_part",
                ObservationState::Reported,
                None,
            ));
            continue;
        }
        // Bare ID line: 6, 7 or 8 hex tokens, no colon, comma- or
        // whitespace-separated, optionally followed by " - <part label>".
        // All ID tokens must be valid bytes.
        if !line.contains(':') {
            let (id_part, suffix) = match line.split_once(" - ") {
                Some((before, after)) => (before.trim(), Some(after.trim())),
                None => (line, None),
            };
            if let Some(bytes_id) = parse_hex_tokens(id_part) {
                if [6usize, 7, 8].contains(&bytes_id.len()) {
                    handle_id(report, name, line_span(line_no), "BareID", &bytes_id, family, primary_id, primary_len);
                    if let Some(suffix) = suffix {
                        if !suffix.is_empty() {
                            report.observations.push(obs(
                                name,
                                line_span(line_no),
                                None,
                                suffix.to_string(),
                                None,
                                "nand.part_label",
                                Method::ToolText,
                                &format!("{family}.nand_part_label"),
                                ObservationState::Reported,
                                None,
                            ));
                        }
                    }
                    continue;
                }
            }
        }
        if lower.contains("micron") || lower.contains("tlc") || lower.contains("qlc") {
            report.observations.push(obs(
                name,
                line_span(line_no),
                None,
                line.to_string(),
                None,
                "nand.part_label",
                Method::ToolText,
                &format!("{family}.nand_part_label"),
                ObservationState::Reported,
                None,
            ));
            continue;
        }
    }
}

fn handle_id(
    report: &mut DriveReport,
    artifact: &str,
    span: Option<(usize, usize)>,
    prefix: &str,
    bytes_id: &[u8],
    family: &str,
    primary_id: &mut Option<Vec<u8>>,
    primary_len: &mut Option<usize>,
) {
    let hex = hex_encode(bytes_id);
    if prefix.to_ascii_lowercase().starts_with("bank") && family == "phison" && bytes_id.len() != 8 {
        if primary_id.is_none() {
            *primary_id = Some(bytes_id.to_vec());
            *primary_len = Some(bytes_id.len());
            report.nand_id_hex = Some(hex.clone());
            report.nand_id_length = Some(bytes_id.len());
        }
        report.observations.push(obs(
            artifact,
            span,
            None,
            hex,
            Some("bytes"),
            &format!("nand_id.{}", prefix.to_ascii_lowercase()),
            Method::ToolText,
            &format!("{family}.nand_id"),
            ObservationState::Conflict,
            Some(UnknownReason::Malformed),
        ));
        report.limitations.push(format!(
            "{artifact} {}: Bank ID width {} is not 8; preserved as-is, not padded",
            span.map(|s| s.0.to_string()).unwrap_or_default(),
            bytes_id.len()
        ));
        return;
    }
    if ![6usize, 7, 8].contains(&bytes_id.len()) {
        report.observations.push(obs(
            artifact,
            span,
            None,
            hex,
            Some("bytes"),
            &format!("nand_id.{}", prefix.to_ascii_lowercase()),
            Method::ToolText,
            &format!("{family}.nand_id"),
            ObservationState::Conflict,
            Some(UnknownReason::Malformed),
        ));
        report.limitations.push(format!(
            "{artifact} {}: ID width {} is not 6, 7 or 8",
            span.map(|s| s.0.to_string()).unwrap_or_default(),
            bytes_id.len()
        ));
        return;
    }
    if primary_id.is_none() {
        *primary_id = Some(bytes_id.to_vec());
        *primary_len = Some(bytes_id.len());
        report.nand_id_hex = Some(hex.clone());
        report.nand_id_length = Some(bytes_id.len());
    } else if let Some(p) = primary_id {
        if p.len() != bytes_id.len() {
            // Six-byte prefix must not be padded into an eight-byte claim.
            report.limitations.push(format!(
                "{artifact}: ID width {} differs from primary width {}; preserved separately",
                bytes_id.len(),
                p.len()
            ));
        }
    }
    report.observations.push(obs(
        artifact,
        span,
        None,
        hex,
        Some("bytes"),
        &format!("nand_id.{}", prefix.to_ascii_lowercase()),
        Method::ToolText,
        &format!("{family}.nand_id"),
        ObservationState::Reported,
        None,
    ));
}

fn ascii_trimmed(bytes: &[u8], start: usize, end: usize) -> String {
    String::from_utf8_lossy(&bytes[start..end])
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string()
}

fn parse_sm2262_binary(
    report: &mut DriveReport,
    name: &str,
    bytes: &[u8],
    primary_id: &Option<Vec<u8>>,
) {
    if report.controller.is_none() {
        report.controller = Some(ascii_trimmed(bytes, 0x1F0, 0x1F8));
    }
    if report.controller_firmware.is_none() {
        report.controller_firmware = Some(ascii_trimmed(bytes, 0x1F8, 0x200));
    }
    report.channels = Some(u32::from(bytes[0x418].count_ones()));
    report.ces_per_channel = Some(u32::from(bytes[0x419].count_ones()));

    report.observations.push(obs(
        name,
        None,
        Some((0x500, 0x510)),
        ascii_trimmed(bytes, 0x500, 0x510),
        None,
        "smi.rom_version",
        Method::ToolBinary,
        "smi.rom_version",
        ObservationState::Reported,
        None,
    ));

    let dram_type = match (bytes[0x40E] >> 3) & 0x03 {
        0 => Some("DDR4"),
        1 => Some("DDR3"),
        _ => None,
    };
    let dram_vendor = match bytes[0x40F] & 0x0F {
        2 => Some("Samsung"),
        6 => Some("Micron"),
        _ => None,
    };
    for (scope, start, value) in [("smi.dram.type", 0x40E, dram_type), ("smi.dram.vendor", 0x40F, dram_vendor)] {
        let Some(value) = value else { continue };
        report.observations.push(obs(
            name,
            None,
            Some((start, start + 1)),
            value.to_string(),
            None,
            scope,
            Method::ToolBinary,
            scope,
            ObservationState::Reported,
            None,
        ));
    }

    for start in (0x30usize..0x130).step_by(8) {
        let chunk = &bytes[start..start + 8];
        if chunk.iter().all(|b| *b == 0x00) {
            continue;
        }
        let hex = hex_encode(chunk);
        let state = match primary_id {
            Some(p) if *p != chunk.to_vec() => ObservationState::Conflict,
            _ => ObservationState::Observed,
        };
        report.observations.push(obs(
            name,
            None,
            Some((start as u64, (start + 8) as u64)),
            hex,
            Some("bytes"),
            "nand_id.binary",
            Method::ToolBinary,
            "binary.eight_byte_id",
            state,
            if state == ObservationState::Conflict { Some(UnknownReason::Partial) } else { None },
        ));
    }
}

fn parse_binary_artifact(
    report: &mut DriveReport,
    name: &str,
    bytes: &[u8],
    primary_id: &Option<Vec<u8>>,
) {
    if bytes.len() == 2048 && &bytes[0x1F0..0x1F6] == b"SM2262" && &bytes[0x400..0x40A] == b"SM2262PARA" {
        parse_sm2262_binary(report, name, bytes, primary_id);
        return;
    }
    if bytes.len() % 8 != 0 {
        report.limitations.push(format!(
            "{name}: binary length {} is not a multiple of 8; parsed {} complete entries",
            bytes.len(),
            bytes.len() / 8
        ));
    }
    let all_empty = !bytes.is_empty()
        && bytes.len() % 8 == 0
        && bytes.chunks_exact(8).all(|chunk| chunk.iter().all(|b| *b == 0x00));
    for (i, chunk) in bytes.chunks_exact(8).enumerate() {
        if chunk.iter().all(|b| *b == 0x00) {
            continue;
        }
        let hex = hex_encode(chunk);
        let state = match primary_id {
            Some(p) if *p != chunk.to_vec() => ObservationState::Conflict,
            _ => ObservationState::Observed,
        };
        let scope = if chunk.iter().all(|b| *b == 0xFF) {
            "nand_id.binary.placeholder"
        } else {
            "nand_id.binary"
        };
        report.observations.push(obs(
            name,
            None,
            Some(((i * 8) as u64, ((i + 1) * 8) as u64)),
            hex,
            Some("bytes"),
            scope,
            Method::ToolBinary,
            "binary.eight_byte_id",
            state,
            if state == ObservationState::Conflict { Some(UnknownReason::Partial) } else { None },
        ));
    }
    if all_empty {
        report.limitations.push(format!(
            "{name}: NAND ID block unavailable: all {} eight-byte slots are empty (0x00); no populated slots",
            bytes.len() / 8
        ));
    }
}

pub fn parse(capture_id: &str, artifacts: &[(String, Vec<u8>)]) -> DriveReport {
    let mut report = DriveReport::empty(capture_id.to_string());
    let mut total_ce: Option<u32> = None;
    let mut primary_id: Option<Vec<u8>> = None;
    let mut primary_len: Option<usize> = None;
    let mut saw_phison_text = false;
    let mut saw_ppg = false;

    for (name, bytes) in artifacts {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".bin") {
            parse_binary_artifact(&mut report, name, bytes, &primary_id);
        } else {
            if lower.contains("phison") {
                saw_phison_text = true;
            }
            if lower.contains("ppg") {
                saw_ppg = true;
            }
            parse_text_artifact(&mut report, name, bytes, &mut total_ce, &mut primary_id, &mut primary_len);
            if report.controller.as_deref().is_none_or(|known| known == "Unknown" || known.bytes().all(|b| b.is_ascii_digit())) {
                if let Some(found) = controller_from_text(&String::from_utf8_lossy(bytes)) {
                    report.controller = Some(found);
                }
            }
        }
    }

    if saw_phison_text && !saw_ppg {
        report.limitations.push("parameter page unavailable: no *_ppg.txt artifact in capture".to_string());
        report.observations.push(obs(
            "phison_nvme_flash_id.txt",
            None,
            None,
            String::new(),
            None,
            "nand.ppg",
            Method::ToolText,
            "phison.ppg_missing",
            ObservationState::Unknown,
            Some(UnknownReason::Partial),
        ));
    }
    if report.channels.is_some() && total_ce.is_some() {
        let ch = report.channels.unwrap();
        let total = total_ce.unwrap();
        if ch != 0 && total % ch == 0 {
            report.ces_per_channel = Some(total / ch);
        } else if ch != 0 {
            report.limitations.push(format!(
                "CE total {total} is not divisible by channels {ch}; ces_per_channel not derived"
            ));
        }
    }
    if let (Some(total), Some(dies)) = (total_ce, report.dies_per_ce) {
        report.derived_die_count = Some(total.saturating_mul(dies));
    }
    let _ = primary_len;
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn txt(s: &str) -> (String, Vec<u8>) {
        ("phison_nvme_flash_id.txt".to_string(), s.as_bytes().to_vec())
    }

    fn e26_text() -> String {
        let mut lines: Vec<String> = (0..12).map(|i| format!("filler {}", i + 1)).collect();
        lines.push("Bank00: 2C E3 89 32 E8 30 12 00".to_string());
        while lines.len() < 48 {
            lines.push("filler".to_string());
        }
        lines.push("Defects Early Read Prog Erase".to_string());
        lines.push("Bank00: 103 0 0 0".to_string());
        lines.join("\n")
    }

    #[test]
    fn e26_line_numbers_and_defect_scope() {
        let mut artifacts = vec![txt(&e26_text())];
        artifacts.push(("phison_nvme_flash_id_ppg.txt".to_string(), b"ONFI Micron B58R".to_vec()));
        let r = parse("cap-1", &artifacts);
        assert!(r.observations.iter().any(|o| o.line_span == Some((13, 13)) && o.scope == "nand_id.bank00"));
        assert!(r.observations.iter().any(|o| o.line_span == Some((50, 50)) && o.scope == "defect.bank00" && o.original_value == "103,0,0,0"));
        assert_eq!(r.nand_id_hex.as_deref(), Some("2CE38932E8301200"));
        assert_eq!(r.nand_id_length, Some(8));
    }

    #[test]
    fn e26_topology_and_derived_dies() {
        let text = "Controller : PS5026-E26\nFlash Channel : 8\nFlash CE : 16\nDie per CE : 2\nDRAM Size,MB : 2048\n";
        let r = parse("cap-2", &[txt(text)]);
        assert_eq!(r.controller.as_deref(), Some("PS5026-E26"));
        assert_eq!(r.channels, Some(8));
        assert_eq!(r.ces_per_channel, Some(2));
        assert_eq!(r.dies_per_ce, Some(2));
        assert_eq!(r.derived_die_count, Some(32));
        assert!(r.observations.iter().any(|o| o.scope == "memory.dram"));
    }

    #[test]
    fn sixteen_banks_and_binary_match() {
        let mut lines = Vec::new();
        for i in 0..16 {
            lines.push(format!("Bank{:02}: 0x2c,0xe3,0x89,0x32,0xe8,0x30,0x12,0x0", i));
        }
        let mut bin = Vec::new();
        for _ in 0..16 {
            bin.extend_from_slice(&[0x2C, 0xE3, 0x89, 0x32, 0xE8, 0x30, 0x12, 0x00]);
        }
        let r = parse("cap-3", &[
            txt(&lines.join("\n")),
            ("e12_fid.bin".to_string(), bin),
        ]);
        assert_eq!(r.observations.iter().filter(|o| o.rule_id.ends_with("nand_id")).count(), 16);
        assert_eq!(r.observations.iter().filter(|o| o.scope == "nand_id.binary").count(), 16);
        assert!(!r.observations.iter().any(|o| o.state == ObservationState::Conflict));
    }

    #[test]
    fn binary_one_byte_change_is_conflict() {
        let mut bin = vec![0x2C, 0xE3, 0x89, 0x32, 0xE8, 0x30, 0x12, 0x00];
        bin[0] = 0x2D;
        let r = parse("cap-4", &[txt("Bank00: 2C E3 89 32 E8 30 12 00\n"), ("e12_fid.bin".to_string(), bin)]);
        assert!(r.observations.iter().any(|o| o.scope == "nand_id.binary" && o.state == ObservationState::Conflict));
    }

    #[test]
    fn truncated_row_is_malformed_not_padded() {
        let r = parse("cap-5", &[txt("Bank00: 2C E3 89 32 E8 30 12\n")]);
        assert!(r.observations.iter().any(|o| o.state == ObservationState::Conflict && o.unknown_reason == Some(UnknownReason::Malformed)));
        assert_eq!(r.nand_id_length, Some(7));
    }

    #[test]
    fn six_byte_innogrit_and_flashid_widths_preserved() {
        let r = parse("cap-6", &[(
            "innogrit_nvme_flash_id.txt".to_string(),
            b"Ctrl : InnoGrit\nBank00: 2C C3 08 32 EA 30\nFlashID: 2C C3 08 32 EA 30 00 00\n".to_vec(),
        )]);
        assert!(r.observations.iter().any(|o| o.original_value == "2CC30832EA30"));
        assert!(r.observations.iter().any(|o| o.original_value == "2CC30832EA300000"));
        assert_eq!(r.nand_id_length, Some(6));
    }

    #[test]
    fn maxio_ch_ce_width_seven() {
        let r = parse("cap-7", &[(
            "maxio_nvme_fid.txt".to_string(),
            b"MAP1602\nCh0CE1: 2C 3C 00 32 8A 30 00\n".to_vec(),
        )]);
        assert!(r.observations.iter().any(|o| o.scope == "nand_id.ch0ce1" && o.original_value == "2C3C00328A3000"));
    }

    #[test]
    fn a_controller_named_only_inside_another_line_is_found() {
        let controller = |text: &str| parse("cap-9", &[("import.txt".to_string(), text.as_bytes().to_vec())]).controller;
        for (text, name) in [
            ("Fw Str  : [REALTEK_RL6447V9002s40_p_tB27AV] []\n", "Realtek RL6447"),
            ("Ctrl/DID: 5216\n", "InnoGrit IG5216"),
            ("Firmware id string[2D0]: MKSSD_400000000003250000,Jun 20 2018,15:56:55,MK8215,DCMFCAF1\n", "MK8215"),
            ("From smart : [JMF670] [10009201501]\nFirmware id string[300]: JMSSD_302137_S,Jul  2 2015,18:22:46,670A,51J4DG,0700,M_OI\n", "JMF670"),
            ("Firmware id string[300]: JMSSD_302137_S,Jul  2 2015,18:22:46,670A,51J4DG\n", "JMF670"),
            ("Firmware id string[2D0]: MKSSD_200000000078720122,Dec 29 2020,16:41:12,MA1102,DB1NCV3C\n", "MAS1102"),
            ("Firmware id string[1C0]: MKSSD_501003000027890000,Nov 28 2020,10:14:37,MAP1002,JQYOCDLC\nController             : Unknown\n", "MAP1002"),
            ("Firmware id string[300]: JMSSD_1000920370103363,Aug  6 2014,17:41:38,608A,CDBDCADA02\nController             : JMF608\n", "JMF608"),
            ("Firmware id string[008]: \nController             : Unknown\n", "Unknown"),
        ] {
            assert_eq!(controller(text).as_deref(), Some(name), "{text}");
        }
        assert_eq!(controller("Fw Str  : [REALTEK_RL]\nFrom smart : [HIKVISION] []\nFirmware id string: \u{e9}\u{e9}\u{e9},\u{e9}\u{e9}\u{e9}\n"), None);
    }

    #[test]
    fn missing_ppg_is_unavailable() {
        let r = parse("cap-8", &[txt("Controller : PS5026-E26\n")]);
        assert!(r.limitations.iter().any(|l| l.contains("parameter page unavailable")));
    }
}
