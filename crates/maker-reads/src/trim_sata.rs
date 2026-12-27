//! What a SATA drive says about TRIM: the forms it takes and what it promises to read back afterwards. It comes from the drive's
//! IDENTIFY answer and two logs, all standard ATA. Taken from trim_info 0.3a. Nothing is trimmed and nothing is written.
use crate::{u16_at, u32_at, u64_at, Ata, Bus, Command, Data, Found, Recipe, Session};

pub const READ: Recipe = Recipe {
    id: "trim-sata",
    maker: "Any maker",
    chips: "every SATA drive, what it says about TRIM",
    bus: Bus::Sata,
    sends: "SSID reads one or two of the drive's standard logs, one 512 byte page each; nothing is trimmed or written. The rest comes from the answer in which the drive describes itself. Experimental: never tried on a real drive.",
    fits: |_| true,
    allows: |command| *command == log_command(0) || *command == log_command(0x13),
    read,
};

/// The log for queued commands.
const QUEUED: u8 = 0x13;

/// The first page of a log (READ LOG EXT).
fn log_command(log: u8) -> Command {
    Command::Ata(Ata { registers: [0, 1, log, 0, 0, 0, 0x2F], upper: Some([0; 5]), data: Data::In(512), ..Ata::default() })
}

fn yes(said: bool) -> &'static str {
    if said { "yes" } else { "no" }
}

fn page(session: &mut Session, found: &mut Found, name: &str, log: u8) -> Option<Vec<u8>> {
    match session.send(log_command(log)) {
        Ok(reply) => {
            found.pages.push((name.to_string(), reply.data.clone()));
            Some(reply.data)
        }
        Err(why) => {
            found.notes.push(format!("{name}: {why}"));
            None
        }
    }
}

fn read(session: &mut Session) -> Result<Found, String> {
    let identify = &session.drive.identify;
    if identify.len() < 512 {
        return Err("The drive's description of itself is not there, so nothing was sent.".to_string());
    }
    let mut found = Found::default();
    let word = |number: usize| u16_at(identify, number * 2);
    let short = u64::from(u32_at(identify, 120));
    let long = (word(83) & 1 << 10 != 0).then(|| u64_at(identify, 200));
    found.fact("Size in MB", long.unwrap_or(short) / 2048);
    found.fact("Sectors (28 bit)", short);
    if let Some(long) = long {
        found.fact("Sectors (48 bit)", long);
    }
    let trim = word(169) & 1 != 0;
    found.fact("TRIM", yes(trim));
    if trim {
        let same = word(69) & 1 << 14 != 0;
        found.fact("Same data every time after TRIM", yes(same));
        found.fact("Zeros after TRIM", yes(same && word(69) & 1 << 5 != 0));
        match word(105) {
            0 => found.fact("Most 512 byte blocks of ranges in one TRIM", "not stated"),
            most => found.fact("Most 512 byte blocks of ranges in one TRIM", most),
        }
    }
    found.fact("General Purpose Logging", if word(84) & 1 << 5 != 0 { "supported" } else { "not listed" });

    // The first log lists how many pages every other log has, two bytes each.
    let Some(directory) = page(session, &mut found, "Log directory", 0) else { return Ok(found) };
    let pages = u16_at(&directory, usize::from(QUEUED) * 2);
    if pages == 0 {
        found.fact("Queued commands log", "not listed");
        return Ok(found);
    }
    found.fact("Queued commands log", format!("{pages} pages"));
    if let Some(queued) = page(session, &mut found, "Queued commands log", QUEUED) {
        found.fact("Queued DATA SET MANAGEMENT", yes(u32_at(&queued, 0) & 1 != 0));
        found.fact("Queued TRIM", yes(u32_at(&queued, 4) & 1 != 0));
    }
    Ok(found)
}
