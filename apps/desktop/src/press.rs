//! Reads that SSID never starts by itself. A check only offers them. Each one goes out after the person pressed the button for
//! exactly that read, and one press allows one read.
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The controller's own page about its flash, memory and clocks.
    Layout,
    FlashId,
}

impl Ask {
    pub fn name(self) -> &'static str {
        match self {
            Ask::Layout => "layout",
            Ask::FlashId => "flashId",
        }
    }
    pub fn from(name: &str) -> Option<Self> {
        [Ask::Layout, Ask::FlashId].into_iter().find(|ask| ask.name() == name)
    }
}

/// Stands for one press of a button. Only `take` makes it, it cannot be copied, and a read that waits for its button uses it up.
#[derive(Debug, PartialEq)]
pub struct Pressed {
    seen: Value,
}

impl Pressed {
    /// What SSID knew about the controller when it made the offer.
    pub fn seen(&self) -> &Value {
        &self.seen
    }
}

/// The one read each drive waits for, by token, with what is known about the controller so far.
static OFFERS: Mutex<Option<HashMap<String, (Ask, Value)>>> = Mutex::new(None);

/// Keeps the offer in an answer for its button. An answer without one takes an older offer back.
pub fn keep(token: &str, read: &Value) {
    let mut offers = OFFERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let offers = offers.get_or_insert_with(HashMap::new);
    offers.remove(token);
    if read["flashId"]["offer"] == true {
        let ask = if read["status"] == "offer" { Ask::Layout } else { Ask::FlashId };
        offers.insert(token.to_string(), (ask, read["components"].clone()));
    }
}

/// Takes the offer for this very read. A second press that was meant for the read before finds another offer or none, and gets nothing.
pub fn take(token: &str, ask: Ask) -> Result<Pressed, String> {
    let mut offers = OFFERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let offers = offers.get_or_insert_with(HashMap::new);
    if offers.get(token).is_some_and(|(kept, _)| *kept == ask) {
        if let Some((_, seen)) = offers.remove(token) {
            return Ok(Pressed { seen });
        }
    }
    Err("Check the drive first.".to_string())
}

/// What a press brought for a drive of the list: the layout, and when a read went out that brought nothing.
#[derive(Default)]
struct Earlier {
    layout: Option<Value>,
    asked: Option<(Ask, u64)>,
}
/// By what the drive says about itself, because its token is new after every refresh of the list.
static EARLIER: Mutex<Option<HashMap<String, Earlier>>> = Mutex::new(None);

/// Remembers what one press brought, so that the next check of the same drive neither forgets it nor asks for it again.
pub fn remember(drive: &str, ask: Ask, told: &Value, now: u64) {
    let mut all = EARLIER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let earlier = all.get_or_insert_with(HashMap::new).entry(drive.to_string()).or_default();
    if told["status"].is_string() {
        earlier.layout = Some(told.clone());
    } else if let (Some(layout), true) = (&mut earlier.layout, told["ok"] == true) {
        layout["flashId"] = told.clone();
    } else if told["sent"] == true {
        earlier.asked = Some((ask, now));
    }
}

/// The offer of a new check, with what an earlier press brought for the same drive. The check has just confirmed the drive.
pub fn with_earlier(drive: &str, mut offer: Value) -> Value {
    let all = EARLIER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(earlier) = all.as_ref().and_then(|all| all.get(drive)).filter(|_| offer["status"] == "offer") else { return offer };
    if let Some(layout) = &earlier.layout {
        offer = layout.clone();
    }
    if let Some((ask, when)) = earlier.asked {
        // Both reads begin with the same request, so the first button tells of either.
        if (offer["status"] == "offer" || ask == Ask::FlashId) && offer["flashId"]["offer"] == true {
            offer["flashId"]["askedAt"] = json!(when.max(offer["flashId"]["askedAt"].as_u64().unwrap_or(0)));
        }
    }
    offer
}

/// Every made-up drive of a test starts as one that was never asked.
#[cfg(test)]
pub fn forget(made_up: &str) {
    if let Some(all) = EARLIER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_mut() {
        all.retain(|drive, _| !drive.contains(made_up));
    }
}

/// What each drive of the window's list says about itself, by token. The window needs it when a helper did the reading: what the
/// helper remembers ends with it, and a new helper gives the drives new names.
#[cfg(target_os = "linux")]
static LISTED: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

#[cfg(target_os = "linux")]
pub fn name_drives(names: &Value) {
    let names = names.as_object().into_iter().flatten().filter_map(|(token, drive)| Some((token.clone(), drive.as_str()?.to_string()))).collect();
    *LISTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(names);
}

#[cfg(target_os = "linux")]
pub fn drive_behind(token: &str) -> Option<String> {
    LISTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref()?.get(token).cloned()
}

/// The window keeps for itself that a press through the helper sent something, whatever came of it.
#[cfg(target_os = "linux")]
pub fn heard(drive: &str, ask: Ask, answer: &Result<Value, String>, now: u64) {
    let sent = match answer {
        Ok(told) => told["sent"] == true || told["ok"] == true || told["status"].is_string(),
        Err(error) => error.contains(SENT),
    };
    if sent {
        remember(drive, ask, &json!({"sent": true}), now);
    }
}

/// Adds to an answer without a result that a command went out for it.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
pub fn told(mut answer: Value, out: &Cell<bool>) -> Value {
    if out.get() && !answer["status"].is_string() && answer["ok"] != true {
        answer["sent"] = json!(true);
        if let Some(line) = answer["error"].as_str().filter(|line| !line.contains(SENT)) {
            answer["error"] = json!(format!("{line} {SENT}"));
        }
    }
    answer
}

pub const SENT: &str = "The drive may have received the command.";

/// One press of the button: the drive may be asked, it is still the drive that was checked, and then the read goes out once. The
/// answer counts only when the same drive is still there afterwards. After a failure the command may have reached the drive all
/// the same, so nothing is sent again and the line says so. `send` sets `out` as soon as the system took a command.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
pub fn once(ready: impl FnOnce() -> Result<(), String>, same_drive: impl Fn() -> Result<(), String>, out: &Cell<bool>, send: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    ready()?;
    same_drive()?;
    let answer = send().map_err(|error| if out.get() && no_access(&error) { "The system stopped the read half way.".to_string() } else { error });
    match (answer, same_drive()) {
        (Err(error), _) if !out.get() => Err(error),
        (Err(error), Ok(())) => Err(format!("{error} {SENT}")),
        (Err(error), Err(gone)) => Err(format!("{error} {SENT} {gone}")),
        (Ok(_), Err(gone)) => Err(format!("{gone} {SENT}")),
        (Ok(page), Ok(())) => Ok(page),
    }
}

/// Marks that a command went out: the system took it, whatever the drive said to it.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
pub fn marked<T>(out: &Cell<bool>, answer: Result<T, String>) -> Result<T, String> {
    if !answer.as_ref().is_err_and(|error| no_access(error)) {
        out.set(true);
    }
    answer
}

pub fn no_access(error: &str) -> bool {
    error == "administrator-required" || error == crate::LINUX_NVME_ACCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_check_allows_one_read_and_only_the_one_on_the_button() {
        let none = || Err("Check the drive first.".to_string());
        let layout = json!({"status": "offer", "flashId": {"ok": false, "offer": true}});
        let id = json!({"status": "live", "components": {"dies_per_ce": 2}, "flashId": {"ok": false, "offer": true}});
        assert_eq!(take("press-1", Ask::Layout), none(), "nothing was checked");
        keep("press-1", &layout);
        assert_eq!((take("press-2", Ask::Layout), take("press-1", Ask::FlashId)), (none(), none()), "another drive, another button");
        assert_eq!(take("press-1", Ask::Layout).map(|pressed| pressed.seen().clone()), Ok(Value::Null));
        // Two quick presses of the first button: by the time the second one is looked at, the drive waits for the next read.
        keep("press-1", &id);
        assert_eq!(take("press-1", Ask::Layout), none());
        assert_eq!(take("press-1", Ask::FlashId).map(|pressed| pressed.seen().clone()), Ok(json!({"dies_per_ce": 2})));
        assert_eq!(take("press-1", Ask::FlashId), none(), "a second press");
        for later in [json!({"status": "live", "flashId": {"ok": true, "hex": "2C"}}), json!({"status": "live", "flashId": {"ok": false, "error": "No."}}), json!({"status": "unavailable"}), Value::Null] {
            keep("press-1", &layout);
            keep("press-1", &later);
            assert_eq!(take("press-1", Ask::Layout), none(), "a newer check without an offer takes the old one back");
        }
        assert_eq!((Ask::from("layout"), Ask::from("flashId"), Ask::from("Layout"), Ask::from("")), (Some(Ask::Layout), Some(Ask::FlashId), None, None));
    }

    #[test]
    fn one_press_sends_at_most_once_and_only_to_the_checked_drive() {
        // `gone` is the look at the drive from which on it is another one: 1 before the read, 2 after it, 0 never.
        let run = |ready: Result<(), &str>, gone: usize, answer: Result<Vec<u8>, &str>| {
            let steps = std::cell::RefCell::new(Vec::new());
            let same = || { steps.borrow_mut().push("same"); let looks = steps.borrow().iter().filter(|step| **step == "same").count(); if gone > 0 && looks >= gone { Err("Another drive.".to_string()) } else { Ok(()) } };
            let out = Cell::new(false);
            let read = once(|| { steps.borrow_mut().push("ready"); ready.map_err(String::from) }, same, &out, || { steps.borrow_mut().push("send"); marked(&out, answer.map_err(String::from)) });
            (steps.into_inner(), read)
        };
        let (all, line) = (vec!["ready", "same", "send", "same"], |text: &str| Err(text.to_string()));
        assert_eq!(run(Ok(()), 0, Ok(vec![1])), (all.clone(), Ok(vec![1])));
        assert_eq!(run(Err("Not listed."), 0, Ok(vec![1])), (vec!["ready"], line("Not listed.")));
        assert_eq!(run(Ok(()), 1, Ok(vec![1])), (vec!["ready", "same"], line("Another drive.")));
        assert_eq!(run(Ok(()), 0, Err("Timed out.")), (all.clone(), line("Timed out. The drive may have received the command.")));
        assert_eq!(run(Ok(()), 2, Err("Timed out.")), (all.clone(), line("Timed out. The drive may have received the command. Another drive.")));
        assert_eq!(run(Ok(()), 2, Ok(vec![1])), (all.clone(), line("Another drive. The drive may have received the command.")), "an answer from who knows where is dropped");
        assert_eq!(run(Ok(()), 0, Err("administrator-required")), (all, line("administrator-required")), "refused before it went out");
        // The first command went out, and only the second one was refused by the system.
        let out = Cell::new(false);
        let half = once(|| Ok(()), || Ok(()), &out, || marked(&out, Ok(())).and_then(|_| marked(&out, Err("administrator-required".to_string()))));
        assert_eq!(told(json!({"ok": false}), &out), json!({"ok": false, "sent": true}));
        assert_eq!((told(json!({"ok": true}), &out), told(json!({"status": "live"}), &out)), (json!({"ok": true}), json!({"status": "live"})));
        out.set(false);
        out.set(true);
        assert_eq!(told(json!({"ok": false, "error": "No form SSID knows."}), &out)["error"], "No form SSID knows. The drive may have received the command.");
        assert_eq!(told(json!({"ok": false, "error": format!("No. {SENT}")}), &out)["error"], format!("No. {SENT}"));
        out.set(false);
        assert_eq!(half, line("The system stopped the read half way. The drive may have received the command."));
        assert_eq!(once(|| Ok(()), || Ok(()), &out, || Err("The drive could not be opened.".to_string())), line("The drive could not be opened."), "nothing went out");
    }

    #[test]
    fn the_next_check_keeps_what_a_press_brought() {
        let offer = || json!({"status": "offer", "maker": "Phison", "flashId": {"ok": false, "offer": true}});
        assert_eq!(with_earlier("kept-1", offer()), offer());
        remember("kept-1", Ask::Layout, &json!({"ok": false, "error": "The flash layout was not read. Timed out."}), 5);
        assert_eq!(with_earlier("kept-1", offer()), offer(), "nothing went out");
        remember("kept-1", Ask::Layout, &json!({"ok": false, "error": "The flash layout was not read. No page SSID can use came back.", "sent": true}), 7);
        assert_eq!(with_earlier("kept-1", offer())["flashId"], json!({"ok": false, "offer": true, "askedAt": 7}));
        let layout = json!({"status": "live", "readAt": 8, "components": {"dies_per_ce": 1}, "flashId": {"ok": false, "offer": true, "tried": true}});
        remember("kept-1", Ask::Layout, &layout, 8);
        assert_eq!(with_earlier("kept-1", offer()), layout);
        remember("kept-1", Ask::FlashId, &json!({"ok": false, "error": "The answer does not have a form SSID knows, so no flash ID is shown.", "sent": true}), 9);
        assert_eq!(with_earlier("kept-1", offer())["flashId"], json!({"ok": false, "offer": true, "tried": true, "askedAt": 9}));
        remember("kept-1", Ask::FlashId, &json!({"ok": true, "hex": "2C"}), 10);
        assert_eq!(with_earlier("kept-1", offer())["flashId"], json!({"ok": true, "hex": "2C"}));
        assert_eq!(with_earlier("kept-2", offer()), offer(), "another drive");
        assert_eq!(with_earlier("kept-1", json!({"status": "unavailable"})), json!({"status": "unavailable"}), "a check that could not offer it says so");
    }
}
