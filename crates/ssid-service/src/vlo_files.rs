//! Decoder for the files one VLO Phison run saves next to its report. Offline only: it reads bytes the
//! user picked and never opens a drive. Layouts cover the PS5018 (e12_*) and PS5027 (e13_*) outputs.

use crate::{do_ps_system, err, imported_components, le_u16, le_u32, maker_hint, nvme_smart, parse_byte_array};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

const BAD_BLOCK: u32 = 0xFFFF_FFFE;
const NO_BLOCK: u32 = 0xFFFF_FFFF;
const PLANES: usize = 4;

type Files = BTreeMap<String, Vec<u8>>;
type Defects = [u32; 4];

fn ascii(bytes: &[u8]) -> Option<String> {
    let text: String = bytes.iter().map(|b| if b.is_ascii_graphic() || *b == b' ' { *b as char } else { ' ' }).collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// CRC-16 from the ONFI parameter page: polynomial 8005h, initial value 4F4Eh, over bytes 0 to 253.
fn onfi_crc(page: &[u8]) -> u16 {
    page[..254].iter().fold(0x4F4E, |crc, byte| {
        (0..8).fold(crc ^ (u16::from(*byte) << 8), |c, _| if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 })
    })
}

fn onfi_part(page: &[u8]) -> Option<Value> {
    if page.len() < 256 || &page[..4] != b"ONFI" || le_u16(page, 254)? != onfi_crc(page) {
        return None;
    }
    let cycles = u64::from(page[105]) * 10u64.checked_pow(u32::from(page[106]))?;
    Some(json!({
        "maker": ascii(&page[32..44]),
        "part": ascii(&page[44..64]),
        "pageBytes": le_u32(page, 80),
        "spareBytes": le_u16(page, 84),
        "enduranceCycles": cycles,
    }))
}

/// Records of four 16-bit counters: early, read, program, erase. An all-FF record ends the table.
fn defect_records(bytes: &[u8]) -> Vec<Defects> {
    bytes
        .chunks_exact(8)
        .map(|record| [0, 2, 4, 6].map(|offset| u32::from(u16::from_le_bytes([record[offset], record[offset + 1]]))))
        .take_while(|record| record.iter().any(|count| *count != 0xFFFF))
        .collect()
}

fn totals(records: &[Defects]) -> Defects {
    records.iter().fold([0; 4], |mut sum, record| {
        for (total, count) in sum.iter_mut().zip(record) {
            *total += count;
        }
        sum
    })
}

fn summary(counts: &[u32]) -> Value {
    let (Some(min), Some(max)) = (counts.iter().min(), counts.iter().max()) else { return Value::Null };
    let sum: u64 = counts.iter().map(|count| u64::from(*count)).sum();
    let width = max / 24 + 1;
    let mut bins = vec![0u32; (max / width + 1) as usize];
    for count in counts {
        bins[(count / width) as usize] += 1;
    }
    json!({
        "blocks": counts.len(),
        "average": (sum as f64 / counts.len() as f64 * 10.0).round() / 10.0,
        "min": min,
        "max": max,
        "zero": counts.iter().filter(|count| **count == 0).count(),
        "binWidth": width,
        "bins": bins,
    })
}

/// PS5018: one file per chip enable, one 32-bit count per block.
fn erase_by_block(files: &Files, chip_enables: usize, blocks: usize, used: &mut HashSet<String>, problems: &mut Vec<String>) -> (Value, Vec<u32>) {
    let mut grid: Vec<Vec<i64>> = Vec::new();
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    for ce in 0..chip_enables {
        let name = format!("e12_ec_{ce:02x}.bin");
        let Some(bytes) = files.get(&name) else { break };
        let counts: Vec<u32> = bytes.chunks_exact(4).take(blocks).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        if counts.len() != blocks || counts.iter().any(|count| *count == NO_BLOCK || (*count > 1_000_000 && *count != BAD_BLOCK)) {
            problems.push(format!("{name} does not fit this drive's block count, so erase counts are left out."));
            return (Value::Null, Vec::new());
        }
        used.insert(name);
        good.extend(counts.iter().filter(|count| **count != BAD_BLOCK));
        bad.push(counts.iter().filter(|count| **count == BAD_BLOCK).count() as u32);
        grid.push(counts.iter().map(|count| if *count == BAD_BLOCK { -1 } else { i64::from(*count) }).collect());
    }
    if grid.is_empty() {
        return (Value::Null, bad);
    }
    if grid.len() < chip_enables {
        problems.push(format!("Erase counts were found for {} of {chip_enables} chip enables.", grid.len()));
    }
    let mut value = summary(&good);
    if !value.is_null() {
        value["unit"] = json!("block");
        value["grid"] = json!(grid);
        value["expectedBlocks"] = json!(chip_enables * blocks);
    }
    (value, bad)
}

/// PS5027: one count per super block in the upper half of each 32-bit entry. The tool's second read can
/// return the start of the table again, so a tail that repeats the start is dropped.
fn erase_by_super_block(bytes: &[u8], super_blocks: usize, limitations: &mut Vec<String>) -> Value {
    let (page, tail) = bytes.split_at(bytes.len().min(4096));
    let bytes = if !tail.is_empty() && page.starts_with(tail) { page } else { bytes };
    let entries: Vec<(u16, u16)> = bytes.chunks_exact(4).take(super_blocks).map(|e| (u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[2], e[3]]))).collect();
    let counts: Vec<u32> = entries.iter().map(|entry| u32::from(entry.1)).collect();
    let mut value = summary(&counts);
    if value.is_null() {
        return value;
    }
    if counts.len() < super_blocks {
        limitations.push(format!("VLO saved erase counts for {} of {super_blocks} super blocks. The rest are not in its file.", counts.len()));
    }
    let flagged = entries.iter().filter(|entry| entry.0 != 0).count();
    if flagged > 0 {
        limitations.push(format!("{flagged} super blocks carry a marker whose meaning is not known."));
    }
    value["unit"] = json!("super block");
    value["expectedBlocks"] = json!(super_blocks);
    value
}

fn remapped_blocks(text: &str) -> Option<usize> {
    text.contains("Remap table").then(|| {
        text.lines()
            .filter(|line| {
                let numbers: Vec<Option<u32>> = line.trim().split(['\t', '<', '-']).filter(|part| !part.is_empty()).map(|part| part.parse().ok()).collect();
                line.contains("<-") && numbers.len() == 3 && numbers.iter().all(Option::is_some) && numbers.iter().any(|n| *n != Some(0))
            })
            .count()
    })
}

pub(crate) fn do_vlo_files(request: &Value) -> Value {
    let Some(list) = request.get("files").and_then(Value::as_array).filter(|list| (1..=600).contains(&list.len())) else {
        return err("vlo_files needs between 1 and 600 files");
    };
    let mut files = Files::new();
    for entry in list {
        let (Some(name), Some(data)) = (entry.get("name").and_then(Value::as_str), parse_byte_array(entry, "data")) else {
            return err("vlo_files entries need a name and bytes");
        };
        if data.len() > 1024 * 1024 {
            return err("a VLO file is larger than 1 MiB");
        }
        if files.insert(name.to_ascii_lowercase(), data).is_some() {
            return err("Two files have the same name. Choose the files of one run only.");
        }
    }
    let Some(page) = files.get("e12_sysinfo.bin") else {
        return err("e12_sysinfo.bin is missing. Choose every file from the VLO run's folder.");
    };
    let components = do_ps_system(&json!({"page": page}));
    if components["ok"] != json!(true) {
        return components;
    }
    let mut used: HashSet<String> = HashSet::from(["e12_sysinfo.bin".to_string()]);
    let (mut problems, mut limitations) = (Vec::new(), Vec::new());
    let e18 = components["controller"] == json!("PS5018-E18");
    let prefix = if e18 { "e12" } else { "e13" };
    let number = |value: &Value| value.as_u64().unwrap_or(0) as usize;
    let chip_enables = number(&components["channels"]) * number(&components["ces_per_channel"]);
    let dies = number(&components["dies_per_ce"]).max(1);
    let blocks = number(&components["settings"][if e18 { "blocksPerCe" } else { "eraseTableBlocks" }]);
    let mut take = |name: &str, length_ok: fn(usize) -> bool| -> Option<&Vec<u8>> {
        let bytes = files.get(name).filter(|bytes| length_ok(bytes.len()))?;
        used.insert(name.to_string());
        Some(bytes)
    };

    let identify = take("nvme_id.bin", |n| n == 4096);
    let smart = take("nvme_smart.bin", |n| n >= 512).filter(|log| log[..512].iter().any(|b| *b != 0)).map(|log| nvme_smart(&log[..512]));
    let part = if e18 { take("e12_fid2.bin", |n| n >= 256).and_then(|page| onfi_part(page)) } else { None };
    let ids: Vec<&[u8]> = take(&format!("{prefix}_fid.bin"), |n| n % 8 == 0)
        .map(|bytes| bytes.chunks_exact(8).filter(|id| !matches!(id[0], 0 | 0xFF)).collect())
        .unwrap_or_default();
    let by_ce = take(&format!("{prefix}_bbc_ce.bin"), |n| n % 8 == 0).map(|bytes| defect_records(bytes).into_iter().take(chip_enables).collect::<Vec<_>>());
    let by_plane = take(&format!("{prefix}_bbc_plane.bin"), |n| n % 8 == 0)
        .map(|bytes| defect_records(bytes).into_iter().take(chip_enables * dies * PLANES).collect::<Vec<_>>());
    let super_block_file = if e18 { None } else { take("e13_ec.bin", |n| n % 4 == 0) };
    let report = take("phison_nvme_flash_id.txt", |n| n > 0).map(|text| imported_components(&json!({"text": String::from_utf8_lossy(text)})));
    let remapped = take("phison_e13_flash_id_bb.txt", |n| n > 0).and_then(|text| remapped_blocks(&String::from_utf8_lossy(text)));

    let hex = |id: &[u8]| id.iter().map(|b| format!("{b:02X}")).collect::<String>();
    if !ids.is_empty() && ids.len() != chip_enables {
        problems.push(format!("The flash ID file lists {} chip enables, but the controller reports {chip_enables}.", ids.len()));
    }
    if ids.iter().any(|id| maker_hint(id[0]) != components["settings"]["nandMaker"].as_str()) {
        problems.push("The flash ID file and the controller page name different NAND makers.".to_string());
    }
    let labels: Vec<Value> = report.as_ref().and_then(|r| r["labels"].as_array().cloned()).unwrap_or_default();
    if let Some(rows) = report.as_ref().and_then(|r| r["nand"].as_array()) {
        let same = rows.len() == ids.len() && rows.iter().zip(&ids).all(|(row, id)| row["hex"].as_str() == Some(hex(id).as_str()));
        if !rows.is_empty() && !ids.is_empty() && !same {
            problems.push("The text report and the flash ID file list different flash IDs.".to_string());
        }
    }

    let (erase, marked_bad) = match super_block_file {
        Some(bytes) => (erase_by_super_block(bytes, blocks / dies, &mut limitations), Vec::new()),
        None if e18 => erase_by_block(&files, chip_enables, blocks, &mut used, &mut problems),
        None => (Value::Null, Vec::new()),
    };
    let sum = |record: &Defects| record.iter().sum::<u32>();
    if let Some(records) = &by_ce {
        if records.len() != chip_enables {
            problems.push(format!("Bad block totals were found for {} of {chip_enables} chip enables.", records.len()));
        }
        if marked_bad.iter().zip(records).any(|(marked, record)| *marked != sum(record)) {
            problems.push("The erase count files and the bad block totals disagree. They may come from different runs.".to_string());
        }
        if let Some(planes) = &by_plane {
            let covered = planes.len() / (dies * PLANES);
            if planes.chunks_exact(dies * PLANES).zip(records).any(|(group, record)| totals(group) != *record) {
                problems.push("The bad blocks per plane do not add up to the totals per chip enable.".to_string());
            } else if covered < records.len() {
                limitations.push(format!("VLO saved bad blocks per plane for {covered} of {} chip enables.", records.len()));
            }
        }
    }
    let bad_blocks = by_ce.as_ref().filter(|records| !records.is_empty()).map(|records| {
        let total = totals(records);
        json!({
            "total": sum(&total), "early": total[0], "later": total[1] + total[2] + total[3],
            "byCe": records, "byPlane": by_plane, "planesPerCe": dies * PLANES, "remapped": remapped,
        })
    });
    let mut used: Vec<String> = used.into_iter().collect();
    used.sort();
    json!({
        "ok": true,
        "source": "vlo-files",
        "model": identify.and_then(|page| ascii(&page[24..64])),
        "driveFirmware": identify.and_then(|page| ascii(&page[64..72])),
        "components": components,
        "part": part,
        "labels": labels,
        "flashIds": ids.iter().enumerate().map(|(ce, id)| json!({"ce": ce, "hex": hex(id), "maker": maker_hint(id[0])})).collect::<Vec<_>>(),
        "badBlocks": bad_blocks,
        "eraseCounts": erase,
        "smart": smart,
        "problems": problems,
        "limitations": limitations,
        "usedFiles": used,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, data: Vec<u8>) -> Value {
        json!({"name": name, "data": data})
    }
    fn run(files: &[Value]) -> Value {
        crate::dispatch_value(json!({"op": "vlo_files", "files": files}))
    }
    fn records(rows: &[[u16; 4]]) -> Vec<u8> {
        rows.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
    }
    fn counts(values: &[u32], size: usize) -> Vec<u8> {
        values.iter().copied().chain(std::iter::repeat(NO_BLOCK)).take(size).flat_map(u32::to_le_bytes).collect()
    }
    /// Two channels with one chip enable each and four blocks per chip enable.
    fn e18_page() -> Vec<u8> {
        let mut page = vec![0u8; 4096];
        page[..16].copy_from_slice(&[2, 2, 1, 0x2C, 0, 0, 0, 0, 3, 0, 0x40, 0x08, 4, 0, 0, 1]);
        page[0x18] = 3;
        page[0x190..0x198].copy_from_slice(b"PS5018AA");
        page
    }
    fn e18_run() -> Vec<Value> {
        let id = [0x2C, 0xC3, 0x08, 0x32, 0xEA, 0x30, 0, 0];
        let mut fid = [id, id].concat();
        fid.resize(512, 0);
        vec![
            file("e12_sysinfo.bin", e18_page()),
            file("e12_fid.bin", fid),
            file("e12_ec_00.bin", counts(&[10, BAD_BLOCK, 0, 20], 6)),
            file("e12_ec_01.bin", counts(&[30, 40, 50, 60], 6)),
            file("e12_bbc_ce.bin", records(&[[1, 0, 0, 0], [0; 4], [0xFFFF; 4]])),
            file("e12_bbc_plane.bin", records(&[[0; 4], [1, 0, 0, 0], [0; 4], [0; 4], [0; 4], [0; 4], [0; 4], [0; 4]])),
            file("phison_nvme_flash_id.txt", b"Bank00: 0x2c,0xc3,0x8,0x32,0xea,0x30,0x0,0x0 - Micron\nBank01: 0x2c,0xc3,0x8,0x32,0xea,0x30,0x0,0x0 - Micron\n".to_vec()),
        ]
    }

    #[test]
    fn e18_files_give_erase_counts_and_bad_blocks() {
        let r = run(&e18_run());
        assert_eq!((&r["ok"], &r["problems"]), (&json!(true), &json!([])), "{r}");
        let e = &r["eraseCounts"];
        assert_eq!((&e["blocks"], &e["average"], &e["min"], &e["max"], &e["zero"]), (&json!(7), &json!(30.0), &json!(0), &json!(60), &json!(1)));
        assert_eq!(e["grid"], json!([[10, -1, 0, 20], [30, 40, 50, 60]]));
        assert_eq!(e["bins"].as_array().unwrap().iter().map(|b| b.as_u64().unwrap()).sum::<u64>(), 7);
        assert_eq!((&r["badBlocks"]["total"], &r["badBlocks"]["later"]), (&json!(1), &json!(0)));
        assert_eq!(r["flashIds"][1]["hex"], json!("2CC30832EA300000"));
    }

    #[test]
    fn e27t_super_blocks_do_not_follow_the_shown_block_count() {
        // The layout of a recorded E27T: 16 chip enables on 4 channels, 2 dies each, 2,430 pages and 7,320 blocks.
        let mut page = vec![0u8; 4096];
        page[..4].copy_from_slice(&[16, 4, 4, 0x98]);
        page[0x06] = 3;
        page[0x08..0x0A].copy_from_slice(&2430u16.to_le_bytes());
        page[0x0A..0x0C].copy_from_slice(&7320u16.to_le_bytes());
        page[0x0E] = 2;
        page[0x20..0x22].copy_from_slice(&[0xFF, 0xFF]);
        page[0x190..0x196].copy_from_slice(b"PS5027");
        let r = run(&[file("e12_sysinfo.bin", page.clone()), file("e13_ec.bin", vec![0u8; 4096])]);
        assert_eq!(r["eraseCounts"]["expectedBlocks"], json!(1215), "{r}");
        assert_eq!((&r["components"]["settings"]["blocksPerCe"], &r["components"]["settings"]["pagesPerBlock"]), (&json!(7320), &json!(2430)), "{r}");
    }

    #[test]
    fn files_from_another_run_are_called_out() {
        let mut files = e18_run();
        files[2] = file("e12_ec_00.bin", counts(&[10, 5, 0, 20], 6));
        assert_eq!(run(&files)["problems"].as_array().unwrap().len(), 1);
        files[2] = file("e12_ec_00.bin", counts(&[10, 5], 6));
        let r = run(&files);
        assert_eq!(r["eraseCounts"], Value::Null);
        assert!(r["problems"][0].as_str().unwrap().contains("e12_ec_00.bin"));
        files.remove(3);
        assert_eq!(run(&files[1..])["ok"], json!(false));
        files.push(files[0].clone());
        assert_eq!(run(&files)["ok"], json!(false));
    }

    #[test]
    fn super_block_table_drops_the_repeated_start() {
        let mut table: Vec<u8> = (0..1024u16).flat_map(|i| [if i == 5 { 4u16 } else { 0 }, 14 + i % 2]).flat_map(u16::to_le_bytes).collect();
        table.extend_from_within(..1024);
        let mut notes = Vec::new();
        let value = erase_by_super_block(&table, 1215, &mut notes);
        assert_eq!((&value["blocks"], &value["min"], &value["max"], &value["average"]), (&json!(1024), &json!(14), &json!(15), &json!(14.5)));
        assert_eq!(notes.len(), 2);
        assert!(notes[0].contains("1024 of 1215"));
    }

    #[test]
    fn remap_rows_skip_the_empty_padding() {
        assert_eq!(remapped_blocks("\nRemap table:\nCE\tBad<-Remap\n0\t968<-84\n8\t3106<-0\n0\t0<-0\n"), Some(2));
        assert_eq!(remapped_blocks("something else"), None);
    }

    #[test]
    fn onfi_page_needs_a_valid_checksum() {
        let mut page = vec![0u8; 256];
        page[..4].copy_from_slice(b"ONFI");
        page[32..38].copy_from_slice(b"MICRON");
        page[44..50].copy_from_slice(b"MT29F5");
        page[105..107].copy_from_slice(&[3, 3]);
        let crc = onfi_crc(&page).to_le_bytes();
        page[254..].copy_from_slice(&crc);
        let part = onfi_part(&page).unwrap();
        assert_eq!((&part["part"], &part["enduranceCycles"]), (&json!("MT29F5"), &json!(3000)));
        page[45] ^= 1;
        assert!(onfi_part(&page).is_none());
    }

    /// Decodes a saved VLO folder. Run with SSID_VLO_DIR and SSID_VLO_OUT set and `--ignored`.
    #[test]
    #[ignore = "needs a saved VLO folder"]
    fn prints_a_saved_folder() {
        let dir = std::env::var("SSID_VLO_DIR").expect("SSID_VLO_DIR");
        let files: Vec<Value> = std::fs::read_dir(dir).unwrap().flatten()
            .filter(|e| { let n = e.file_name().to_string_lossy().to_string(); n.ends_with(".bin") || n.ends_with(".txt") })
            .map(|e| file(&e.file_name().to_string_lossy(), std::fs::read(e.path()).unwrap())).collect();
        std::fs::write(std::env::var("SSID_VLO_OUT").expect("SSID_VLO_OUT"), run(&files).to_string()).unwrap();
    }
}
