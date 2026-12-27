//! Phison's NVMe controllers. Every command is a block of 64 bytes with a check value, and right before it goes one that carries a
//! fixed number. The page with the layout and the maker's four logs are answered at any time.
use crate::{phison_e7, text, Bus, Command, Data, Drive, Found, Nvme, Recipe, Session};

pub const READ: Recipe = Recipe {
    id: "phison-nvme",
    maker: "Phison",
    chips: "the flash ID and four logs, also of a locked controller",
    bus: Bus::Nvme,
    sends: "SSID asks the controller for its page with the flash layout and for four logs of the maker. Right before each of them goes a request with a fixed number whose effect is not known. Nothing is unlocked, loaded or written. Experimental: the same five were read from one locked E18 before, under Linux, and from nothing else.",
    fits,
    allows: |command| *command == key() || [information(), log(0xC4, 0), log(0xC5, 0), log(0xC6, 0), health()].contains(command),
    read,
};

pub(crate) fn fits(drive: &Drive) -> bool {
    drive.pci.0 == 0x1987
}

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |sum: u16, byte| (0..8).fold(sum ^ u16::from(*byte) << 8, |sum, _| if sum & 0x8000 != 0 { sum << 1 ^ 0x1021 } else { sum << 1 }))
}

/// The 64 bytes of a command as they go out.
pub fn bytes_of(nvme: &Nvme) -> [u8; 64] {
    let mut bytes = [0u8; 64];
    bytes[..4].copy_from_slice(&(u32::from(nvme.opcode) | nvme.flags << 8).to_le_bytes());
    bytes[4..8].copy_from_slice(&nvme.nsid.to_le_bytes());
    for (at, word) in nvme.words.into_iter().enumerate() {
        bytes[40 + at * 4..44 + at * 4].copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// Puts the check value into the last two bytes, the high one first.
pub(crate) fn checked(mut nvme: Nvme) -> Nvme {
    nvme.words[5] = 0;
    let [high, low] = crc16(&bytes_of(&nvme)).to_be_bytes();
    nvme.words[5] = u32::from_le_bytes([0, 0, high, low]);
    nvme
}

/// D0h carries nothing, D1h data to the drive and D2h data from it.
pub(crate) fn command(opcode: u8, twelve: u32, thirteen: u32, fourteen: u32, data: Data) -> Command {
    let ten = match &data { Data::In(length) => length / 4, Data::Out(bytes) => bytes.len() / 4, Data::None => 0 };
    Command::Phison(checked(Nvme { opcode, words: [ten as u32, 0, twelve, thirteen, fourteen, 0], data, ..Nvme::default() }))
}

/// The request with the fixed number.
pub fn key() -> Command {
    Command::Phison(phison_e7::key())
}

pub fn information() -> Command {
    command(0xD2, 0x80, 0, 0, Data::In(4096))
}

pub(crate) fn log(number: u32, at: u32) -> Command {
    command(0xD2, 0x2FF, number, at, Data::In(4096))
}

pub(crate) fn health() -> Command {
    log(0xFFC0, 0)
}

/// The fixed number and then one command. Without an answer to the first the second is not sent.
pub(crate) fn after_key(session: &mut Session, command: Command) -> Result<Vec<u8>, String> {
    session.send(key())?;
    session.send(command).map(|reply| reply.data)
}

/// What the page says about the lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lock {
    pub generation: u8,
    pub state: u8,
    pub number: u16,
    pub controller: u16,
}

pub(crate) fn lock(page: &[u8]) -> Lock {
    let controller = page[0x192..0x196].iter().try_fold(0u16, |sum, digit| digit.is_ascii_digit().then(|| sum * 10 + u16::from(digit - b'0'))).unwrap_or(0);
    Lock { generation: page[0x179], state: page[0x17A], number: u16::from_be_bytes([page[0x180], page[0x181]]), controller }
}

/// The page starts with the same four numbers on every controller, and its name and firmware stand at 190h.
pub(crate) fn known(page: &[u8]) -> bool {
    page.len() == 4096 && page[0x190..0x192] == *b"PS" && page[0x192..0x196].iter().all(u8::is_ascii_digit)
}

pub(crate) fn layout(found: &mut Found, page: &[u8]) {
    let lock = lock(page);
    let chip = lock.controller.saturating_sub(5000);
    found.controller = Some(format!("Phison PS{}-E{chip}", lock.controller));
    let firmware = text(&page[0x19A..0x1A2]);
    if !firmware.is_empty() {
        found.firmware = Some(firmware);
    }
    if let 8 | 12 | 13 | 15 | 16 | 17 | 18 | 19 | 21 | 27 | 31 = chip {
        phison_e7::layout(found, chip as u8, page, None);
    }
    if chip != 8 && matches!(lock.generation, 2 | 3) {
        found.fact("Firmware lock", match (lock.generation, lock.state) { (_, 1) => "on".to_string(), (2, 3) => "open".to_string(), (_, 3) => "state 3, which can be open or still locked".to_string(), (_, other) => format!("state {other}") });
    }
}

fn read(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    let page = after_key(session, information())?;
    if !known(&page) {
        return Err("The drive did not answer as a Phison controller does, so SSID stopped there.".to_string());
    }
    layout(&mut found, &page);
    // VLO's tool stopped asking an E26 for the maker's health log, together with pages that halted one.
    let left_out = &page[0x190..0x196] == b"PS5026" || &page[0x19A..0x19D] == b"EQR";
    if left_out {
        found.notes.push("SSID does not ask this controller for the maker's health log. VLO's tool leaves it out there too, and other pages it left out with it had halted a drive.".to_string());
    }
    found.pages.push(("e12_sysinfo.bin".to_string(), page));
    for (name, wanted) in [("e12_id_c4.bin", log(0xC4, 0)), ("e12_infoblock_c5.bin", log(0xC5, 0)), ("e12_hist_c6.bin", log(0xC6, 0)), ("e12_smart.bin", health())] {
        if left_out && name == "e12_smart.bin" { continue; }
        let answer = after_key(session, wanted);
        let page = session.kept(&mut found, name, answer);
        // One flash ID for every chip enable, in the page with the names of the controller.
        if let Some(page) = page.filter(|page| name == "e12_id_c4.bin" && page.starts_with(b"ID\x01\0")) {
            let id = &page[0xEA0..0xEA8];
            if !matches!(id[0], 0 | 0xFF) {
                found.bank("Every bank".to_string(), id);
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_values_are_those_of_the_recorded_commands() {
        let last = |command: Command| if let Command::Phison(nvme) = command { nvme.words[5] } else { 0 };
        assert_eq!(last(information()), 0x0972_0000);
        assert_eq!(last(key()), 0xD291_0000);
        assert_eq!(last(log(0xC4, 0)), 0xC9D5_0000);
    }

    #[test]
    fn an_e26_is_not_asked_for_the_makers_health_log() {
        struct Answers(&'static [u8; 6], usize, bool);
        impl crate::Wire for Answers {
            fn send(&mut self, command: &Command) -> Result<crate::Reply, crate::Fault> {
                self.1 += usize::from(*command != key());
                self.2 |= *command == health();
                let mut page = vec![0; 4096];
                page[0x190..0x196].copy_from_slice(self.0);
                Ok(crate::Reply { data: if *command == key() { Vec::new() } else { page }, ..crate::Reply::default() })
            }
        }
        for (name, asked) in [(b"PS5018", 5), (b"PS5026", 4)] {
            let mut drive = Answers(name, 0, false);
            crate::run_alone(&READ, &Drive { pci: (0x1987, 0), ..Drive::default() }, &mut drive).0.unwrap();
            assert_eq!((drive.1, drive.2), (asked, asked == 5));
        }
    }

    #[test]
    fn a_page_of_letters_is_no_controller_page() {
        assert!(!known(&[b'P'; 4096]) && !known(&[0; 4096]) && !known(b"PS5018"));
    }
}
