//! The two pages SSID reads from a Phison controller: how its flash is laid out, and the flash's own ID. The controller gives a
//! page only right after a fixed request, and what else that request does in the drive is not known. So SSID never sends it by
//! itself: a check offers the button, and one press sends one request and one read.
use crate::press::{self, Pressed};
use crate::{CachedIdentity, PageRead};
use serde_json::{json, Value};
use std::cell::Cell;

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PsPage { Information, FlashId }

/// One step of a page read: the 12-byte SCSI command, the bytes sent (none for a read) and the transfer length.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct PsStep { pub cdb: [u8; 12], pub send: Option<Vec<u8>>, pub length: usize }

/// The fixed six steps. A 64-byte command block goes out first, then its data phase, then a 16-byte
/// completion comes back. The first command is a fixed request that the controller wants right before the page read: a fixed
/// number, its check value and 512 zero bytes. The controller's locked pages stay locked after it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ps_steps(page: PsPage) -> [PsStep; 6] {
    let block = |bytes: &[(usize, u8)]| { let mut block = vec![0u8; 64]; for (offset, value) in bytes { block[*offset] = *value; } block };
    let step = |stage: u8, send: Option<Vec<u8>>, length: usize| {
        let mut cdb = [0u8; 12];
        cdb[0] = if send.is_some() { 0xB5 } else { 0xA2 };
        cdb[1] = 0xFE;
        cdb[3] = stage;
        cdb[6..10].copy_from_slice(&(length as u32).to_be_bytes());
        PsStep { cdb, send, length }
    };
    let request = block(&[(0, 0xD0), (52, 0x6F), (53, 0xFE), (54, 0xEF), (55, 0xFA), (62, 0x91), (63, 0xD2)]);
    let read = match page {
        PsPage::Information => block(&[(0, 0xD2), (41, 0x04), (48, 0x80), (62, 0x72), (63, 0x09)]),
        PsPage::FlashId => block(&[(0, 0xD2), (41, 0x04), (48, 0xFF), (49, 0x02), (52, 0xC4), (62, 0xD5), (63, 0xC9)]),
    };
    [
        step(0xC0, Some(request), 64), step(0xC1, Some(vec![0u8; 512]), 512), step(0xC3, None, 16),
        step(0xC0, Some(read), 64), step(0xC2, None, 4096), step(0xC3, None, 16),
    ]
}

/// The completion's status word is its last two bytes, with the phase flag in bit 0. Other bytes may
/// carry a command number.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ps_completion_ok(completion: &[u8]) -> bool {
    completion.len() == 16 && u16::from_le_bytes([completion[14], completion[15]]) >> 1 == 0
}

/// Runs the steps of one page read. It stops at the first step that fails, and nothing is sent again.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ps_run(wanted: PsPage, mut send: impl FnMut(&PsStep) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let name = match wanted { PsPage::Information => "information", PsPage::FlashId => "flash ID" };
    let mut page = Vec::new();
    for step in ps_steps(wanted) {
        let data = send(&step)?;
        match step.length {
            16 if !ps_completion_ok(&data) => return Err(format!("The controller refused the {name} page read.")),
            4096 => page = data,
            _ => {}
        }
    }
    if page.len() != 4096 { return Err(format!("The controller's {name} page is incomplete.")); }
    Ok(page)
}

/// The same two commands `ps_steps` sends on Windows, as nvme-cli options. The last four bytes of each command block hold its
/// check value: the PS5018 refuses the pair without it.
#[cfg(target_os = "linux")]
pub fn linux_ps_options(page: PsPage) -> [Vec<String>; 2] {
    let read: &[&str] = match page {
        PsPage::Information => &["--opcode=0xd2", "--cdw10=1024", "--cdw12=0x80", "--data-len=4096", "--timeout=8000", "--read", "--cdw15=0x09720000"],
        PsPage::FlashId => &["--opcode=0xd2", "--cdw10=1024", "--cdw12=0x2ff", "--cdw13=0xc4", "--data-len=4096", "--timeout=8000", "--read", "--cdw15=0xc9d50000"],
    };
    [&["--opcode=0xd0", "--cdw13=0xfaeffe6f", "--data-len=512", "--timeout=8000", "--write", "--input-file=/dev/zero", "--cdw15=0xd2910000"], read].map(|options| options.iter().map(|option| option.to_string()).collect())
}

/// One request and one read. The read is not sent when the request fails, and neither is sent again.
#[cfg(target_os = "linux")]
pub fn ps_pair([request, read]: [Vec<String>; 2], mut send: impl FnMut(&[String]) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    send(&request)?;
    send(&read).and_then(|page| if page.len() == 4096 { Ok(page) } else { Err(format!("The drive returned {} bytes, expected 4096.", page.len())) })
}

/// One request and one read for one press of the button. `out` is set as soon as the first of them left.
#[cfg(any(windows, target_os = "linux"))]
fn page(identity: &CachedIdentity, wanted: PsPage, pressed: Pressed, out: &Cell<bool>) -> Result<Vec<u8>, String> {
    drop(pressed);
    if identity.inner.is_some() {
        use drive_routes::bridge::Full;
        if wanted != PsPage::Information {
            return Err(NO_ADAPTER.to_string());
        }
        // The drive says once more which one it is, right before the request.
        #[cfg_attr(target_os = "linux", allow(unused_mut))]
        let mut drive = crate::open_drive(identity)?;
        let itself = drive.found().map_err(|refusal| refusal.to_string())?.controller.clone();
        crate::check_binding(&crate::parse_identify(&itself)?, identity)?;
        out.set(true);
        drive.full(Full::PhisonRequest).map_err(|refusal| refusal.to_string())?;
        return drive.full(Full::PhisonPage).map(|reply| reply.data).map_err(|refusal| refusal.to_string());
    }
    #[cfg(windows)]
    {
        let what = match wanted { PsPage::Information => "Controller information", PsPage::FlashId => "Flash ID" };
        let file = crate::open_drive_for_pass_through(identity.disk_number)?;
        // Looked at once more with the disk open. Everything that follows goes to what was opened here.
        crate::revalidate_identity(identity)?;
        ps_run(wanted, |step| press::marked(out, crate::spti_transfer(&file, &step.cdb, step.send.as_deref(), step.length, what)))
    }
    #[cfg(target_os = "linux")]
    {
        // Opened once. The controller says its serial number, and everything that follows goes to what was opened here.
        let controller = crate::linux_controller(identity.disk_number)?;
        let itself = crate::parse_identify(&crate::linux_nvme_on(&controller, "id-ctrl", &[])?)?;
        crate::check_binding(&itself, identity).and_then(|_| crate::confirm_serial(&itself, identity))?;
        ps_pair(linux_ps_options(wanted), |options| press::marked(out, crate::linux_nvme_on(&controller, "admin-passthru", options)))
    }
}

/// Still the drive that was checked. The system does not see it when the drive in a USB adapter is swapped, so that drive is
/// asked itself.
#[cfg(any(windows, target_os = "linux"))]
fn same_drive(identity: &CachedIdentity) -> Result<(), String> {
    if identity.inner.is_some() {
        crate::check_binding(&crate::read_identify_page(identity)?.0, identity)?;
    }
    crate::revalidate_identity(identity)
}

const NO_ADAPTER: &str = "SSID does not read the flash ID through a USB adapter.";

/// Whether the button would have the rights it needs. The drive is sent nothing for it.
#[cfg(any(windows, target_os = "linux"))]
pub fn ready(identity: &CachedIdentity) -> Result<(), String> {
    #[cfg(windows)]
    if identity.inner.is_none() {
        crate::open_drive_for_pass_through(identity.disk_number)?;
    }
    let _ = identity;
    Ok(())
}

/// What a check says about a Phison drive. The controller was asked nothing for it.
pub fn in_check(ready: Result<(), String>) -> Value {
    match ready {
        Ok(()) => json!({"status": "offer", "maker": "Phison", "reason": "The flash layout was not read. That read waits for its button.", "flashId": {"ok": false, "offer": true}}),
        Err(error) => json!({"status": "unavailable", "reason": error}),
    }
}

/// The first button: the information page.
#[cfg(any(windows, target_os = "linux"))]
pub fn read_layout(identity: &CachedIdentity, pressed: Pressed) -> Result<Value, String> {
    let (_, identify) = crate::read_and_revalidate(identity)?;
    let host_memory = crate::read_u32_le(&identify, 272).ok().map(|units| units / 256);
    let out = Cell::new(false);
    let read = press::once(|| Ok(()), || same_drive(identity), &out, || page(identity, PsPage::Information, pressed, &out));
    Ok(press::told(layout_answer(read, identity, host_memory, crate::captured_at_unix_seconds()), &out))
}

/// What the page shows after the first button: the decoded layout, a page SSID does not know, or one plain line.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn layout_answer(read: Result<Vec<u8>, String>, identity: &CachedIdentity, host_memory: Option<u32>, read_at: u64) -> Value {
    let page = match read {
        Ok(page) => page,
        Err(error) if press::no_access(&error) => return json!({"ok": false, "error": "Reading the flash layout needs administrator access."}),
        Err(error) => return json!({"ok": false, "error": format!("The flash layout was not read. {error}")}),
    };
    let seen = ssid_service::dispatch_value(json!({"op": "ps_system", "page": page, "hostMemoryMB": host_memory, "driveFirmware": identity.firmware}));
    if seen["ok"] != true {
        let told = crate::undecoded_page(&seen, &page);
        return if told["status"] == "unknown-page" { told } else { json!({"ok": false, "error": format!("The flash layout was not read. {}", told["reason"].as_str().unwrap_or_default())}) };
    }
    let flash_id = if can_ask_flash_id(identity) { json!({"ok": false, "offer": true, "tried": tried(identity, &seen)}) } else { json!({"ok": false, "error": NO_ADAPTER}) };
    crate::mark_rebranded(json!({"status": "live", "readAt": read_at, "components": seen, "flashId": flash_id,
        "wear": {"ok": false, "error": "this controller keeps bad blocks and erase counts locked."}}), &identity.pci_controller)
}

pub fn can_ask_flash_id(identity: &CachedIdentity) -> bool {
    crate::page_read_for(identity) == Some(PageRead::Phison) && identity.inner.is_none()
}

/// The one controller and system the flash ID read was tried on.
fn tried(identity: &CachedIdentity, seen: &Value) -> bool {
    cfg!(target_os = "linux") && identity.pci_controller.trim().eq_ignore_ascii_case("1987:5018") && seen["controller"] == "PS5018-E18"
}

/// The second button. The page itself can hold more than the ID, so only the ID leaves this function.
#[cfg(any(windows, target_os = "linux"))]
pub fn read_flash_id(identity: &CachedIdentity, pressed: Pressed) -> Result<Value, String> {
    if !can_ask_flash_id(identity) {
        return Err("SSID has no flash ID read for this drive.".to_string());
    }
    let seen = pressed.seen().clone();
    crate::read_and_revalidate(identity)?;
    let out = Cell::new(false);
    let read = press::once(|| Ok(()), || same_drive(identity), &out, || page(identity, PsPage::FlashId, pressed, &out));
    let mut answer = press::told(flash_id_answer(read, &seen), &out);
    if !tried(identity, &seen) {
        answer["experimental"] = json!(true);
    }
    Ok(answer)
}

/// The flash ID, or one plain line that says why there is none. `seen` is what the information page says about the flash.
pub fn flash_id_answer(read: Result<Vec<u8>, String>, seen: &Value) -> Value {
    match read {
        Ok(page) => ssid_service::dispatch_value(json!({"op": "ps_flash_id", "page": page, "nandMaker": seen["settings"]["nandMaker"], "cellType": seen["settings"]["cellType"], "diesPerCe": seen["dies_per_ce"]})),
        Err(error) if press::no_access(&error) => json!({"ok": false, "error": "Reading the flash ID needs administrator access."}),
        Err(error) => json!({"ok": false, "error": format!("The flash ID was not read. {error}")}),
    }
}
