//! For tests only: a made-up drive in place of the system, at the last step before a request would leave the program. Every
//! request is written down as it would go out, byte for byte, and no real drive is opened. It holds for the thread that
//! started it, so tests beside it are not disturbed.
use crate::{Driver, Listed};
use std::cell::RefCell;

/// What the made-up drive answers to one command block: the number in its completion and its data, or its status.
type Answer = Box<dyn FnMut(&[u8; 64]) -> Result<(u32, Vec<u8>), (u8, u8)>>;

struct Tape {
    listed: Listed,
    driver: Driver,
    /// What the system's list of disks says, as text.
    list: String,
    /// Another list, from this many looks at the list on.
    later: Option<(usize, String)>,
    /// This account may not open the drive itself, only through the tool that has the rights.
    without_rights: bool,
    answer: Answer,
    sent: Vec<Vec<u8>>,
    /// The command a tunnel or a USB bridge got in its first step, the drive's data and its completion.
    entry: [u8; 64],
    data: Vec<u8>,
    end: [u8; 16],
}

thread_local! {
    static TAPE: RefCell<Option<Tape>> = const { RefCell::new(None) };
}

/// The tape runs until this is dropped.
#[must_use]
pub struct Running(());
impl Drop for Running {
    fn drop(&mut self) {
        TAPE.with_borrow_mut(|tape| *tape = None);
    }
}

pub fn start(listed: Listed, driver: Driver, list: String, answer: impl FnMut(&[u8; 64]) -> Result<(u32, Vec<u8>), (u8, u8)> + 'static) -> Running {
    // What an earlier made-up drive with the same name could do says nothing about this one.
    #[cfg(windows)]
    crate::windows::forget_routes();
    TAPE.with_borrow_mut(|tape| *tape = Some(Tape { listed, driver, list, later: None, without_rights: false, answer: Box::new(answer), sent: Vec::new(), entry: [0; 64], data: Vec::new(), end: [0; 16] }));
    Running(())
}
pub fn running() -> bool {
    TAPE.with_borrow(Option::is_some)
}
/// Every request since the last call, in order.
pub fn sent() -> Vec<Vec<u8>> {
    TAPE.with_borrow_mut(|tape| tape.as_mut().map(|tape| std::mem::take(&mut tape.sent)).unwrap_or_default())
}
pub fn list() -> Option<String> {
    TAPE.with_borrow_mut(|tape| {
        let tape = tape.as_mut()?;
        if let Some((looks, other)) = &mut tape.later {
            if *looks == 0 {
                tape.list.clone_from(other);
            }
            *looks = looks.saturating_sub(1);
        }
        Some(tape.list.clone())
    })
}
/// The system's list changes after this many more looks at it.
pub fn list_later(looks: usize, list: String) {
    TAPE.with_borrow_mut(|tape| if let Some(tape) = tape { tape.later = Some((looks, list)) });
}
pub fn take_rights_away() {
    TAPE.with_borrow_mut(|tape| if let Some(tape) = tape { tape.without_rights = true });
}
pub fn without_rights() -> bool {
    TAPE.with_borrow(|tape| tape.as_ref().is_some_and(|tape| tape.without_rights))
}
pub(crate) fn about() -> Option<(Listed, Driver)> {
    TAPE.with_borrow(|tape| tape.as_ref().map(|tape| (tape.listed.clone(), tape.driver.clone())))
}

fn word(bytes: &[u8], at: usize) -> u32 {
    bytes.get(at..at + 4).map_or(0, |four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
}

impl Tape {
    fn run(&mut self, entry: [u8; 64]) {
        self.end = [0; 16];
        self.data = Vec::new();
        match (self.answer)(&entry) {
            Ok((number, data)) => {
                self.end[..4].copy_from_slice(&number.to_le_bytes());
                self.data = data;
            }
            Err((kind, code)) => self.end[14..].copy_from_slice(&((u16::from(kind) << 8 | u16::from(code)) << 1).to_le_bytes()),
        }
    }
    fn result(&mut self, entry: [u8; 64]) -> Result<(u32, Vec<u8>), (u8, u8)> {
        self.run(entry);
        let status = u16::from_le_bytes([self.end[14], self.end[15]]) >> 1;
        if status == 0 { Ok((word(&self.end, 0), std::mem::take(&mut self.data))) } else { Err(((status >> 8) as u8, status as u8)) }
    }
    fn part(&self, length: usize) -> Vec<u8> {
        let mut data = self.data.clone();
        data.resize(length, 0);
        data
    }
    /// One SCSI command as a USB bridge or Windows' own NVMe driver takes it. An error is the sense data.
    fn scsi(&mut self, cdb: &[u8], out: Option<&[u8]>, length: usize) -> Result<Vec<u8>, [u8; 13]> {
        self.sent.push([cdb, out.unwrap_or_default()].concat());
        let sense = |code: u8| [0x70, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, code];
        let block = |bytes: &[u8]| <[u8; 64]>::try_from(bytes).map_err(|_| sense(0x24));
        let out = out.unwrap_or_default();
        match (cdb[0], cdb[1], cdb[3]) {
            // Realtek: its version, then the command block, the data and the completion.
            (0xE2, ..) => Ok([1u32, 33, 44, 0, 0].iter().flat_map(|part| part.to_le_bytes()).collect()),
            (0xE5, _, 0xF7) => { self.entry = block(out)?; Ok(Vec::new()) }
            (0xE4 | 0xE5, _, 0xF8) => { self.run(self.entry); Ok(self.part(length)) }
            (0xE4, _, 0xF9) => Ok(self.end.to_vec()),
            // JMicron: the same three steps in its own words.
            (0xA1, 0x80, _) => { self.entry = block(out.get(8..72).unwrap_or_default())?; Ok(Vec::new()) }
            (0xA1, 0x81 | 0x82, _) => { self.run(self.entry); Ok(self.part(length)) }
            (0xA1, 0x8F, _) => {
                let mut page = [&b"NVME"[..], &[0; 508]].concat();
                page[8..12].copy_from_slice(&self.end[..4]);
                page[20..24].copy_from_slice(&self.end[12..]);
                Ok(page)
            }
            // Phison's tunnel: a command block, its data in either direction, the completion.
            (0xB5, 0xFE, 0xC0) => { self.entry = block(out)?; Ok(Vec::new()) }
            (0xB5, 0xFE, 0xC1) => { self.run(self.entry); Ok(Vec::new()) }
            (0xA2, 0xFE, 0xC2) => { self.run(self.entry); Ok(self.part(length)) }
            (0xA2, 0xFE, 0xC3) => Ok(self.end.to_vec()),
            (0xA2, protocol @ (0 | 1), specific) => {
                let mut entry = [0u8; 64];
                (entry[0], entry[41], entry[43]) = (0x82, specific, protocol);
                entry[44..48].copy_from_slice(&(length as u32).to_le_bytes());
                let (_, mut data) = self.result(entry).map_err(|_| sense(0x24))?;
                data.resize(length, 0);
                Ok(data)
            }
            // No SATA drive answers here.
            _ => Err(sense(0x20)),
        }
    }
    /// One DeviceIoControl call. `output` starts as a copy of the request.
    fn control(&mut self, code: u32, input: &[u8], output: &mut [u8]) -> Result<usize, u32> {
        const NOT_SUPPORTED: u32 = 1;
        match code {
            // IOCTL_SCSI_PASS_THROUGH
            0x0004_D004 => {
                let (at, length, size) = (word(input, 24) as usize, word(input, 12) as usize, usize::from(input[6]));
                let out = (input[8] == 0).then(|| input[at..at + length].to_vec());
                match self.scsi(&input[36..36 + size], out.as_deref(), length) {
                    Ok(data) => {
                        output[at..at + data.len()].copy_from_slice(&data);
                        output[2] = 0;
                        Ok(at + data.len())
                    }
                    Err(sense) => {
                        output[2] = 2;
                        output[56..56 + sense.len()].copy_from_slice(&sense);
                        Ok(88)
                    }
                }
            }
            // IOCTL_STORAGE_QUERY_PROPERTY with a protocol's own question
            0x002D_1400 if matches!(word(input, 0), 49 | 50) => {
                self.sent.push(input[..48].to_vec());
                let (kind, value, sub, length) = (word(input, 12), word(input, 16), word(input, 20), word(input, 28));
                let mut entry = [0u8; 64];
                let (opcode, nsid, first) = match kind {
                    1 => (0x06, sub, value),
                    2 => (0x02, u32::MAX, (length / 4).saturating_sub(1) << 16 | value),
                    _ => (0x0A, 0, value),
                };
                entry[0] = opcode;
                entry[4..8].copy_from_slice(&nsid.to_le_bytes());
                entry[40..44].copy_from_slice(&first.to_le_bytes());
                let (number, data) = self.result(entry).map_err(|_| NOT_SUPPORTED)?;
                output[..48].copy_from_slice(&input[..48]);
                output[..4].copy_from_slice(&48u32.to_le_bytes());
                output[4..8].copy_from_slice(&48u32.to_le_bytes());
                output[32..36].copy_from_slice(&number.to_le_bytes());
                for (to, from) in output[48..].iter_mut().zip(data.iter().chain(std::iter::repeat(&0)).take(length as usize)) {
                    *to = *from;
                }
                Ok(48 + length as usize)
            }
            // IOCTL_STORAGE_PROTOCOL_COMMAND
            0x002D_D3C0 => {
                self.sent.push(input.to_vec());
                let entry = input[0x50..0x90].try_into().expect("a whole command block");
                let (_, data) = self.result(entry).map_err(|_| NOT_SUPPORTED)?;
                output[0x10..0x14].copy_from_slice(&1u32.to_le_bytes());
                for (to, from) in output[0xD0..].iter_mut().zip(&data) {
                    *to = *from;
                }
                Ok(output.len())
            }
            // Anything else is written down too, so nothing goes out unseen. Windows' own questions about a disk end here.
            _ => {
                self.sent.push([&code.to_le_bytes(), input].concat());
                Err(NOT_SUPPORTED)
            }
        }
    }
}

/// One SCSI command. None without a tape.
pub fn scsi(cdb: &[u8], out: Option<&[u8]>, length: usize) -> Option<Result<Vec<u8>, [u8; 13]>> {
    TAPE.with_borrow_mut(|tape| tape.as_mut().map(|tape| tape.scsi(cdb, out, length)))
}
/// One DeviceIoControl call. None without a tape.
pub fn control(code: u32, input: &[u8], output: &mut [u8]) -> Option<Result<usize, u32>> {
    TAPE.with_borrow_mut(|tape| tape.as_mut().map(|tape| tape.control(code, input, output)))
}
/// One admin command as Linux takes it. None without a tape.
pub fn admin(entry: [u8; 64]) -> Option<Result<(u32, Vec<u8>), (u8, u8)>> {
    TAPE.with_borrow_mut(|tape| {
        tape.as_mut().map(|tape| {
            tape.sent.push(entry.to_vec());
            tape.result(entry)
        })
    })
}
