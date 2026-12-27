//! TenaFe's NVMe controllers. The flash page takes two commands: C1h carries a request of 4 KB to the controller, and C2h
//! fetches the answer. Two more pages of the maker are read as logs. Taken from tenafe_nvme_flash_id 0.11a.
use crate::{text, Bus, Command, Data, Found, Nvme, Recipe, Session};

pub const READ: Recipe = Recipe {
    id: "tenafe-nvme",
    maker: "TenaFe",
    chips: "TC2200, TC2201",
    bus: Bus::Nvme,
    sends: "SSID sends the drive one request of 4 KB, fetches the answer, and reads two of the maker's log pages. Nothing is unlocked and no firmware command is used. Experimental: never tried on a real drive, and it is not known whether the request changes anything.",
    // TenaFe's own vendor number, and Kingston's two drives that the public PCI list names for these controllers.
    fits: |drive| drive.pci.0 == 0xFE19 || drive.pci.0 == 0x2646 && matches!(drive.pci.1, 0x501D | 0x5025),
    allows,
    read,
};

fn allows(command: &Command) -> bool {
    match command {
        Command::Nvme(Nvme { opcode: 0xC1, flags: 0, nsid: 1, words: [0x400, 0, 8, 0, 0, 0], data: Data::Out(bytes) }) => {
            bytes.len() == 4096 && bytes[..18] == [3, 0, 0x0C, 0, 1, 0, 0, 0, 8, 0, 0, 0, 0, 4, 0, 0, 0, 4] && bytes[18..].iter().all(|byte| *byte == 0)
        }
        Command::Nvme(Nvme { opcode: 0xC2, flags: 0, nsid: 1, words: [0x400, 0, 8, 0, 0, 0], data: Data::In(4096) }) => true,
        // Get Log Page for the logs C0h and C2h, 4 KB each.
        Command::Nvme(Nvme { opcode: 0x02, flags: 0, nsid: u32::MAX, words: [0x03FF_80C0 | 0x03FF_80C2, 0, 0, 0, 0, 0], data: Data::In(4096) }) => true,
        _ => false,
    }
}

/// What the request holds: the bytes that are not zero, and their places.
fn request() -> Nvme {
    let mut bytes = vec![0u8; 4096];
    for (at, value) in [(0x00, 3), (0x02, 0x0C), (0x04, 1), (0x08, 8), (0x0D, 4), (0x11, 4)] {
        bytes[at] = value;
    }
    Nvme { opcode: 0xC1, nsid: 1, words: [0x400, 0, 8, 0, 0, 0], data: Data::Out(bytes), ..Nvme::default() }
}

fn answer() -> Nvme {
    Nvme { opcode: 0xC2, nsid: 1, words: [0x400, 0, 8, 0, 0, 0], data: Data::In(4096), ..Nvme::default() }
}

fn read(session: &mut Session) -> Result<Found, String> {
    let mut found = Found::default();
    let flash = session.nvme(request()).and_then(|_| session.nvme(answer()));
    if let Some(page) = session.kept(&mut found, "Flash page", flash) {
        // The two texts of the controller, in the order the tool shows them.
        let name = format!("{} {}", text(&page[0x172..0x200]), text(&page[0x170..0x200]));
        if !name.trim().is_empty() {
            found.fact("Controller text (not certain)", name.trim());
        }
        for (slot, id) in page[0x50..0x50 + 32 * 8].chunks_exact(8).enumerate() {
            if !matches!(id[0], 0 | 0xFF) {
                found.bank(format!("Bank {slot}"), id);
            }
        }
    }
    for (name, id) in [("Maker's log C0h", 0xC0), ("Maker's log C2h", 0xC2)] {
        let answer = session.log(id, 4096);
        session.kept(&mut found, name, answer);
    }
    Ok(found)
}
