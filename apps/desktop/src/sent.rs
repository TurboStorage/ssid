//! What SSID really sends. A made-up drive stands at the last step before the system, on Windows and on Linux, in a slot and in
//! USB adapters. Everything that leaves the program is written down, and the tests look through all of it.
use crate::press::{self, Ask};
use crate::*;
use drive_routes::{pages, tape, Driver, Listed};
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::MutexGuard;

/// Two bytes of the first command word and the fixed number in word 13 make Phison's request what it is. The number stands in
/// every form it can leave in: Windows' tunnel, both USB bridges and Linux' own structure.
const FIXED_NUMBER: [u8; 4] = [0x6F, 0xFE, 0xEF, 0xFA];
const REQUEST: u8 = 0xD0;
const PAGE: u8 = 0xD2;

macro_rules! page {
    ($name:literal) => {
        include_bytes!(concat!("../../../crates/drive-routes/fixtures/", $name, ".bin")).to_vec()
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place { Slot, Realtek, Jmicron }

struct Made {
    /// The list of the program is one for all threads, so one of these tests runs at a time.
    _alone: MutexGuard<'static, ()>,
    _tape: tape::Running,
    /// The first byte of every command the drive got.
    got: Rc<RefCell<Vec<u8>>>,
    /// The drive's own Identify page, and the command it refuses.
    identify: Rc<RefCell<Vec<u8>>>,
    refuses: Rc<RefCell<Option<u8>>>,
    /// Another drive is there from this many Identify commands on.
    swap: Rc<RefCell<Option<usize>>>,
    list: Value,
}

/// The information page of a made-up E18 with 32 dies.
fn e18_page() -> Vec<u8> {
    let mut page = vec![0u8; 4096];
    page[..16].copy_from_slice(&[32, 8, 4, 0x2C, 0, 0, 0, 0, 3, 0, 0x40, 0x08, 0xA0, 0x08, 0, 1]);
    page[0x18..0x1C].copy_from_slice(&[0xFF; 4]);
    page[0x38..0x3A].copy_from_slice(&900u16.to_le_bytes());
    page[0x40..0x42].copy_from_slice(&1200u16.to_le_bytes());
    page[0x45] = 4;
    page[0x48..0x4C].copy_from_slice(&1024u32.to_le_bytes());
    page[0x190..0x198].copy_from_slice(b"PS5018AA");
    page[0x19A..0x1A2].copy_from_slice(b"EXAMPLE1");
    page[0x28C..0x28E].copy_from_slice(&2000u16.to_le_bytes());
    page[0xB80..0xB82].copy_from_slice(&1400u16.to_le_bytes());
    page
}

fn made(place: Place, pci: &str) -> Made {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    press::forget("made-up drive");
    let mut identify = page!("rtl9210-identify");
    // It has every log and command a check asks for: security, self-test, the list of commands and of logs, Sanitize.
    identify[256] |= 0x11;
    identify[261] |= 0x22;
    identify[328] |= 0x07;
    if let (Place::Slot, Some((vendor, _))) = (place, valid_pci(pci)) {
        identify[..2].copy_from_slice(&vendor.to_le_bytes());
    }
    let usb = place != Place::Slot;
    let listed = Listed { model: pages::model(&identify), serial: pages::serial(&identify), firmware: pages::firmware(&identify), bus: if usb { 7 } else { 17 } };
    let driver = match place {
        Place::Slot => Driver { service: if cfg!(windows) { "stornvme" } else { "nvme" }.into(), ..Default::default() },
        Place::Realtek => Driver { service: "UASPStor".into(), usb: Some((0x0BDA, 0x9210)), plugged: "made-up Realtek".into(), hides_drive: true, ..Default::default() },
        Place::Jmicron => Driver { service: "UASPStor".into(), usb: Some((0x152D, 0x0583)), plugged: "made-up JMicron".into(), hides_drive: true, ..Default::default() },
    };
    let list = json!({"disks": [{
        "diskNumber": 9999, "model": listed.model, "firmware": listed.firmware, "pciController": if usb { Value::Null } else { json!(pci) }, "health": "Healthy",
        "bus": if usb { "USB" } else { "NVMe" }, "sizeBytes": 2_000_398_934_016u64, "driveLetters": ["X"], "boot": true, "system": true, "serialReported": true,
        "privateId": format!("made-up drive {}", listed.serial.trim()), "linuxDevice": "madeup1"
    }]});
    let (got, identify, refuses) = (Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(identify)), Rc::new(RefCell::new(None)));
    let swap = Rc::new(RefCell::new(None::<usize>));
    let (heard, itself, no, change) = (got.clone(), identify.clone(), refuses.clone(), swap.clone());
    let answer = move |entry: &[u8; 64]| {
        let word = |at: usize| u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]);
        heard.borrow_mut().push(entry[0]);
        if entry[0] == 0x06 && word(40) & 0xFF == 1 {
            match &mut *change.borrow_mut() {
                Some(0) => another_drive(&mut itself.borrow_mut()),
                Some(left) => *left -= 1,
                None => {}
            }
        }
        if *no.borrow() == Some(entry[0]) {
            return Err((0, 1));
        }
        Ok((0, match (entry[0], word(40) & 0xFF) {
            (0x06, 1) => itself.borrow().clone(),
            (0x06, 0) => page!("rtl9210-namespace"),
            (0x02, 2) => page!("rtl9210-health"),
            // Every command is there and changes nothing.
            (0x02, 5) => [1u8, 0, 0, 0].repeat(1024),
            (0x82, _) if entry[43] == 0 => [&[0, 0, 0, 0, 0, 0, 0, 2, 0, 1][..], &[0; 502]].concat(),
            (0x82, _) => page!("980pro-tcg"),
            (PAGE, _) => e18_page(),
            _ => vec![0; 4096],
        }))
    };
    Made { _alone: alone, _tape: tape::start(listed, driver, list.to_string(), answer), got, identify, refuses, swap, list }
}

/// The same kind of drive with another serial number.
fn another_drive(identify: &mut [u8]) {
    identify[4..24].copy_from_slice(b"ANOTHER DRIVE       ");
}

/// What went out since the last look: how often the fixed number was in it, and the makers' own commands the drive got.
struct Out { fixed: usize, makers: Vec<u8>, all: Vec<u8>, requests: usize }

impl Made {
    fn out(&self) -> Out {
        let (sent, all) = (tape::sent(), std::mem::take(&mut *self.got.borrow_mut()));
        let fixed = sent.iter().filter(|request| request.windows(4).any(|four| four == FIXED_NUMBER)).count();
        Out { fixed, makers: all.iter().copied().filter(|opcode| *opcode >= 0xC0).collect(), all, requests: sent.len() }
    }
    fn list(&self) -> String {
        let list = live_inventory_internal().expect("list");
        list["disks"][0]["controllerToken"].as_str().unwrap_or_else(|| panic!("no controller token in {list}")).to_string()
    }
}

/// A press the way the window sends it: on Linux with administrator rights through the helper, else directly.
fn press_button(token: &str, ask: Ask) -> Result<Value, String> {
    #[cfg(target_os = "linux")]
    return linux_helper::answer(ask.name(), token);
    #[cfg(not(target_os = "linux"))]
    read_on_press(token, ask)
}

/// Every Phison drive SSID can meet: by its own number, under a brand's number, and in both kinds of USB adapter.
const PHISON: [(Place, &str); 7] = [(Place::Slot, "1987:5018"), (Place::Slot, "1987:5012"), (Place::Slot, "1987:5026"), (Place::Slot, "1987:5027"), (Place::Slot, "2646:5013"), (Place::Realtek, ""), (Place::Jmicron, "")];

/// The same way the window takes: on Linux with administrator rights through the helper, else directly.
fn check(token: &str) -> Value {
    #[cfg(target_os = "linux")]
    {
        let direct = check_controller(token).expect("check").0;
        let helped = linux_helper::answer("check", token).expect("check through the helper")["result"].take();
        assert_eq!((&direct["smiComponents"], &direct["nvmeLogs"]["smart"]), (&helped["smiComponents"], &helped["nvmeLogs"]["smart"]));
        helped
    }
    #[cfg(not(target_os = "linux"))]
    check_controller(token).expect("check").0
}

#[test]
fn nothing_but_the_button_sends_phisons_request() {
    for (place, pci) in PHISON {
        let drive = made(place, pci);
        let told = format!("{place:?} {pci}");
        // The list, twice as after Refresh, the health every ten seconds, the page for a capture, and one check after another.
        let mut token = drive.list();
        token = { assert_ne!(token, ""); drive.list() };
        for _ in 0..2 {
            let health = health_now();
            assert_eq!(health["drives"].as_object().map(serde_json::Map::len), Some(1), "{told} {health}");
        }
        let identity = lookup_token(&token_cache().lock().unwrap(), &token).expect("identity");
        read_and_revalidate(&identity).expect("page for a capture");
        #[cfg(target_os = "linux")]
        for what in ["list", "health", "page"] {
            linux_helper::answer(what, &token).unwrap_or_else(|error| panic!("{told} {what} {error}"));
            token = drive.list();
        }
        let before = drive.out();
        assert_eq!((before.fixed, before.makers), (0, vec![]), "{told}: list, health and capture");
        assert!(before.requests > 4, "{told}: the test drive was asked");
        for _ in 0..3 {
            let result = check(&token);
            // The check went all the way: its last logs and settings are there.
            assert_eq!((&result["ok"], &result["nvmeLogs"]["smart"]["ok"], &result["nvmeDetail"]["ok"]), (&json!(true), &json!(true), &json!(true)), "{told}");
            assert_eq!(&result["smiComponents"]["status"], &json!("offer"), "{told}");
            let out = drive.out();
            assert_eq!((out.fixed, out.makers), (0, vec![]), "{told}: a check");
            for opcode in [0x02, 0x06, 0x0A, 0x82] {
                assert!(out.all.contains(&opcode), "{told}: a whole check has {opcode:02X}h in {:02X?}", out.all);
            }
        }
    }
}

#[test]
fn one_press_sends_the_request_once_and_only_for_its_own_read() {
    for (place, pci) in PHISON {
        let drive = made(place, pci);
        let told = format!("{place:?} {pci}");
        let token = drive.list();
        let nothing = |what: &str, answer: Result<Value, String>| {
            assert_eq!(answer, Err("Check the drive first.".to_string()), "{told}: {what}");
            let out = drive.out();
            assert_eq!((out.fixed, out.makers), (0, vec![]), "{told}: {what}");
        };
        drive.out();
        nothing("a press before any check", read_on_press(&token, Ask::Layout));
        check(&token);
        drive.out();
        let layout = press_button(&token, Ask::Layout).expect("layout");
        assert_eq!((&layout["status"], &layout["components"]["controller"]), (&json!("live"), &json!("PS5018-E18")), "{told} {layout}");
        assert_eq!(layout["components"]["experimental"] == true, pci == "2646:5013", "{told}: a brand's own number was never tested");
        let out = drive.out();
        assert_eq!((out.fixed, out.makers), (1, vec![REQUEST, PAGE]), "{told}: one press");
        nothing("the same button twice", press_button(&token, Ask::Layout));

        // The next check asks for nothing of it again and still knows it. A new list knows none of the old names.
        let kept = check(&token);
        assert_eq!((&kept["smiComponents"]["components"], &kept["smiComponents"]["readAt"]), (&layout["components"], &layout["readAt"]), "{told}");
        let out = drive.out();
        assert_eq!((out.fixed, out.makers), (0, vec![]), "{told}: a check after the presses");
        let new = drive.list();
        drive.out();
        assert_eq!(read_on_press(&token, Ask::Layout), Err("Stale or unknown controller selection.".to_string()));
        assert_eq!(drive.out().requests, 0, "{told}: an old name");
        // Under its new name it is still the same drive, so nothing has to be sent a second time.
        assert_eq!(check(&new)["smiComponents"]["readAt"], layout["readAt"], "{told}: after a refresh of the list");
        assert_eq!(drive.out().fixed, 0, "{told}");
    }
}

#[test]
fn a_refused_request_is_not_followed_by_the_read_and_not_repeated() {
    for (place, pci) in [(Place::Slot, "1987:5018"), (Place::Slot, "1987:5027"), (Place::Realtek, ""), (Place::Jmicron, "")] {
        for (refused, makers) in [(REQUEST, vec![REQUEST]), (PAGE, vec![REQUEST, PAGE])] {
            let drive = made(place, pci);
            let token = drive.list();
            check(&token);
            drive.out();
            *drive.refuses.borrow_mut() = Some(refused);
            let told = press_button(&token, Ask::Layout).expect("one line");
            let line = told["error"].as_str().unwrap_or_default();
            assert!(line.starts_with("The flash layout was not read. ") && line.ends_with("The drive may have received the command."), "{place:?} {told}");
            let out = drive.out();
            assert_eq!((out.fixed, out.makers), (1, makers), "{place:?} {pci} refuses {refused:02X}h");
            assert!(press_button(&token, Ask::Layout).is_err() && drive.out().fixed == 0, "a new check comes first");
            let again = check(&token);
            assert!(again["smiComponents"]["status"] == "offer" && again["smiComponents"]["askedAt"].is_u64(), "the next offer says that it was sent already: {again}");
            let again = check(&drive.list());
            assert!(again["smiComponents"]["askedAt"].is_u64(), "also after a refresh of the list: {again}");
            assert_eq!(drive.out().fixed, 0);
        }
    }
}

#[test]
fn another_drive_in_its_place_gets_nothing() {
    for (place, pci) in [(Place::Slot, "1987:5018"), (Place::Realtek, ""), (Place::Jmicron, "")] {
        let drive = made(place, pci);
        let token = drive.list();
        check(&token);
        drive.out();
        // It was swapped long before the press. In a slot under Windows it has another name, everywhere else another serial number is enough.
        another_drive(&mut drive.identify.borrow_mut());
        if place == Place::Slot && cfg!(windows) {
            drive.identify.borrow_mut()[24..64].fill(b'Z');
        }
        assert!(!press_button(&token, Ask::Layout).is_ok_and(|told| told["status"] == "live"), "{place:?}");
        let out = drive.out();
        assert_eq!((out.fixed, out.makers), (0, vec![]), "{place:?}");
    }
}

/// Before the request: when the press starts, right before it goes on, and by the disk that was opened for it.
const LOOKS_IN_AN_ADAPTER: usize = 3;

/// The drive is swapped at every single look SSID takes at it during a press, one after the other. Up to the last look before the
/// request nothing goes out. After that the answer is dropped, and the line says what may have happened.
#[test]
fn a_drive_swapped_during_a_press_gets_nothing_or_its_answer_is_dropped() {
    for (place, pci) in [(Place::Slot, "1987:5018"), (Place::Realtek, ""), (Place::Jmicron, "")] {
        let (mut nothing_sent, mut dropped, mut good) = (0, 0, 0);
        for look in 0..12 {
            let drive = made(place, pci);
            let token = drive.list();
            check(&token);
            drive.out();
            if place == Place::Slot {
                // The system lists another drive with this number.
                let mut list = drive.list.clone();
                list["disks"][0]["privateId"] = json!("another made-up drive");
                tape::list_later(look, list.to_string());
            } else {
                *drive.swap.borrow_mut() = Some(look);
            }
            let read = press_button(&token, Ask::Layout);
            let out = drive.out();
            let line = read.as_ref().map_or_else(Clone::clone, |told| told["error"].as_str().unwrap_or_default().to_string());
            match (out.fixed, line.is_empty()) {
                (0, false) => { nothing_sent += 1; assert!(out.makers.is_empty() && !line.contains(press::SENT) && dropped + good == 0, "{place:?} {look} {line}"); }
                (1, false) => { dropped += 1; assert!(out.makers == [REQUEST, PAGE] && line.contains(press::SENT) && good == 0, "{place:?} {look} {line}"); }
                (1, true) => good += 1,
                other => panic!("{place:?} {look} {other:?} {line}"),
            }
        }
        // Every single look counts, so one that goes missing shows here.
        let looks = match place { Place::Slot if cfg!(windows) => 4, Place::Slot => 3, _ => LOOKS_IN_AN_ADAPTER };
        assert_eq!((nothing_sent, dropped, good), (looks, 1, 11 - looks), "{place:?}");
    }
}

/// The helper ends in the middle of a press. The line says what may have happened, and so does the offer of the next helper.
#[cfg(target_os = "linux")]
#[test]
fn a_press_is_not_forgotten_when_the_helper_is_gone() {
    let drive = made(Place::Slot, "1987:5018");
    let list = || list_of_helper(linux_helper::answer("list", "").expect("list"))["disks"][0]["controllerToken"].as_str().expect("token").to_string();
    let offered = |token: &str| check_of_helper(token, linux_helper::answer("check", token).expect("check")).expect("check").0["smiComponents"].take();
    let token = list();
    assert_eq!((&offered(&token)["status"], &offered(&token)["askedAt"]), (&json!("offer"), &Value::Null));
    let lost = press_of_helper(&token, Err(linux_helper::lost("layout")));
    assert!(lost.is_err_and(|line| line.ends_with(press::SENT)));
    let again = offered(&list());
    assert!(again["status"] == "offer" && again["askedAt"].is_u64(), "{again}");
    // A press that never got to the helper's read sent nothing.
    press::forget("made-up drive");
    assert!(press_of_helper(&token, Err("Check the drive first.".to_string())).is_err());
    assert_eq!(offered(&list())["askedAt"], Value::Null);
    let shown = list_of_helper(linux_helper::answer("list", "").expect("list")).to_string();
    assert!(!shown.contains("made-up drive"), "the list for the page does not say which drive is behind a token: {shown}");
    drop(drive);
}

/// An account that may not open the drive goes through nvme-cli. The same commands go out, and no others.
#[cfg(target_os = "linux")]
#[test]
fn through_the_tool_with_the_rights_it_is_the_same() {
    let drive = made(Place::Slot, "1987:5018");
    let token = drive.list();
    tape::take_rights_away();
    drive.out();
    let told = check_controller(&token).expect("check").0;
    assert_eq!((&told["smiComponents"]["status"], &told["nvmeDetail"]["ok"]), (&json!("offer"), &json!(true)));
    let out = drive.out();
    assert_eq!((out.fixed, out.makers), (0, vec![]));
    assert!([0x02, 0x06, 0x0A, 0x82].iter().all(|opcode| out.all.contains(opcode)));
    read_on_press(&token, Ask::Layout).expect("read");
    let out = drive.out();
    assert_eq!((out.fixed, out.makers), (1, vec![REQUEST, PAGE]));
}

/// The command line has no way to a drive at all, and one place in the program makes a press.
#[test]
fn no_other_source_file_knows_the_request() {
    fn sources(folder: &Path, found: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
            if entry.is_dir() {
                sources(&entry, found);
            } else if entry.extension().is_some_and(|kind| kind == "rs" || kind == "js" || kind == "html") {
                found.push((entry.file_name().unwrap().to_string_lossy().into_owned(), fs::read_to_string(&entry).unwrap()));
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    for folder in ["apps/desktop/src", "apps/desktop/ui", "apps/cli/src", "crates/drive-routes/src", "crates/ssid-core/src", "crates/ssid-service/src", "crates/ssid-vlo/src"] {
        sources(&root.join(folder), &mut found);
    }
    let with = |text: &str| { let mut names: Vec<&str> = found.iter().filter(|(name, source)| name != "sent.rs" && source.contains(text)).map(|(name, _)| name.as_str()).collect(); names.sort_unstable(); names };
    assert_eq!(with("Full::PhisonRequest"), ["bridge.rs", "phison.rs"]);
    // The other two have the words in their tests only.
    assert_eq!(with("--opcode=0xd0"), ["linux_nvme.rs", "main.rs", "phison.rs"]);
    for name in ["ps_run(", "ps_pair(", "linux_ps_options("] {
        assert_eq!(with(name).iter().filter(|file| !["main.rs", "linux_nvme.rs"].contains(file)).collect::<Vec<_>>(), [&"phison.rs"], "{name} has its caller in one file, and its tests in two more");
    }
    assert_eq!(with("read_layout("), ["main.rs", "phison.rs"]);
    assert_eq!(with("press::take("), ["main.rs"]);
    let main = &found.iter().find(|(name, source)| name == "main.rs" && source.contains("press::take(")).unwrap().1;
    assert_eq!((main.matches("press::take(").count(), main.matches("read_on_press(token, ask)").count(), main.matches("read_on_press(&token, ask)").count()), (1, 1, 0), "one command of the window");
    press::keep("nobody", &Value::Null);
}
