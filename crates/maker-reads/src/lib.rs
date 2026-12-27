//! What the controllers of each maker tell about themselves and their flash, beyond the standard commands. Every maker has one
//! file: the commands it takes, the order they go out in, and what the answers mean. The commands were taken from VLO's flash ID
//! tools by running those tools against made-up drives.
//!
//! Nothing here starts by itself. A recipe runs after one press of its own button, and its `sends` line stands beside the button.
use serde_json::{json, Value};

pub mod asmedia_usb;
pub mod indilinx;
pub mod files;
pub mod innogrit;
pub mod jmicron;
pub mod jmicron_usb;
pub mod leftovers;
pub mod marvell;
pub mod maxio;
pub mod evidence;
pub mod names;
pub mod parameter_page;
pub mod phison_e7;
pub mod phison_nvme;
mod phison_pages;
pub mod phison_sata;
pub mod phison_usb;
pub mod realtek;
pub mod sandforce;
pub mod silicon_motion;
pub mod silicon_motion_usb;
pub mod tenafe;
pub mod trim_sata;
pub mod yeestor;

/// One NVMe admin command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nvme {
    pub opcode: u8,
    /// Bits 8 to 31 of the first word. Only Realtek's reads have something there.
    pub flags: u32,
    pub nsid: u32,
    /// Command words 10 to 15.
    pub words: [u32; 6],
    pub data: Data,
}

/// One ATA command. The registers are features, count, LBA low, mid, high, device, command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ata {
    pub registers: [u8; 7],
    /// The upper halves of the first five registers, for a 48-bit command.
    pub upper: Option<[u8; 5]>,
    pub dma: bool,
    pub data: Data,
}

/// One SCSI command, for USB flash drives and portable SSDs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scsi {
    pub cdb: Vec<u8>,
    pub data: Data,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Data {
    #[default]
    None,
    /// This many bytes come from the drive.
    In(usize),
    /// These bytes go to the drive.
    Out(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Nvme(Nvme),
    /// An admin command with the check value of Phison's controllers. Windows does not pass these on as NVMe commands.
    Phison(Nvme),
    Ata(Ata),
    Scsi(Scsi),
}

/// What came back. The registers are those of an ATA command: error, count, LBA low, mid, high, device, status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    pub data: Vec<u8>,
    pub registers: [u8; 7],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The drive answered with an error. The next command may still go out.
    Refused(String),
    /// No answer, no rights, or no way to send it. Nothing more is sent.
    Lost(String),
}

/// The way to one drive.
pub trait Wire {
    fn send(&mut self, command: &Command) -> Result<Reply, Fault>;
    /// Waits before the next command.
    fn pause(&mut self, time: std::time::Duration) {
        std::thread::sleep(time);
    }
}

/// What is known about the drive before a maker's command goes out.
#[derive(Clone, Debug, Default)]
pub struct Drive {
    /// Vendor and device number of the controller. Zeros for a SATA or USB drive.
    pub pci: (u16, u16),
    pub model: String,
    pub firmware: String,
    /// The answer to Identify Controller or IDENTIFY DEVICE.
    pub identify: Vec<u8>,
}

/// How a drive is connected, as far as a recipe cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Nvme,
    Sata,
    Usb,
}

pub struct Recipe {
    /// The name the button uses. It never changes.
    pub id: &'static str,
    pub maker: &'static str,
    pub chips: &'static str,
    pub bus: Bus,
    /// What goes to the drive, in one plain line, before the button is pressed.
    pub sends: &'static str,
    /// Whether the maker's name or number of the drive says that this recipe is for it. Without it the recipe can still be chosen.
    pub fits: fn(&Drive) -> bool,
    /// Every form of command this recipe may send, written out apart from the code that builds them.
    pub allows: fn(&Command) -> bool,
    pub read: fn(&mut Session) -> Result<Found, String>,
}

impl Recipe {
    /// The line beside the button: what goes to the drive, and what SSID puts back afterwards.
    pub fn line(&self) -> String {
        let mut back = String::new();
        if self.turns_smart_on() {
            back += "If SMART was off before, SSID turns it off again. ";
        }
        self.sends.replacen("Experimental: ", &format!("{back}Experimental: "), 1)
    }

    /// Whether it asks the USB adapter itself and not the drive behind it.
    pub fn asks_adapter(&self) -> bool {
        self.id.starts_with("asmedia-usb") || self.id.starts_with("jmicron-usb")
    }

    /// Whether it sends data to the drive or changes a setting of it, and so can disturb whoever uses the drive.
    pub fn sends_data(&self) -> bool {
        !self.asks_adapter() && ["maxio-", "marvell-", "tenafe-", "jmicron-", "sandforce-"].iter().any(|start| self.id.starts_with(start))
    }

    /// Whether it turns on SMART, which many drives have on already. What was off before is turned off again after the run.
    pub fn turns_smart_on(&self) -> bool {
        ["jmicron-sata", "sandforce-sata", "yeestor-sata", "silicon-motion-portable"].iter().any(|start| self.id.starts_with(start))
    }

}

/// Every recipe, in the order of the list on the page.
pub const RECIPES: &[&Recipe] = &[
    &silicon_motion::NVME,
    &silicon_motion::SYSTEM_BLOCK,
    &maxio::READ,
    &realtek::NVME,
    &realtek::SATA,
    &realtek::SATA_ALL,
    &innogrit::READ,
    &phison_e7::NVME,
    &phison_e7::NVME_CHIPS,
    &phison_nvme::READ,
    &phison_sata::READ,
    &tenafe::READ,
    &marvell::NVME,
    &marvell::SATA,
    &yeestor::READ,
    &silicon_motion_usb::PORTABLE,
    &phison_usb::READ,
    &jmicron::READ,
    &jmicron::FIRMWARE,
    &jmicron::PAGES,
    &jmicron::PAGES_FIRMWARE,
    &indilinx::SATA,
    &sandforce::INFO,
    &sandforce::DUMPS,
    &sandforce::FLASH_ID,
    &trim_sata::READ,
    &asmedia_usb::READ,
    &asmedia_usb::FIRMWARE,
    &jmicron_usb::READ,
    &jmicron_usb::FIRMWARE,
];

pub fn recipe(id: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|recipe| recipe.id == id).copied()
}

/// One run of a recipe: every command passes through here, once.
pub struct Session<'a> {
    recipe: &'static Recipe,
    pub drive: &'a Drive,
    wire: &'a mut dyn Wire,
    /// How many commands went out.
    pub sent: usize,
    lost: Option<String>,
    pub notes: Vec<String>,
    smart: leftovers::Smart,
}

impl<'a> Session<'a> {
    pub fn new(recipe: &'static Recipe, drive: &'a Drive, wire: &'a mut dyn Wire) -> Self {
        Session { recipe, drive, wire, sent: 0, lost: None, notes: Vec::new(), smart: leftovers::Smart::default() }
    }

    /// Waits this many milliseconds, unless nothing more is sent anyway.
    pub fn pause(&mut self, time: u64) {
        if self.lost.is_none() {
            self.wire.pause(std::time::Duration::from_millis(time));
        }
    }

    /// The answer, or why there is none. After a command without any answer nothing more is sent.
    pub fn send(&mut self, command: Command) -> Result<Reply, String> {
        if let Some(lost) = &self.lost {
            return Err(lost.clone());
        }
        if !(self.recipe.allows)(&command) || !well_formed(&command) {
            self.lost = Some("SSID does not send this command.".to_string());
            return Err("SSID does not send this command.".to_string());
        }
        self.note_setting(&command);
        self.sent += 1;
        let wanted = match &command { Command::Nvme(Nvme { data: Data::In(length), .. }) | Command::Phison(Nvme { data: Data::In(length), .. }) | Command::Ata(Ata { data: Data::In(length), .. }) | Command::Scsi(Scsi { data: Data::In(length), .. }) => *length, _ => 0 };
        match self.wire.send(&command) {
            Ok(reply) if reply.data.len() == wanted => Ok(reply),
            Ok(reply) => Err(format!("The drive returned {} bytes, expected {wanted}.", reply.data.len())),
            Err(Fault::Refused(why)) => Err(why),
            Err(Fault::Lost(why)) => { self.lost = Some(why.clone()); Err(why) }
        }
    }

    pub fn nvme(&mut self, command: Nvme) -> Result<Vec<u8>, String> {
        self.send(Command::Nvme(command)).map(|reply| reply.data)
    }

    /// One log page from its start, with pending events left in place. Two standard logs are optional, and Identify Controller says
    /// at byte 261 whether they are there. A drive without one refuses it and can count that as an error, so it is not asked.
    pub fn log(&mut self, id: u8, length: usize) -> Result<Vec<u8>, String> {
        let bit = match id { 0x05 => 0x02, 0x07 => 0x08, _ => 0 };
        if bit != 0 && self.drive.identify.get(261).is_none_or(|has| has & bit == 0) {
            return Err("the drive does not say that it has this log, so SSID did not ask for it.".to_string());
        }
        self.nvme(log_page(id, length))
    }

    pub fn ata(&mut self, command: Ata) -> Result<Reply, String> {
        self.send(Command::Ata(command))
    }

    /// Why the run ended early, when a command stayed without an answer.
    pub fn lost(&self) -> Option<&str> {
        self.lost.as_deref()
    }

    /// A page that is wanted but not needed: a refusal becomes a note.
    pub fn page(&mut self, found: &mut Found, name: &str, command: Nvme) -> Option<Vec<u8>> {
        let answer = self.nvme(command);
        self.kept(found, name, answer)
    }

    /// Keeps a page for saving, or notes why there is none. A page of zeros counts as none.
    pub fn kept(&mut self, found: &mut Found, name: &str, answer: Result<Vec<u8>, String>) -> Option<Vec<u8>> {
        match answer {
            Ok(page) if page.iter().all(|byte| *byte == 0) => { found.notes.push(format!("{name}: the drive sent an empty page.")); None }
            Ok(page) => { found.pages.push((name.to_string(), page.clone())); Some(page) }
            Err(why) => { found.notes.push(format!("{name}: {why}")); None }
        }
    }
}

pub fn log_page(id: u8, length: usize) -> Nvme {
    let words = (length / 4 - 1) as u32;
    Nvme { opcode: 0x02, nsid: u32::MAX, words: [u32::from(id) | 1 << 15 | words << 16, 0, 0, 0, 0, 0], data: Data::In(length), ..Nvme::default() }
}

/// Limits that hold for every recipe, whatever its own list says.
fn well_formed(command: &Command) -> bool {
    let fits = |data: &Data, step: usize| match data {
        Data::None => true,
        Data::In(length) => (1..=0x4_0000).contains(length) && length % step == 0,
        Data::Out(bytes) => (1..=0x4_0000).contains(&bytes.len()) && bytes.len() % step == 0,
    };
    leaves_sectors_alone(command) && match command {
        // Format NVM, sanitize, namespace management, firmware commit and every other standard command that changes a drive.
        Command::Nvme(nvme) => fits(&nvme.data, 4) && (nvme.opcode >= 0xC0 || matches!(nvme.opcode, 0x02 | 0x06)),
        // Phison's own erase is 80FFh.
        Command::Phison(nvme) => fits(&nvme.data, 4) && nvme.words[2] != 0x80FF && matches!(nvme.opcode, 0xD0 | 0xD2),
        Command::Ata(ata) => fits(&ata.data, 512),
        Command::Scsi(scsi) => fits(&scsi.data, 1) && matches!(scsi.cdb.len(), 6 | 10 | 12 | 16),
    }
}

/// No standard command that writes, erases or trims a sector goes out, and none that formats a drive or loads new firmware.
/// Data goes to a SATA drive only with the three commands listed here, and never to a USB drive. NVMe commands go to the queue
/// for administration, where reads and writes of sectors do not exist.
fn leaves_sectors_alone(command: &Command) -> bool {
    match command {
        Command::Nvme(_) | Command::Phison(_) => true,
        Command::Ata(ata) => {
            let [features, _, log, middle, high, _, code] = ata.registers;
            match (&ata.data, code) {
                // JMicron's and Marvell's own commands, which no standard has.
                (Data::Out(_), 0x88 | 0xFD) => true,
                // A SMART log. In log E0h the first word says what to do. From C000h on that is up to the maker; the standard
                // actions, one of which writes to sectors, are below it.
                (Data::Out(bytes), 0xB0) => (features, log, middle, high) == (0xD6, 0xE0, 0x4F, 0xC2) && u16_at(bytes, 0) >= 0xC000,
                (Data::Out(_), _) => false,
                (Data::None, 0xB0) => matches!(features, 0xD8 | 0xD9),
                (Data::None, code) => matches!(code, 0xE0 | 0xEF | 0xFC),
                (Data::In(_), 0xB0) => matches!(features, 0xD0 | 0xD5),
                (Data::In(_), code) => matches!(code, 0x21 | 0x2F | 0x86 | 0xC8 | 0xEC | 0xFA | 0xFC | 0xFE),
            }
        }
        // Commands in the range of the standards are on this list one by one. ATA commands inside are SMART and Identify.
        Command::Scsi(Scsi { cdb, data }) => !matches!(data, Data::Out(_)) && match cdb[..] {
            [0xA1, _, _, features, _, _, _, _, _, code, ..] => code == 0xEC || code == 0xB0 && matches!(features, 0xD0 | 0xD8 | 0xD9),
            [code, ..] => matches!((code, data), (0x06 | 0x12 | 0x25 | 0x3C | 0x9E | 0xC0..=0xFF, Data::In(_))),
            [] => false,
        },
    }
}

/// What a recipe found, in the form the page shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub controller: Option<String>,
    pub firmware: Option<String>,
    /// Name and value, in order.
    pub facts: Vec<(String, String)>,
    pub flash: Vec<Bank>,
    pub tables: Vec<Table>,
    /// The raw answers, for saving.
    pub pages: Vec<(String, Vec<u8>)>,
    pub notes: Vec<String>,
}

/// The flash behind one chip enable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bank {
    pub place: String,
    pub id: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    pub title: String,
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Found {
    pub fn fact(&mut self, name: &str, value: impl ToString) {
        self.facts.push((name.to_string(), value.to_string()));
    }

    pub fn bank(&mut self, place: String, id: &[u8]) {
        self.flash.push(Bank { place, id: id.to_vec() });
    }

    pub fn table(&mut self, title: &str, head: &[&str], rows: Vec<Vec<String>>) {
        if !rows.is_empty() {
            self.tables.push(Table { title: title.to_string(), head: head.iter().map(|text| text.to_string()).collect(), rows });
        }
    }

    pub fn is_empty(&self) -> bool {
        self.controller.is_none() && self.facts.is_empty() && self.flash.is_empty() && self.tables.is_empty() && self.pages.is_empty()
    }

    pub fn json(&self) -> Value {
        json!({
            "controller": self.controller,
            "firmware": self.firmware,
            "facts": self.facts,
            "flash": self.flash.iter().map(|bank| json!({"place": bank.place, "id": hex(&bank.id), "name": names::name(&bank.id), "codeOnly": names::level(&bank.id) == Some(evidence::Level::Code)})).collect::<Vec<_>>(),
            "tables": self.tables.iter().map(|table| json!({"title": table.title, "head": table.head, "rows": table.rows})).collect::<Vec<_>>(),
            "pages": self.pages.iter().map(|(name, bytes)| json!({"name": name, "bytes": bytes.len()})).collect::<Vec<_>>(),
            "notes": self.notes,
        })
    }
}

/// What came of one run.
#[derive(Debug)]
pub struct Ran {
    pub found: Result<Found, String>,
    /// How many of the recipe's commands went out, also when nothing came of them.
    pub sent: usize,
}

/// Runs one recipe on one drive.
pub fn run(recipe: &'static Recipe, drive: &Drive, wire: &mut dyn Wire) -> Ran {
    let mut session = Session::new(recipe, drive, wire);
    session.note_smart();
    finish(session)
}

/// The commands of the recipe alone, to compare them with those of the tool they are from.
#[doc(hidden)]
pub fn run_alone(recipe: &'static Recipe, drive: &Drive, wire: &mut dyn Wire) -> (Result<Found, String>, usize) {
    let ran = finish(Session::new(recipe, drive, wire));
    (ran.found, ran.sent)
}

fn finish(mut session: Session) -> Ran {
    let read = session.recipe.read;
    let mut found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&mut session))).unwrap_or_else(|_| Err("SSID could not make sense of an answer of the drive and stopped there.".to_string()));
    // Also after a fault in the program itself, and after a run that ended without an answer.
    let smart = session.smart_back();
    let Session { lost, notes, sent, .. } = session;
    if let (Some(smart), Err(why)) = (&smart, &mut found) {
        *why = format!("{why} {smart}");
    }
    if let Ok(found) = &mut found {
        found.notes.extend(notes);
        found.notes.extend(smart);
        if let Some(lost) = &lost {
            found.notes.push(format!("SSID stopped the read there: {lost}"));
        }
    }
    let found = match found {
        Ok(found) if found.is_empty() => {
            let why = lost.unwrap_or_else(|| "The drive did not answer as a drive with this controller does.".to_string());
            // What SSID did about a setting is told also when nothing else came of the run.
            Err(found.notes.iter().filter(|note| note.contains("SMART")).fold(why, |why, note| format!("{why} {note}")))
        }
        other => other,
    };
    Ran { found, sent }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(" ")
}

/// Printable text up to the first other byte.
pub fn text(bytes: &[u8]) -> String {
    bytes.iter().take_while(|byte| (0x20..0x7F).contains(*byte)).map(|byte| char::from(*byte)).collect::<String>().trim().to_string()
}

pub fn u16_at(bytes: &[u8], at: usize) -> u16 {
    bytes.get(at..at + 2).map_or(0, |two| u16::from_le_bytes([two[0], two[1]]))
}

pub fn u32_at(bytes: &[u8], at: usize) -> u32 {
    bytes.get(at..at + 4).map_or(0, |four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
}

pub fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from(u32_at(bytes, at)) | u64::from(u32_at(bytes, at + 4)) << 32
}

/// Whether the bytes of a slot are a flash ID: an empty slot is all zeros or all ones.
pub fn is_id(id: &[u8]) -> bool {
    id.len() >= 2 && !matches!((id[0], id[1]), (0, 0) | (0xFF, 0xFF))
}

pub fn cells(code: u8) -> &'static str {
    ["SLC", "MLC", "TLC", "QLC"].get(usize::from(code)).copied().unwrap_or("unknown")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up drive that gives every read the same answer, or refuses each `n`th command, and keeps what it was sent.
    struct Made { fill: fn(usize) -> u8, refuses: usize, sent: Vec<Command> }

    impl Wire for Made {
        fn send(&mut self, command: &Command) -> Result<Reply, Fault> {
            self.sent.push(command.clone());
            if self.refuses != 0 && self.sent.len() % self.refuses == 0 { return Err(Fault::Refused("refused".into())); }
            let (Command::Nvme(Nvme { data, .. }) | Command::Phison(Nvme { data, .. }) | Command::Ata(Ata { data, .. }) | Command::Scsi(Scsi { data, .. })) = command;
            let length = if let Data::In(length) = data { *length } else { 0 };
            Ok(Reply { data: (0..length).map(self.fill).collect(), registers: [0, 1, 1, 0, 0, 0, 0x50] })
        }
        fn pause(&mut self, _: std::time::Duration) {}
    }

    #[test]
    fn no_read_sends_a_command_that_can_write_to_a_sector() {
        let fills: [fn(usize) -> u8; 7] = [|_| 0, |_| 0xFF, |_| 1, |_| 3, |at| at as u8, |at| (at / 4) as u8, |at| if at % 8 == 0 { 0x2C } else { 2 }];
        for recipe in RECIPES {
            let mut all = 0;
            for fill in fills {
                for refuses in [0, 2, 3, 7] {
                    for (pci, model) in [((0, 0), ""), ((0x10EC, 0x5763), "PS3111"), ((0x1987, 0x5018), "SM2320"), ((0x126F, 0x2263), "SATAFIRM   S11"), ((0x1DBE, 0x5236), "JMF667H")] {
                        let mut made = Made { fill, refuses, sent: Vec::new() };
                        let drive = Drive { pci, model: model.to_string(), identify: (0..4096).map(fill).collect(), ..Drive::default() };
                        let mut drive = drive;
                        if pci.0 == 0x10EC {
                            drive.identify[0xC00..0xC0E].copy_from_slice(b"REALTEK_RL6577");
                            drive.identify[0x102..0x110].copy_from_slice(b"ERLAET_KLR4686");
                        }
                        // A command that SSID holds back would not reach the made-up drive, so the answer is looked at too.
                        let told = match run(recipe, &drive, &mut made).found { Ok(found) => found.notes.join(" "), Err(why) => why };
                        assert!(!told.contains("does not send this command"), "{}: {told}", recipe.id);
                        all += made.sent.len();
                        for command in &made.sent { assert!(leaves_sectors_alone(command), "{} {command:?}", recipe.id); }
                    }
                }
            }
            assert!(all > 0, "{}", recipe.id);
        }
    }

    #[test]
    fn a_write_does_not_go_out_whatever_a_read_asks_for() {
        let ata = |features: u8, code: u8, data: Data| Command::Ata(Ata { registers: [features, 1, 0, 0, 0, 0xE0, code], data, ..Ata::default() });
        // Every ATA command that writes, erases or trims sectors, formats, sanitizes, locks, changes the size or loads firmware.
        let writes = [0x06, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x44, 0x45, 0x50, 0x57, 0x61, 0x63, 0x64, 0x77, 0x92, 0x93, 0x9A, 0xB1, 0xB4, 0xC0, 0xC5, 0xCA, 0xCB, 0xCC, 0xCD, 0xCE, 0xE8, 0xE9, 0xEB, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF9];
        for code in writes {
            for data in [Data::None, Data::In(512), Data::Out(vec![0; 512])] { assert!(!well_formed(&ata(0, code, data)), "{code:02X}h"); }
        }
        // The action that fills sectors with one pattern, in the log that SandForce's requests go to.
        let log = |action: u16| Command::Ata(Ata { registers: [0xD6, 1, 0xE0, 0x4F, 0xC2, 0, 0xB0], data: Data::Out([action.to_le_bytes().to_vec(), vec![0; 510]].concat()), ..Ata::default() });
        assert!(!well_formed(&log(2)) && !well_formed(&log(0xBFFF)) && well_formed(&log(0xC000)));
        for code in [0x04, 0x07, 0x0A, 0x15, 0x1D, 0x2A, 0x2E, 0x3B, 0x3F, 0x41, 0x42, 0x48, 0x55, 0x7F, 0x83, 0x85, 0x89, 0x8A, 0x8B, 0x8E, 0x93, 0x9C, 0x9D, 0x9F, 0xAA, 0xAC, 0xAE] {
            for data in [Data::None, Data::In(512), Data::Out(vec![0; 512])] {
                let mut cdb = vec![0; 16];
                cdb[0] = code;
                assert!(!well_formed(&Command::Scsi(Scsi { cdb, data })), "{code:02X}h");
            }
        }
        for opcode in (0..0xC0).filter(|opcode| ![0x02, 0x06].contains(opcode)) { assert!(!well_formed(&Command::Nvme(Nvme { opcode, ..Nvme::default() })), "{opcode:02X}h"); }
    }
}
