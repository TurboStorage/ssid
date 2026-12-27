//! SSID's reads as NVMe admin commands, handed to the Linux kernel directly. The same requests can go through nvme-cli when
//! this account may not open the controller itself.
use std::fs::File;
use std::os::fd::AsRawFd;

const NVME_ADMIN: u64 = 0xC048_4E41;
const PAGE: usize = 4096;

/// struct nvme_passthru_cmd, linux/nvme_ioctl.h.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Admin {
    opcode: u8,
    flags: u8,
    reserved: u16,
    nsid: u32,
    cdw2: u32,
    cdw3: u32,
    metadata: u64,
    address: u64,
    metadata_length: u32,
    length: u32,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
    cdw13: u32,
    cdw14: u32,
    cdw15: u32,
    timeout_ms: u32,
    result: u32,
}

#[cfg(test)]
impl Admin {
    /// The command block the drive gets. The kernel puts its own address and length into it.
    fn entry(&self) -> [u8; 64] {
        let mut entry = [0u8; 64];
        entry[0] = self.opcode;
        entry[4..8].copy_from_slice(&self.nsid.to_le_bytes());
        for (at, word) in [self.cdw10, self.cdw11, self.cdw12, self.cdw13, self.cdw14, self.cdw15].into_iter().enumerate() {
            entry[40 + at * 4..44 + at * 4].copy_from_slice(&word.to_le_bytes());
        }
        entry
    }
}

#[repr(C, align(4096))]
#[derive(Clone)]
struct Page([u8; PAGE]);

/// What went wrong, for the sentence on the page.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The request is none of SSID's reads.
    NotARead,
    NoAccess,
    /// The status the drive gave: its kind and its code.
    Drive(u8, u8),
    System,
}

/// The value of one option, in decimal or after 0x.
fn given(options: &[String], name: &str) -> Result<Option<u32>, Refusal> {
    let Some(text) = options.iter().find_map(|option| option.strip_prefix("--")?.strip_prefix(name)?.strip_prefix('=')) else { return Ok(None) };
    text.strip_prefix("0x").map_or_else(|| text.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok()).map(Some).ok_or(Refusal::NotARead)
}

/// One read as the kernel wants it. Only the commands SSID reads with are known here; everything else is refused.
fn words(command: &str, options: &[String]) -> Result<Admin, Refusal> {
    let get = |name: &str| given(options, name);
    let need = |name: &str| get(name)?.ok_or(Refusal::NotARead);
    let mut admin = Admin { nsid: get("namespace-id")?.unwrap_or(0), timeout_ms: get("timeout")?.unwrap_or(10_000), ..Default::default() };
    match command {
        "id-ctrl" => (admin.opcode, admin.cdw10, admin.length) = (0x06, 1, 4096),
        "id-ns" => (admin.opcode, admin.nsid, admin.length) = (0x06, need("namespace-id")?, 4096),
        "id-uuid" => (admin.opcode, admin.cdw10, admin.length) = (0x06, 0x17, 4096),
        "get-log" => {
            let (id, length) = (need("log-id")?, need("log-len")?);
            // One command from the start of the page. A longer read would need an offset, which SSID does not send.
            if id > 0xFF || length < 4 || length > 4096 || length % 4 != 0 || !options.iter().any(|option| option == "--rae") {
                return Err(Refusal::NotARead);
            }
            (admin.opcode, admin.nsid, admin.length) = (0x02, u32::MAX, length);
            admin.cdw10 = id | 1 << 15 | (length / 4 - 1) << 16;
        }
        "get-feature" => {
            let id = need("feature-id")?;
            if id > 0xFF {
                return Err(Refusal::NotARead);
            }
            (admin.opcode, admin.cdw10, admin.length) = (0x0A, id, get("data-len")?.unwrap_or(0));
        }
        "security-recv" => {
            let (protocol, specific, length) = (need("secp")?, need("spsp")?, need("size")?);
            if protocol > 0xFF || specific > 0xFFFF || need("al")? != length {
                return Err(Refusal::NotARead);
            }
            (admin.opcode, admin.cdw10, admin.cdw11, admin.length) = (0x82, protocol << 24 | specific << 8, length, length);
        }
        "admin-passthru" => {
            let opcode = need("opcode")?;
            // Silicon Motion's page read, the fixed request and the two page reads of Phison's.
            if ![0xC2, 0xD0, 0xD2].contains(&opcode) {
                return Err(Refusal::NotARead);
            }
            admin.opcode = opcode as u8;
            admin.length = need("data-len")?;
            for (name, word) in [("cdw10", &mut admin.cdw10), ("cdw11", &mut admin.cdw11), ("cdw12", &mut admin.cdw12), ("cdw13", &mut admin.cdw13), ("cdw14", &mut admin.cdw14), ("cdw15", &mut admin.cdw15)] {
                *word = get(name)?.unwrap_or(0);
            }
            let sent = [admin.cdw10, admin.cdw11, admin.cdw12, admin.cdw13, admin.cdw14, admin.cdw15];
            // The same opcode with other words could be something else than a read, so the words are fixed too.
            let known = match admin.opcode {
                0xC2 => [(0x40, 2048), (0x41, 4096), (0x48, 4096), (0x59, 32768), (0x141, 4096)].iter().any(|(page, length)| admin.length == *length && sent == [length / 4, 0, *page, u32::from(*page == 0x40), 0, 0]),
                0xD0 => admin.length == 512 && sent == [0, 0, 0, 0xFAEF_FE6F, 0, 0xD291_0000],
                _ => admin.length == 4096 && [[1024, 0, 0x80, 0, 0, 0x0972_0000], [1024, 0, 0x2FF, 0xC4, 0, 0xC9D5_0000]].contains(&sent),
            };
            if !known || admin.nsid != 0 {
                return Err(Refusal::NotARead);
            }
        }
        _ => return Err(Refusal::NotARead),
    }
    if admin.length > 64 * 1024 { Err(Refusal::NotARead) } else { Ok(admin) }
}

/// Whether a request is one of the reads, before it goes out on any way.
pub fn check(command: &str, options: &[String]) -> Result<(), Refusal> {
    words(command, options).map(|_| ())
}

/// Sends one read and returns the number in its answer and its data. The buffer starts as zeros, and those zeros are all that
/// a request with data of its own carries.
pub fn read(controller: &File, command: &str, options: &[String]) -> Result<(u32, Vec<u8>), Refusal> {
    let mut admin = words(command, options)?;
    let length = admin.length as usize;
    #[cfg(test)]
    if let Some(answer) = drive_routes::tape::admin(admin.entry()) {
        return answer.map(|(number, mut data)| { data.resize(length, 0); (number, data) }).map_err(|(kind, code)| Refusal::Drive(kind, code));
    }
    let mut pages = vec![Page([0; PAGE]); length.div_ceil(PAGE)];
    if length > 0 {
        admin.address = pages.as_mut_ptr() as u64;
    }
    // SAFETY: `admin` matches the kernel's structure and points at whole pages that hold the length it names.
    let status = unsafe { libc::ioctl(controller.as_raw_fd(), NVME_ADMIN as _, &mut admin) };
    match status {
        0 => Ok((admin.result, pages.iter().flat_map(|page| page.0).take(length).collect())),
        status if status > 0 => Err(Refusal::Drive((status >> 8 & 7) as u8, status as u8)),
        _ => Err(match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EPERM | libc::EACCES) => Refusal::NoAccess,
            _ => Refusal::System,
        }),
    }
}

/// What nvme-cli would send and print for the made-up drive. None without one.
#[cfg(test)]
pub fn cli_on_tape(command: &str, options: &[String]) -> Option<Result<Vec<u8>, Refusal>> {
    let raw = options.iter().any(|option| option == "--raw-binary");
    let options: Vec<String> = options.iter().filter(|option| *option != "--raw-binary").cloned().collect();
    let admin = match words(command, &options) {
        Ok(admin) => admin,
        Err(refusal) => return Some(Err(refusal)),
    };
    Some(drive_routes::tape::admin(admin.entry())?.map(|(number, mut data)| {
        data.resize(admin.length as usize, 0);
        if command == "get-feature" && !raw { format!("get-feature, Current value:{number:#x}").into_bytes() } else { data }
    }).map_err(|(kind, code)| Refusal::Drive(kind, code)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phison::{linux_ps_options, ps_steps, PsPage};

    fn options(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn the_kernels_structure_has_its_size() {
        assert_eq!((std::mem::size_of::<Admin>(), std::mem::offset_of!(Admin, address), std::mem::offset_of!(Admin, cdw10), std::mem::offset_of!(Admin, timeout_ms), std::mem::offset_of!(Admin, result)), (72, 24, 40, 64, 68));
        assert_eq!(std::mem::align_of::<Page>(), PAGE);
    }

    #[test]
    fn standard_reads_have_the_words_of_the_specification() {
        let of = |command: &str, text: &str| words(command, &options(text)).unwrap();
        let some = Admin { timeout_ms: 10_000, ..Default::default() };
        assert_eq!(of("id-ctrl", ""), Admin { opcode: 6, cdw10: 1, length: 4096, ..some });
        assert_eq!(of("id-ns", "--namespace-id=2"), Admin { opcode: 6, nsid: 2, length: 4096, ..some });
        assert_eq!(of("id-uuid", ""), Admin { opcode: 6, cdw10: 0x17, length: 4096, ..some });
        assert_eq!(of("get-log", "--log-id=2 --log-len=512 --rae"), Admin { opcode: 2, nsid: u32::MAX, cdw10: 0x007F_8002, length: 512, ..some });
        assert_eq!(of("get-log", "--log-id=198 --log-len=1024 --rae").cdw10, 0x00FF_80C6);
        assert_eq!(of("get-feature", "--feature-id=13 --data-len=4096"), Admin { opcode: 10, cdw10: 13, length: 4096, ..some });
        assert_eq!(of("get-feature", "--feature-id=4").length, 0);
        assert_eq!(of("security-recv", "--namespace-id=0 --secp=1 --spsp=1 --size=2048 --al=2048 --timeout=10000"), Admin { opcode: 0x82, cdw10: 0x0100_0100, cdw11: 2048, length: 2048, ..some });
    }

    #[test]
    fn what_is_not_one_of_the_reads_is_refused() {
        for (command, text) in [
            ("format", ""), ("set-feature", "--feature-id=13"), ("sanitize", ""), ("id-ns", ""), ("get-log", "--log-id=2 --log-len=512"), ("get-log", "--log-id=2 --log-len=8192 --rae"),
            ("get-log", "--log-id=258 --log-len=512 --rae"), ("get-feature", "--feature-id=2061"), ("security-recv", "--secp=1 --spsp=1 --size=2048 --al=512"),
            ("admin-passthru", "--opcode=0x80 --data-len=0"), ("admin-passthru", "--opcode=0xd0 --data-len=512"), ("admin-passthru", "--opcode=0xd0 --cdw13=0xfaeffe70 --data-len=512"), ("admin-passthru", "--opcode=0xd0 --cdw12=0x80ff --cdw13=0xfaeffe6f --data-len=512"),
            ("admin-passthru", "--opcode=0xd0 --cdw12=1 --cdw13=0xfaeffe6f --cdw15=0xd2910000 --data-len=512"), ("admin-passthru", "--opcode=0xd0 --cdw13=0xfaeffe6f --cdw14=0x200 --data-len=512"),
            ("admin-passthru", "--opcode=0xd0 --cdw13=0xfaeffe6f --data-len=4096"), ("admin-passthru", "--opcode=0xd0 --cdw13=0xfaeffe6f --namespace-id=1 --data-len=512"), ("admin-passthru", "--opcode=0xc2 --cdw10=1024 --cdw12=66 --data-len=4096"), ("admin-passthru", "--opcode=0xc1 --data-len=512"), ("admin-passthru", "--opcode=0xd2 --data-len=much"), ("admin-passthru", "--opcode=0xd2 --data-len=1048576"),
        ] {
            assert_eq!(words(command, &options(text)), Err(Refusal::NotARead), "{command} {text}");
        }
    }

    #[test]
    fn makers_reads_carry_every_word() {
        for (sub_function, length) in [(0x40, 2048), (0x41, 4096), (0x48, 4096), (0x59, 32768), (0x141, 4096)] {
            let request = crate::smi_read_request(sub_function, length).unwrap();
            let at = |offset: usize| crate::read_u32_le(&request, offset).unwrap();
            let admin = words("admin-passthru", &crate::linux_smi_options(sub_function, length).unwrap()).unwrap();
            assert_eq!((u32::from(admin.opcode), admin.nsid, admin.cdw10, admin.cdw11, admin.cdw12, admin.cdw13, admin.cdw14, admin.cdw15), (at(0x50), at(0x54), at(0x78), at(0x7C), at(0x80), at(0x84), at(0x88), at(0x8C)));
            assert_eq!((admin.length as usize, admin.timeout_ms), (length, 10_000));
        }
        let (steps, id) = (ps_steps(PsPage::Information), ps_steps(PsPage::FlashId));
        let options = [linux_ps_options(PsPage::Information), linux_ps_options(PsPage::FlashId)];
        for (options, (step, length)) in options.iter().flatten().zip([(&steps[0], 512), (&steps[3], 4096), (&id[0], 512), (&id[3], 4096)]) {
            let (admin, block) = (words("admin-passthru", options).unwrap(), step.send.as_ref().unwrap());
            let at = |offset: usize| crate::read_u32_le(block, offset).unwrap();
            assert_eq!((admin.opcode, admin.cdw10, admin.cdw11, admin.cdw12, admin.cdw13, admin.cdw14, admin.cdw15), (block[0], at(40), at(44), at(48), at(52), at(56), at(60)));
            assert_eq!((admin.length, admin.nsid, admin.timeout_ms), (length, 0, 8_000));
        }
    }

    #[test]
    fn a_file_that_is_no_controller_answers_nothing() {
        let file = File::open("/dev/null").unwrap();
        assert_eq!(read(&file, "id-ctrl", &[]), Err(Refusal::System));
        assert_eq!(read(&file, "format", &[]), Err(Refusal::NotARead));
    }
}
