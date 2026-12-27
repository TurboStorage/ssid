//! What a read could leave behind on a drive, and how it goes away again: SMART that was off before.
use crate::{u16_at, Ata, Bus, Command, Data, Fault, Scsi, Session};

/// Whether SMART was on before the run, and the command that turned it on.
#[derive(Default)]
pub(crate) struct Smart {
    /// None when the drive did not say.
    before: Option<bool>,
    turned_on: Option<Command>,
}

/// What the drive says about SMART in the answer in which it describes itself. None when that part of it does not count.
fn smart_is_on(identify: &[u8]) -> Option<bool> {
    let (known, supported) = (u16_at(identify, 174) & 0xC000 == 0x4000, u16_at(identify, 164) & 1 != 0);
    (identify.len() >= 512 && known && supported).then(|| u16_at(identify, 170) & 1 != 0)
}

/// The same command with other features and nothing else changed, when it is the one that turns SMART on.
fn with_features(command: &Command, features: u8) -> Option<Command> {
    match command {
        Command::Ata(ata) if ata.registers[0] == 0xD8 && ata.registers[6] == 0xB0 => {
            let mut other = ata.clone();
            other.registers[0] = features;
            Some(Command::Ata(other))
        }
        Command::Scsi(scsi) if scsi.cdb.len() == 12 && scsi.cdb[0] == 0xA1 && scsi.cdb[3] == 0xD8 && scsi.cdb[9] == 0xB0 => {
            let mut other = scsi.clone();
            other.cdb[3] = features;
            Some(Command::Scsi(other))
        }
        _ => None,
    }
}

fn describe_yourself(bus: Bus) -> Command {
    match bus {
        Bus::Usb => Command::Scsi(Scsi { cdb: vec![0xA1, 0x08, 0x0E, 0, 1, 0, 0, 0, 0, 0xEC, 0, 0], data: Data::In(512) }),
        _ => Command::Ata(Ata { registers: [0, 1, 0, 0, 0, 0xA0, 0xEC], data: Data::In(512), ..Ata::default() }),
    }
}

impl Session<'_> {
    fn ask_about_smart(&mut self) -> Option<bool> {
        self.wire.send(&describe_yourself(self.recipe.bus)).ok().and_then(|reply| smart_is_on(&reply.data))
    }

    /// Before the run: whether SMART is on. A SATA drive has said it already when it named itself.
    pub(crate) fn note_smart(&mut self) {
        if self.recipe.turns_smart_on() {
            self.smart.before = if self.recipe.bus == Bus::Sata { smart_is_on(&self.drive.identify) } else { self.ask_about_smart() };
        }
    }

    pub(crate) fn note_setting(&mut self, command: &Command) {
        if with_features(command, 0xD8).is_some() {
            self.smart.turned_on = Some(command.clone());
        }
    }

    /// After the run: SMART goes back to what it was, and the drive is asked whether it did.
    pub(crate) fn smart_back(&mut self) -> Option<String> {
        let sent = self.smart.turned_on.take()?;
        match self.smart.before {
            Some(true) => None,
            None => Some("The drive did not say whether SMART was on before this read. It is on now, and SSID left it on.".to_string()),
            Some(false) => {
                let answer = self.wire.send(&with_features(&sent, 0xD9)?);
                Some(match (self.ask_about_smart(), answer) {
                    (Some(false), _) => "SMART was off before this read. SSID turned it off again, and the drive says that it is off.".to_string(),
                    (_, Err(Fault::Refused(why) | Fault::Lost(why))) => format!("SMART was off before this read, and SSID could not turn it off again. {why}"),
                    (Some(true), Ok(_)) => "SMART was off before this read. SSID told the drive to turn it off again, but the drive says that it is still on.".to_string(),
                    (None, Ok(_)) => "SMART was off before this read. SSID told the drive to turn it off again, but could not check that it did.".to_string(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run, Drive, Reply, Wire, RECIPES};

    /// A drive that keeps SMART on or off.
    struct Disk {
        smart: bool,
        /// It takes no command that turns SMART off.
        stubborn: bool,
    }

    fn identify(smart: bool) -> Vec<u8> {
        let mut page = vec![0u8; 512];
        for (word, value) in [(82, 1u16), (85, u16::from(smart)), (87, 0x4000)] { page[word * 2..word * 2 + 2].copy_from_slice(&value.to_le_bytes()); }
        page
    }

    impl Wire for Disk {
        fn send(&mut self, command: &Command) -> Result<Reply, Fault> {
            match command {
                Command::Ata(ata) if ata.registers[6] == 0xEC => Ok(Reply { data: identify(self.smart), ..Reply::default() }),
                Command::Ata(ata) if ata.registers[6] == 0xB0 && matches!(ata.registers[0], 0xD8 | 0xD9) => {
                    if self.stubborn && ata.registers[0] == 0xD9 { return Err(Fault::Refused("refused".into())); }
                    self.smart = ata.registers[0] == 0xD8;
                    Ok(Reply::default())
                }
                Command::Ata(Ata { data: Data::In(length), .. }) | Command::Scsi(Scsi { data: Data::In(length), .. }) => Ok(Reply { data: vec![0x5A; *length], ..Reply::default() }),
                _ => Ok(Reply::default()),
            }
        }
    }

    #[test]
    fn smart_is_as_it_was_after_every_run() {
        for recipe in RECIPES.iter().filter(|recipe| recipe.turns_smart_on() && recipe.bus == Bus::Sata) {
            for (before, stubborn) in [(true, false), (false, false), (false, true)] {
                let mut drive = Disk { stubborn, smart: before };
                let ran = run(recipe, &Drive { identify: identify(before), ..Drive::default() }, &mut drive);
                assert_eq!(drive.smart, before || stubborn, "{}", recipe.id);
                let notes = ran.found.map_or_else(|why| why, |found| found.notes.join(" "));
                assert_eq!(notes.contains("SMART was off before this read"), !before, "{} {notes}", recipe.id);
                assert_eq!(notes.contains("could not turn it off"), stubborn, "{} {notes}", recipe.id);
            }
        }
    }

    #[test]
    fn a_drive_says_whether_smart_is_on() {
        assert_eq!([smart_is_on(&identify(true)), smart_is_on(&identify(false)), smart_is_on(&[0; 512]), smart_is_on(&[])], [Some(true), Some(false), None, None]);
    }
}
