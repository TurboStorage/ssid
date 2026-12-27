//! USB to NVMe bridges. Realtek and JMicron pass on a whole 64-byte submission entry in three steps: the entry, the data and
//! the completion. The short forms in `frames` carry little more than an opcode. Only the reads named here can be built.
//!
//! An ASMedia has three such steps too, but one with firmware 181206_81 stopped answering during them while Windows read the
//! same disk. It gets the short form only, where every read is one command.
//!
//! Sources: the steps VLO's tools use on a Realtek, smartmontools (scsinvme.cpp) for JMicron's and for the brands' own USB
//! numbers (drivedb.h), and rtl9210-linux for Realtek's version read.
//!
//! The makers use the same SCSI opcodes for different things: an opcode of Realtek's writes chip memory on an ASMedia, and
//! JMicron's first step resets a SATA drive. So a chip is asked in its own words only when its USB number is known, or when
//! its USB descriptors are the ones of an ASMedia chip.
use crate::frames::{completion, sat_command, AtaRead, BadReply, Command, Reply, Scsi};
use crate::{Driver, Failure, Route};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Realtek,
    Asmedia,
    Jmicron,
}

impl Chip {
    pub fn maker(self) -> &'static str {
        match self {
            Chip::Realtek => "Realtek",
            Chip::Asmedia => "ASMedia",
            Chip::Jmicron => "JMicron",
        }
    }
    /// The routes to try, in order.
    pub fn routes(self) -> &'static [Route] {
        match self {
            Chip::Realtek => &[Route::RealtekFull, Route::RealtekUsb],
            Chip::Asmedia => &[Route::AsmediaUsb],
            Chip::Jmicron => &[Route::JmicronUsb],
        }
    }
}

/// The chip in a USB adapter. The numbers are the chip makers' own and those of brands that put their own number on one.
pub fn chip(driver: &Driver) -> Option<Chip> {
    let usb = driver.usb?;
    let revision = driver.usb_revision;
    Some(match usb {
        (0x0BDA, 0x9210 | 0x9211 | 0x9220) | (0x0DD8, 0x9210) | (0x2EB9, 0x9211) | (0x1DE1, 0xE101) | (0x2174, 0x7010) | (0x21C4, 0xB083) => Chip::Realtek,
        // One Samsung card reader has the number of the T9 and drops off the bus when it is asked.
        (0x04E8, 0x61FD) if revision != Some(0x0100) => return None,
        (0x174C, 0x2362 | 0x2364 | 0x2463)
        | (0x0411, 0x039D)
        | (0x04E8, 0x4001 | 0x61FB | 0x61FD)
        | (0x0781, 0x55A8 | 0x55AE | 0x55AF | 0x55BB)
        | (0x0B05, 0x1932)
        | (0x0BC2, 0xAA1A)
        | (0x1058, 0x266E)
        | (0x14B0, 0x020B)
        | (0x1E91, 0xDE79) => Chip::Asmedia,
        // SATA adapters that kept the number of the NVMe chip.
        (0x152D, 0x0583) if matches!(revision, Some(0x0205 | 0x0414 | 0x3202 | 0x9128)) => return None,
        (0x152D, 0xA583) if revision == Some(0x6204) => return None,
        (0x152D, 0x0581 | 0xA581 | 0xB581 | 0x0583 | 0xA583) | (0x21C4, 0x0003 | 0x0030 | 0xB06A) | (0x30DE, 0x1000) => Chip::Jmicron,
        _ if driver.asmedia_layout => Chip::Asmedia,
        _ => return None,
    })
}

/// Who made the chip in a USB adapter, also when it is one that takes no NVMe commands, such as a SATA adapter. None: not known.
pub fn maker(driver: &Driver) -> Option<&'static str> {
    chip(driver).map(Chip::maker).or(match driver.usb?.0 {
        0x0BDA => Some("Realtek"),
        0x174C => Some("ASMedia"),
        0x152D => Some("JMicron"),
        _ => None,
    })
}

/// Whether the chip's own number is in the list, so that its USB descriptors need not be read.
pub(crate) fn listed(driver: &Driver) -> bool {
    chip(&Driver { asmedia_layout: false, ..driver.clone() }).is_some()
}

/// Both interfaces of an ASM236x: bulk-only with its two endpoints, then UAS with its four.
const ASM_INTERFACES: [u8; 112] = [
    9, 4, 0, 0, 2, 8, 6, 0x50, 0, 7, 5, 0x81, 2, 0, 4, 0, 6, 0x30, 15, 0, 0, 0, 7, 5, 2, 2, 0, 4, 0, 6, 0x30, 15, 0, 0, 0, //
    9, 4, 0, 1, 4, 8, 6, 0x62, 0, 7, 5, 0x81, 2, 0, 4, 0, 6, 0x30, 15, 5, 0, 0, 4, 0x24, 3, 0, 7, 5, 2, 2, 0, 4, 0, 6, 0x30, 15, 5, 0, 0, 4, 0x24, 4, 0, //
    7, 5, 0x83, 2, 0, 4, 0, 6, 0x30, 15, 5, 0, 0, 4, 0x24, 2, 0, 7, 5, 4, 2, 0, 4, 0, 6, 0x30, 0, 0, 0, 0, 4, 0x24, 1, 0,
];
/// Its device capabilities up to the speeds of the present link.
const ASM_CAPABILITIES: [u8; 17] = [7, 16, 2, 0x1E, 0xF4, 0, 0, 10, 16, 3, 0, 14, 0, 1, 10, 0xFF, 7];

/// The first half of `asmedia_layout`. Only a device that passes it is asked for its capabilities.
pub fn asmedia_interfaces(configuration: &[u8]) -> bool {
    configuration.get(9..) == Some(&ASM_INTERFACES[..])
}
/// Whether a USB device describes itself exactly as an ASMedia NVMe bridge does.
pub fn asmedia_layout(configuration: &[u8], capabilities: &[u8]) -> bool {
    asmedia_interfaces(configuration) && capabilities.get(5..22) == Some(&ASM_CAPABILITIES[..])
}

/// The answer of `asmedia_layout` for each adapter as it was plugged in. Its descriptors never change, so it is asked for
/// them once. A failed question is asked again the next time, but never after the adapter went silent.
static LAYOUTS: Mutex<BTreeMap<String, bool>> = Mutex::new(BTreeMap::new());

/// What a device's own description says about the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    Asmedia,
    Other,
    /// It could be an ASMedia, but this user may not read enough to be sure. Nothing can be sent to it either.
    #[cfg_attr(windows, allow(dead_code))]
    NeedsRights,
}

/// Waiting this long for a description, which takes a working device a few thousandths of a second, means it hangs.
const SLOW_DESCRIPTION: Duration = Duration::from_millis(900);

pub(crate) fn asmedia_once(driver: &Driver, ask: impl FnOnce() -> Option<Layout>) -> bool {
    let layouts = || LAYOUTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(known) = layouts().get(&driver.plugged) {
        return *known;
    }
    let start = std::time::Instant::now();
    let answer = if is_silent(driver) { None } else { ask() };
    match answer {
        Some(Layout::NeedsRights) => return true,
        Some(known) => { layouts().insert(driver.plugged.clone(), known == Layout::Asmedia); }
        None => { after_failure(driver, start.elapsed(), start.elapsed() >= SLOW_DESCRIPTION, Failure::Refused); }
    }
    answer == Some(Layout::Asmedia)
}

/// A Realtek bridge's own firmware version, not the drive's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// Complete commands work from 1.27 on. Older firmware would take the steps for NVMe opcodes.
    pub fn too_old(self) -> bool {
        self < Version(1, 27, 0)
    }
}
impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

pub fn version_command() -> Scsi {
    let mut cdb = vec![0u8; 16];
    (cdb[0], cdb[4], cdb[12]) = (0xE2, 0xA5, 20);
    Scsi { cdb, out: None, length: 20 }
}

/// Major, minor and build, each in four bytes. A version that cannot be real is none.
pub fn version(data: &[u8]) -> Option<Version> {
    let word = |at: usize| data.get(at..at + 4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]])).filter(|value| *value < 1000);
    Some(Version(word(0).filter(|major| *major > 0)?, word(4)?, word(8)?))
}

/// A read that only a complete command can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Full {
    Nvme(Command),
    /// The list of security protocols, or TCG Level 0 Discovery.
    SecurityReceive { protocol: u8, spsp: u16, length: u16 },
    /// The fixed request a Phison controller wants right before its information page. It carries no data.
    PhisonRequest,
    PhisonPage,
    SiliconMotionPage { page: u32, length: usize },
    /// One command of a controller's maker, or a standard page, as a recipe built it. It fetches data or carries none.
    Maker { entry: [u8; 64], length: usize },
}

/// The largest data step VLO's tools send.
const MOST: usize = 4096;
/// A JMicron hangs or returns wrong data when one log read is longer.
const JMICRON_LOG: usize = 512;

impl Full {
    pub fn length(self) -> usize {
        match self {
            Full::Nvme(command) => command.length(),
            Full::SecurityReceive { length, .. } => usize::from(length),
            Full::PhisonRequest => 0,
            Full::PhisonPage => 4096,
            Full::SiliconMotionPage { length, .. } | Full::Maker { length, .. } => length,
        }
    }
    fn entry(self) -> Option<[u8; 64]> {
        let mut entry = [0u8; 64];
        let mut word = |at: usize, value: u32| entry[at..at + 4].copy_from_slice(&value.to_le_bytes());
        match self {
            Full::Nvme(command) => return command.valid().then(|| command.submission()),
            Full::SecurityReceive { protocol, spsp, length } => {
                if !matches!((protocol, spsp, length), (0, 0, 512) | (1, 1, 2048)) {
                    return None;
                }
                word(0, 0x82);
                word(40, u32::from(protocol) << 24 | u32::from(spsp) << 8);
                word(44, u32::from(length));
            }
            // The last word of both is the controller's check value over the entry.
            Full::PhisonRequest => {
                word(0, 0xD0);
                word(52, 0xFAEF_FE6F);
                word(60, 0xD291_0000);
            }
            Full::PhisonPage => {
                word(0, 0xD2);
                word(40, 1024);
                word(48, 0x80);
                word(60, 0x0972_0000);
            }
            Full::SiliconMotionPage { page, length } => {
                if !matches!((page, length), (0x40, 2048) | (0x41 | 0x48 | 0x141, 4096)) {
                    return None;
                }
                word(0, 0xC2);
                word(40, length as u32 / 4);
                word(48, page);
                word(52, u32::from(page == 0x40));
            }
            Full::Maker { entry, length } => {
                // The two lowest bits of an opcode are the direction of its data.
                let known = matches!(entry[0], 0x02 | 0x06 | 0xC0..=0xFF) && entry[0] & 3 == if length > 0 { 2 } else { 0 };
                // 80FFh is the erase of a Phison controller.
                let erase = entry[48..52] == [0xFF, 0x80, 0, 0];
                return (known && !erase && length % 4 == 0 && entry[1..4] == [0; 3] && entry[8..40] == [0; 32]).then_some(entry);
            }
        }
        Some(entry)
    }
    /// The read as a JMicron can take it. The error and self-test logs are cut to their newest entries.
    fn for_jmicron(self) -> Option<Self> {
        match self {
            Full::Nvme(Command::Log { id, length }) if length > JMICRON_LOG => matches!(id, 1 | 6).then_some(Full::Nvme(Command::Log { id, length: JMICRON_LOG })),
            Full::Maker { entry, length } if entry[0] == 0x02 && length > JMICRON_LOG => None,
            other => Some(other),
        }
    }
}

/// The three steps for one read: the entry goes to the bridge, the data comes back, then the completion.
pub fn steps(chip: Chip, full: Full) -> Option<[Scsi; 3]> {
    let full = if chip == Chip::Jmicron { full.for_jmicron()? } else { full };
    let entry = full.entry()?;
    // What is behind the drive's answer in a data step is left over from earlier reads. It is cut off again.
    let length = full.length().div_ceil(512) * 512;
    if full.length() > MOST {
        return None;
    }
    let read = u8::from(length > 0);
    Some(match chip {
        Chip::Realtek => {
            let cdb = |opcode: u8, length: usize, step: u8| {
                let mut cdb = vec![0u8; 16];
                cdb[0] = opcode;
                cdb[1..3].copy_from_slice(&(length as u16).to_le_bytes());
                cdb[3] = step;
                cdb
            };
            let mut data = cdb(if length > 0 { 0xE4 } else { 0xE5 }, length, 0xF8);
            data[6] = read;
            [
                Scsi { cdb: cdb(0xE5, 64, 0xF7), out: Some(entry.to_vec()), length: 0 },
                Scsi { cdb: data, out: None, length },
                Scsi { cdb: cdb(0xE4, 16, 0xF9), out: None, length: 16 },
            ]
        }
        Chip::Asmedia => return None,
        Chip::Jmicron => {
            let mut packet = vec![0u8; 512];
            packet[..4].copy_from_slice(b"NVME");
            packet[8..72].copy_from_slice(&entry);
            let cdb = |step: u8, bytes: usize| {
                let mut cdb = vec![0u8; 12];
                (cdb[0], cdb[1]) = (0xA1, 0x80 | step);
                cdb[3..6].copy_from_slice(&(bytes as u32).to_be_bytes()[1..]);
                cdb
            };
            [
                Scsi { cdb: cdb(0, 512), out: Some(packet), length: 0 },
                Scsi { cdb: cdb(1 + read, length), out: None, length },
                Scsi { cdb: cdb(15, 512), out: None, length: 512 },
            ]
        }
    })
}

pub fn reply(chip: Chip, full: Full, data: &[u8], end: &[u8]) -> Result<Reply, BadReply> {
    let mut entry = [0u8; 16];
    let mut length = full.length();
    match (chip, end.len()) {
        // The bridge's own page: its mark, then the result at 8 and the last word of the completion at 20.
        (Chip::Jmicron, 24..) if end.starts_with(b"NVME") => {
            entry[..4].copy_from_slice(&end[8..12]);
            entry[12..].copy_from_slice(&end[20..24]);
            length = full.for_jmicron().ok_or(BadReply::Malformed)?.length();
        }
        (Chip::Realtek, 16) => entry.copy_from_slice(end),
        _ => return Err(BadReply::Malformed),
    }
    let dw0 = completion(&entry)?;
    let mut data = data.get(..length).ok_or(BadReply::Malformed)?.to_vec();
    // A shortened error log stays short: what was not read is not made up. The self-test log has one fixed length and keeps
    // 28 bytes for each entry behind its first four, so the last one is not whole.
    if length < full.length() && matches!(full, Full::Nvme(Command::Log { id: 6, .. })) {
        data.truncate(4 + 28 * 18);
        data.resize(full.length(), 0);
    }
    Ok(Reply { data, dw0 })
}

/// A page from a short command: all of it, or nothing.
pub(crate) fn whole(mut data: Vec<u8>, length: usize) -> Result<Reply, Failure> {
    if data.len() < length {
        return Err(Failure::Refused);
    }
    data.truncate(length);
    Ok(Reply { data, dw0: 0 })
}

/// A command that took this long had no answer: SSID's own limit is ten seconds, and a bridge answers in milliseconds.
pub(crate) const NO_ANSWER: Duration = Duration::from_secs(5);

/// USB adapters that did not answer, each as it was plugged in. They are sent nothing more until they are plugged in again.
static SILENT: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(crate) fn is_silent(driver: &Driver) -> bool {
    driver.usb.is_some() && SILENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(&driver.plugged)
}
/// What a failed command to a USB adapter means. One that took too long closes the adapter for this program.
pub(crate) fn after_failure(driver: &Driver, took: Duration, timed_out: bool, failure: Failure) -> Failure {
    if driver.usb.is_none() || !timed_out && took < NO_ANSWER {
        return failure;
    }
    if !is_silent(driver) {
        SILENT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(driver.plugged.clone());
    }
    Failure::Silent
}

type Sender<'a> = &'a dyn Fn(&[Scsi]) -> Result<Vec<Vec<u8>>, Failure>;

/// What is known about the bridge of one opened drive. Each question is asked once.
#[derive(Default)]
pub(crate) struct Bridge {
    version: Cell<Option<Result<Version, Failure>>>,
    ready: Cell<Option<Result<(), Failure>>>,
}

impl Bridge {
    pub(crate) fn version(&self, chip: Chip, send: Sender) -> Result<Version, Failure> {
        if chip != Chip::Realtek {
            return Err(Failure::Refused);
        }
        if let Some(known) = self.version.get() {
            return known;
        }
        let answer = send(&[version_command()]).and_then(|answers| version(&answers[0]).ok_or(Failure::Refused));
        self.version.set(Some(answer));
        answer
    }
    /// Whether complete commands may go out at all.
    fn ready(&self, chip: Chip, send: Sender) -> Result<(), Failure> {
        if let Some(known) = self.ready.get() {
            return known;
        }
        let answer = match chip {
            Chip::Realtek => self.version(chip, send).and_then(|version| if version.too_old() { Err(Failure::Refused) } else { Ok(()) }),
            Chip::Asmedia => Err(Failure::Refused),
            // Some of these chips take SATA drives too, and for those the first step means a reset. Only a chip that does not
            // know the ATA command at all has no SATA drive behind it. Any other answer proves nothing.
            Chip::Jmicron => match send(&[sat_command(AtaRead::Identify)]) {
                Err(Failure::UnknownCommand) => Ok(()),
                Ok(_) => Err(Failure::Refused),
                Err(other) => Err(other),
            },
        };
        self.ready.set(Some(answer));
        answer
    }
    pub(crate) fn full(&self, chip: Chip, full: Full, send: Sender) -> Result<Reply, Failure> {
        let steps = steps(chip, full).ok_or(Failure::Refused)?;
        self.ready(chip, send)?;
        let answers = send(&steps)?;
        reply(chip, full, &answers[1], &answers[2]).map_err(|bad| match bad {
            BadReply::Drive { kind, code } => Failure::Drive { kind, code },
            BadReply::Driver(_) | BadReply::Malformed => Failure::Refused,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn talk(chip: Chip, full: Full, answer: impl Fn(&Scsi) -> Result<Vec<u8>, Failure>) -> (Result<Reply, Failure>, Vec<u8>) {
        let asked = RefCell::new(Vec::new());
        let send = |commands: &[Scsi]| {
            commands.iter().map(|command| { asked.borrow_mut().push(command.cdb[0]); answer(command) }).collect()
        };
        let reply = Bridge::default().full(chip, full, &send);
        (reply, asked.into_inner())
    }
    #[test]
    fn a_makers_command_never_carries_data_to_the_drive() {
        let entry = |opcode: u8| { let mut entry = [0u8; 64]; entry[0] = opcode; entry };
        for chip in [Chip::Realtek, Chip::Jmicron] {
            assert!(steps(chip, Full::Maker { entry: entry(0xD2), length: 4096 }).is_some() && steps(chip, Full::Maker { entry: entry(0xD0), length: 0 }).is_some());
            for (opcode, length) in [(0xD1, 512), (0xD1, 0), (0xD0, 512), (0xD2, 0), (0x80, 0), (0x84, 0), (0x10, 0), (0x11, 512), (0xD2, 8192)] {
                assert!(steps(chip, Full::Maker { entry: entry(opcode), length }).is_none(), "{opcode:02X}h {length}");
            }
        }
        let mut erase = entry(0xD0);
        erase[48..50].copy_from_slice(&[0xFF, 0x80]);
        assert!(steps(Chip::Realtek, Full::Maker { entry: erase, length: 0 }).is_none());
        // A JMicron hangs at a long log.
        assert!(steps(Chip::Jmicron, Full::Maker { entry: entry(0x02), length: 4096 }).is_none() && steps(Chip::Realtek, Full::Maker { entry: entry(0x02), length: 4096 }).is_some());
    }

    const PAGE: &[u8] = include_bytes!("../fixtures/rtl9210-identify.bin");
    const IDENTIFY: Full = Full::Nvme(Command::IdentifyController);

    #[test]
    fn a_sata_drive_behind_a_jmicron_never_gets_the_step_that_resets_it() {
        let mut sector = vec![0u8; 512];
        for word in 10..47 {
            (sector[word * 2], sector[word * 2 + 1]) = (b'A', b'B');
        }
        // A whole answer, an empty one, and a drive that is not ready for an answer yet.
        for first in [Ok(sector), Ok(vec![0u8; 512]), Err(Failure::Refused), Err(Failure::Denied)] {
            let (reply, asked) = talk(Chip::Jmicron, IDENTIFY, |command| if command.cdb[0] == 0x85 { first.clone() } else { Ok(vec![0; command.length]) });
            assert_eq!((reply.is_err(), asked), (true, vec![0x85]), "{first:?}");
        }
        let (reply, asked) = talk(Chip::Jmicron, IDENTIFY, |command| match (command.cdb[0], command.cdb[1]) {
            (0x85, _) => Err(Failure::UnknownCommand),
            (_, 0x82) => Ok(PAGE.to_vec()),
            (_, 0x8F) => Ok([&b"NVME"[..], &[0; 508]].concat()),
            _ => Ok(Vec::new()),
        });
        assert_eq!((reply.unwrap().data, asked), (PAGE.to_vec(), vec![0x85, 0xA1, 0xA1, 0xA1]));
    }
    #[test]
    fn a_bridge_that_does_not_answer_is_left_alone_until_it_is_plugged_in_again() {
        let first = Driver { usb: Some((0x152D, 0x0583)), plugged: "made-up adapter, first time".into(), ..Default::default() };
        let quick = Duration::from_millis(3);
        assert_eq!(after_failure(&first, quick, false, Failure::Refused), Failure::Refused);
        assert!(!is_silent(&first));
        assert_eq!(after_failure(&first, Duration::from_secs(10), false, Failure::Refused), Failure::Silent);
        assert!(is_silent(&first) && !is_silent(&Driver { plugged: "made-up adapter, second time".into(), ..first.clone() }));
        let timed = Driver { plugged: "another made-up adapter".into(), ..first.clone() };
        assert_eq!((after_failure(&timed, quick, true, Failure::Refused), is_silent(&timed)), (Failure::Silent, true));
        // A drive on its own link is none of this.
        assert_eq!(after_failure(&Driver { usb: None, ..first }, Duration::from_secs(10), true, Failure::Refused), Failure::Refused);

        let (reply, asked) = talk(Chip::Jmicron, IDENTIFY, |_| Err(Failure::Silent));
        assert_eq!((reply, asked), (Err(Failure::Silent), vec![0x85]), "nothing goes out after the first silence");
    }
    #[test]
    fn a_page_or_completion_that_came_short_is_not_an_answer() {
        assert_eq!(whole(vec![7; 600], 512).map(|reply| reply.data.len()), Ok(512));
        assert_eq!((whole(vec![7; 511], 512), whole(Vec::new(), 512)), (Err(Failure::Refused), Err(Failure::Refused)));
        assert_eq!(reply(Chip::Realtek, IDENTIFY, PAGE, &[0; 16]).map(|reply| reply.data.len()), Ok(4096));
        for (data, end) in [(PAGE, &[][..]), (PAGE, &[0; 15][..]), (&PAGE[..4095], &[0; 16][..]), (&[][..], &[0; 16][..])] {
            assert_eq!(reply(Chip::Realtek, IDENTIFY, data, end), Err(BadReply::Malformed));
        }
        assert_eq!(reply(Chip::Jmicron, IDENTIFY, PAGE, b"NVME"), Err(BadReply::Malformed));
    }
    #[test]
    fn descriptors_are_asked_for_once_until_the_adapter_is_plugged_in_again() {
        let asked = Cell::new(0);
        let ask = |answer| { asked.set(asked.get() + 1); answer };
        let adapter = |plugged: &str| Driver { usb: Some((0x1234, 0x5678)), plugged: plugged.into(), ..Default::default() };
        let (a, b, c) = (adapter("made-up adapter A"), adapter("made-up adapter B"), adapter("made-up adapter C"));
        let (yes, no) = (Some(Layout::Asmedia), Some(Layout::Other));
        assert!(asmedia_once(&a, || ask(yes)) && asmedia_once(&a, || ask(no)));
        assert!(!asmedia_once(&b, || ask(no)) && !asmedia_once(&b, || ask(yes)));
        assert_eq!(asked.get(), 2);
        assert!(asmedia_once(&adapter("made-up adapter A, second time"), || ask(yes)));
        // Named without proof only so that rights can be asked for. With them it is looked at again.
        let rights = adapter("made-up adapter, needs rights");
        assert!(asmedia_once(&rights, || Some(Layout::NeedsRights)) && !asmedia_once(&rights, || no));
        // One that hangs on the question is not asked a second time.
        let slow = adapter("made-up adapter, hangs");
        assert!(!asmedia_once(&slow, || { std::thread::sleep(SLOW_DESCRIPTION); None }) && is_silent(&slow));
        assert!(!asmedia_once(&slow, || panic!("asked again")));
        // A question that failed says nothing, so it is asked again, but not once the adapter is silent.
        assert!(!asmedia_once(&c, || ask(None)));
        assert_eq!(asked.get(), 4);
        after_failure(&c, Duration::ZERO, true, Failure::Refused);
        assert!(!asmedia_once(&c, || ask(yes)));
        assert_eq!(asked.get(), 4);
        after_failure(&a, Duration::ZERO, true, Failure::Refused);
        assert!(asmedia_once(&a, || ask(None)), "what is known stays known");
    }
    #[test]
    fn an_asmedia_is_never_sent_a_command_in_several_steps() {
        assert_eq!(talk(Chip::Asmedia, IDENTIFY, |_| Ok(Vec::new())), (Err(Failure::Refused), vec![]));
    }
}
