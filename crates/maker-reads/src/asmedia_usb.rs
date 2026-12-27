//! ASMedia's USB adapter chips (ASM105x, ASM115x, ASM2x5 and ASM236x). Both commands go to the adapter, not to the drive behind
//! it: E4h reads the adapter's memory, where its running firmware keeps its version at 07F0h, and E2h reads the 64 KB of the
//! adapter's firmware memory. Taken from asm_fw_reader 0.211a; asm_fw_ver 0.2a finds the version in a saved copy the same way.
use crate::{Bus, Command, Data, Found, Recipe, Scsi, Session};

pub const READ: Recipe = Recipe {
    id: "asmedia-usb",
    maker: "ASMedia",
    chips: "ASM105x, ASM115x, ASM2x5 and ASM236x USB adapters",
    bus: Bus::Usb,
    sends: "SSID sends one maker's command to the USB adapter, not to the drive, and reads 7 bytes with the version of its firmware; nothing is written. If its USB number does not tell that it is one of ASMedia, SSID asks a second time, because another maker's adapter could do something else with the command. Experimental: never tried on a real adapter.",
    fits: |_| false,
    allows: |command| *command == version_command(),
    read: |session| read(session, false),
};

pub const FIRMWARE: Recipe = Recipe {
    id: "asmedia-usb-firmware",
    maker: "ASMedia",
    chips: "ASM105x, ASM115x, ASM2x5 and ASM236x USB adapters (copy of the adapter's firmware)",
    bus: Bus::Usb,
    sends: "SSID sends two maker's commands to the USB adapter, not to the drive: one reads the version of its firmware, one reads 64 KB of the firmware into a file; nothing is written. If its USB number does not tell that it is one of ASMedia, SSID asks a second time, because another maker's adapter could do something else with the commands. An adapter without its own firmware memory can return useless bytes. Experimental: never tried on a real adapter.",
    fits: |_| false,
    allows: |command| *command == version_command() || *command == image_command(),
    read: |session| read(session, true),
};

const IMAGE: usize = 0x1_0000;

fn version_command() -> Command {
    Command::Scsi(Scsi { cdb: vec![0xE4, 7, 0, 0x07, 0xF0, 0], data: Data::In(7) })
}

fn image_command() -> Command {
    Command::Scsi(Scsi { cdb: vec![0xE2, 0, 0, 1, 0, 0], data: Data::In(IMAGE) })
}

fn version(bytes: &[u8]) -> String {
    format!("{:02X}{:02X}{:02X}_{:02X}_{:02X}_{:02X}", bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5])
}

/// The version that a firmware image writes to 07F0h when it starts, found by following its code from the place where it loads
/// that address: the version, and how many bytes the code stores.
fn image_version(image: &[u8]) -> Option<([u8; 6], usize)> {
    let start = image.windows(4).position(|four| four == [0x90, 0x07, 0xF0, 0x74])?;
    let byte = |at: usize| image.get(start + at).copied().unwrap_or(0);
    let (mut at, mut address, mut value, mut stored) = (0, 0usize, 0u8, 0);
    let mut version = [0u8; 6];
    loop {
        match byte(at) {
            // Add one to the value, take one away, or clear it.
            0x04 => value = value.wrapping_add(1),
            0x14 => value = value.wrapping_sub(1),
            0xE4 => value = 0,
            // Load a value, or an address.
            0x74 => { value = byte(at + 1); at += 1; }
            0x90 => { address = usize::from(u16::from_be_bytes([byte(at + 1), byte(at + 2)])); at += 2; }
            0xA3 => address += 1,
            // Store the value at the address.
            0xF0 => {
                if let Some(place) = address.checked_sub(0x07F0).and_then(|place| version.get_mut(place)) {
                    *place = value;
                }
                stored += 1;
            }
            _ => {}
        }
        at += 1;
        if address > 0x07F6 || byte(at) == 0x90 || at >= 0x28 {
            break;
        }
    }
    (stored > 0).then_some((version, stored))
}

fn read(session: &mut Session, firmware: bool) -> Result<Found, String> {
    let mut found = Found::default();
    let answer = session.send(version_command()).map(|reply| reply.data);
    // Without a version the adapter does not answer as one of these, so nothing more is sent.
    let Some(running) = session.kept(&mut found, "Adapter firmware version", answer) else { return Ok(found) };
    let running_text = version(&running);
    found.fact("Firmware version running", &running_text);
    found.firmware = Some(running_text);
    if !firmware {
        return Ok(found);
    }
    // The version starts with a date, two digits each for year, month and day.
    if !(running[..3].iter().all(|byte| byte >> 4 < 10 && byte & 0xF < 10) && (1..=0x12).contains(&running[1]) && (1..=0x31).contains(&running[2])) {
        found.notes.push("The version does not start with a date, as the version of an ASMedia adapter does. So SSID did not ask for the firmware.".to_string());
        return Ok(found);
    }

    let answer = session.send(image_command()).map(|reply| reply.data);
    let Some(image) = session.kept(&mut found, "Adapter firmware image", answer) else { return Ok(found) };
    match image_version(&image) {
        Some((in_image, stored)) => {
            found.fact("Firmware version in the image", version(&in_image));
            found.fact("Version bytes the image sets", stored);
            if in_image[..] != running[..6] {
                found.notes.push("The adapter runs another version than its firmware memory holds. That can mean the copy in memory is damaged and the adapter runs the firmware built into the chip.".to_string());
            }
        }
        None => found.notes.push("No version was found in the firmware image.".to_string()),
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use crate::{jmicron_usb, run_alone, Command, Data, Drive, Fault, Reply, Scsi, Wire};

    /// An adapter of another kind. Its answers begin with this byte and count up.
    struct Other(u8);

    impl Wire for Other {
        fn send(&mut self, command: &Command) -> Result<Reply, Fault> {
            let Command::Scsi(Scsi { data: Data::In(length), .. }) = command else { return Err(Fault::Refused("refused".into())) };
            Ok(Reply { data: (0..*length).map(|at| self.0.wrapping_add(at as u8)).collect(), ..Reply::default() })
        }
    }

    #[test]
    fn an_answer_that_is_not_from_one_of_these_ends_the_run() {
        for byte in [0x3A, 0x90, 0xF0] {
            for recipe in [&super::FIRMWARE, &jmicron_usb::FIRMWARE] {
                let (found, sent) = run_alone(recipe, &Drive::default(), &mut Other(byte));
                let notes = found.expect("what was read").notes;
                assert!(sent == 1 && notes.iter().any(|note| note.contains("So SSID")), "{} {byte:X} {sent} {notes:?}", recipe.id);
            }
        }
    }
}
