//! JMicron's USB adapter chips. Every command goes to the adapter, not to the drive behind it: E0h F4h E7h reads its chip name
//! and firmware version, READ BUFFER (3Ch) reads the size of the firmware and the firmware itself, and DFh 10h reads the settings
//! the adapter stores. The JMS581 and JMS586 take longer forms. Taken from jms_fw_reader 0.22a. That tool can also write the
//! stored settings, with an option of its own. SSID has no such write.
use crate::{Bus, Command, Data, Found, Recipe, Scsi, Session};

pub const READ: Recipe = Recipe {
    id: "jmicron-usb",
    maker: "JMicron",
    chips: "JMS576, JMS578, JMS579, JMS580, JMS581, JMS583, JMS901 and JMS586 USB adapters",
    bus: Bus::Usb,
    sends: "SSID sends two maker's commands to the USB adapter, not to the drive, and reads its chip name, firmware version and firmware size; nothing is written. If its USB number does not tell that it is one of JMicron, SSID asks a second time, because another maker's adapter could do something else with the commands. Experimental: never tried on a real adapter.",
    fits: |_| false,
    allows: |command| *command == version_command() || is_size(command),
    read: |session| read(session, false),
};

pub const FIRMWARE: Recipe = Recipe {
    id: "jmicron-usb-firmware",
    maker: "JMicron",
    chips: "JMS576, JMS578, JMS579, JMS580, JMS581, JMS583, JMS901 and JMS586 USB adapters (copy of the adapter's firmware)",
    bus: Bus::Usb,
    sends: "SSID sends maker's commands to the USB adapter, not to the drive, and reads up to 512 KB of its firmware and its stored settings, which can hold its serial number, into a file; nothing is written. If its USB number does not tell that it is one of JMicron, SSID asks a second time, because another maker's adapter could do something else with the commands. An adapter without its own firmware memory can return useless bytes. Experimental: never tried on a real adapter.",
    fits: |_| false,
    allows: |command| *command == version_command() || is_size(command) || is_block(command) || is_settings(command),
    read: |session| read(session, true),
};

/// The most of the firmware that is read, in units of 256 bytes.
const MOST: u16 = 0x800;

/// A command of 10 bytes, or of 12 for the JMS581 and JMS586.
fn scsi(mut cdb: Vec<u8>, later: bool, length: usize) -> Command {
    if later {
        cdb.resize(12, 0);
    }
    Command::Scsi(Scsi { cdb, data: Data::In(length) })
}

fn version_command() -> Command {
    Command::Scsi(Scsi { cdb: vec![0xE0, 0xF4, 0xE7, 0, 0, 0, 0, 0, 0, 0, 0, 0], data: Data::In(16) })
}

fn size_command(later: bool) -> Command {
    scsi(vec![0x3C, 3, 1, 0, 0, 0, 0, 0, 4, 0], later, 4)
}

/// How many units of 256 bytes one command reads.
fn step(later: bool) -> u16 {
    if later { 16 } else { 4 }
}

fn block_command(at: u16, later: bool) -> Command {
    let [high, low] = at.to_be_bytes();
    let length = usize::from(step(later)) * 256;
    let [_, _, long, short] = (length as u32).to_be_bytes();
    scsi(vec![0x3C, 1, 1, high, low, 0, 0, long, short, 0], later, length)
}

/// The settings. The older chips are told where they are: 12 units behind the firmware.
fn settings_command(units: u16, later: bool) -> Command {
    let (cdb, length) = if later {
        (vec![0xDF, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xF3], 0x1000)
    } else {
        let [high, low] = (units + 12).to_be_bytes();
        (vec![0xDF, 0x10, 0, 2, 0, 0, 0, 0, high, low, 0, 0xFA], 0x200)
    };
    Command::Scsi(Scsi { cdb, data: Data::In(length) })
}

fn is_size(command: &Command) -> bool {
    *command == size_command(false) || *command == size_command(true)
}

fn is_block(command: &Command) -> bool {
    let Command::Scsi(Scsi { cdb, .. }) = command else { return false };
    let (Some(&high), Some(&low)) = (cdb.get(3), cdb.get(4)) else { return false };
    let (at, later) = (u16::from_be_bytes([high, low]), cdb.len() == 12);
    at < MOST && at % step(later) == 0 && *command == block_command(at, later)
}

fn is_settings(command: &Command) -> bool {
    let Command::Scsi(Scsi { cdb, .. }) = command else { return false };
    let (Some(&high), Some(&low)) = (cdb.get(8), cdb.get(9)) else { return false };
    let units = u16::from_be_bytes([high, low]).checked_sub(12).filter(|units| *units <= MOST);
    *command == settings_command(0, true) || units.is_some_and(|units| *command == settings_command(units, false))
}

fn read(session: &mut Session, firmware: bool) -> Result<Found, String> {
    let mut found = Found::default();
    let answer = session.send(version_command()).map(|reply| reply.data);
    let Some(version) = session.kept(&mut found, "Adapter version", answer) else { return Ok(found) };
    if !version[8..11].iter().all(u8::is_ascii_digit) {
        found.notes.push("The answer holds no chip name, as the answer of a JMicron adapter does. So SSID sent nothing more.".to_string());
        return Ok(found);
    }
    let chip: String = version[8..11].iter().map(|byte| char::from(*byte)).collect();
    found.controller = Some(format!("jm{chip}"));
    found.firmware = Some(format!("{:02X}_{:02X}_{:02X}_{:02X}", version[12], version[13], version[14], version[15]));
    if version[12..16] == [0; 4] {
        found.notes.push("The adapter runs the firmware built into the chip.".to_string());
    }
    let later = matches!(version[4..6], [5, 0x81] | [5, 0x86]);

    let answer = session.send(size_command(later)).map(|reply| reply.data);
    let Some(size) = session.kept(&mut found, "Adapter firmware size", answer) else { return Ok(found) };
    let units = u16::from_be_bytes([size[1], size[2]]);
    found.fact("Firmware size in bytes", u32::from(units) * 256);
    if firmware {
        copy(session, &mut found, units, later);
    }
    Ok(found)
}

/// The firmware and behind it the stored settings, in one file.
fn copy(session: &mut Session, found: &mut Found, units: u16, later: bool) {
    if units == 0 {
        found.notes.push("The adapter gives no size for its firmware, so none was read.".to_string());
        return;
    }
    if units > MOST {
        found.notes.push("The size the adapter gives is more than 512 KB, so only 512 KB were read.".to_string());
    }
    let whole = units <= MOST;
    let units = units.min(MOST);
    let mut image = Vec::new();
    for at in (0..units).step_by(usize::from(step(later))) {
        match session.send(block_command(at, later)) {
            Ok(reply) => image.extend_from_slice(&reply.data),
            Err(why) => {
                found.notes.push(format!("Firmware at byte {}: {why}", u32::from(at) * 256));
                if !image.is_empty() {
                    found.pages.push(("Adapter firmware, not complete".to_string(), image));
                }
                return;
            }
        }
    }
    image.truncate(usize::from(units) * 256);
    // The older chips keep the settings behind the end of the firmware, and that is not where the copy ends when it was cut.
    let settings = if whole || later { session.send(settings_command(units, later)).map(|reply| reply.data) } else { Err("not read, because the firmware was not read to its end.".to_string()) };
    let settings = settings.map_err(|why| found.notes.push(format!("The stored settings: {why}"))).unwrap_or_default();
    // The first 512 bytes of the settings count too when the whole is looked at.
    if image.iter().chain(settings.iter().take(0x200)).all(|byte| *byte == 0) {
        found.notes.push("The adapter's firmware is empty.".to_string());
        return;
    }
    let name = if settings.is_empty() { "Adapter firmware" } else { "Adapter firmware and settings" };
    image.extend_from_slice(&settings);
    found.pages.push((name.to_string(), image));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run_alone, Drive, Fault, Reply, Wire};

    /// An adapter with 1536 bytes of firmware: two commands of 1 KB, of which half of the second belongs to it.
    struct Adapter {
        refuses: u8,
    }

    impl Wire for Adapter {
        fn send(&mut self, command: &Command) -> Result<Reply, Fault> {
            let Command::Scsi(Scsi { cdb, data: Data::In(length) }) = command else { return Err(Fault::Refused("refused".into())) };
            let data = match (cdb[0], cdb[1]) {
                (0xE0, _) => b"MADE\x05\x83\0\x00583\0\x02\x19\x04\x07".to_vec(),
                (0x3C, 3) => vec![0x5A, 0, 6, 0x5B],
                (code, _) if code == self.refuses && (code != 0x3C || cdb[4] == 4) => return Err(Fault::Refused("refused".into())),
                (0x3C, _) => vec![cdb[4] + 1; *length],
                _ => vec![0xEE; *length],
            };
            Ok(Reply { data, ..Reply::default() })
        }
    }

    fn pages(refuses: u8) -> Vec<(String, Vec<u8>)> {
        let found = run_alone(&FIRMWARE, &Drive::default(), &mut Adapter { refuses }).0.unwrap();
        found.pages.into_iter().filter(|(name, _)| name.starts_with("Adapter firmware") && !name.ends_with("size")).collect()
    }

    #[test]
    fn the_file_is_the_firmware_at_its_size_and_then_the_settings() {
        let firmware = [vec![1; 1024], vec![5; 512]].concat();
        assert_eq!(pages(0), [("Adapter firmware and settings".to_string(), [firmware.clone(), vec![0xEE; 512]].concat())]);
        assert_eq!(pages(0xDF), [("Adapter firmware".to_string(), firmware)]);
        assert_eq!(pages(0x3C), [("Adapter firmware, not complete".to_string(), vec![1; 1024])]);
    }
}
