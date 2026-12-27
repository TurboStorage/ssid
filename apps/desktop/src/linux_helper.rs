//! Reads that need root on Linux. The window stays with the person who opened it. A second copy of this program, started
//! through the system's own password window (pkexec), does whole operations for it and nothing else: list the drives, read
//! their health, check one, and read one Identify page, one flash ID or one flash layout. It takes one JSON line for each on its input, answers on its output,
//! opens no window, writes no file, and ends when its input closes, which also happens when SSID ends in any way.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

pub const ARGUMENT: &str = "--drive-helper";
const PKEXEC: &str = "/usr/bin/pkexec";
/// An answer is a few hundred thousand characters at most. A request is one short line.
const LONGEST_ANSWER: u64 = 64 * 1024 * 1024;
const LONGEST_REQUEST: u64 = 4096;

/// One line, without its end. None at the end of the input or when the line is longer than allowed.
fn line(input: &mut impl BufRead, longest: u64) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    input.by_ref().take(longest).read_until(b'\n', &mut line).ok()?;
    (line.pop() == Some(b'\n')).then_some(line)
}

fn say(output: &Mutex<impl Write>, value: &Value) -> std::io::Result<()> {
    let mut output = output.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    writeln!(output, "{value}")?;
    output.flush()
}

/// The helper's side: one answer for each request, and the step a check is at while it runs.
fn serve(mut input: impl BufRead, output: impl Write + Send, step: impl Fn() -> u64 + Sync, answer: impl Fn(&str, &str) -> Result<Value, String>) {
    let output = Mutex::new(output);
    if say(&output, &json!({"ready": true})).is_err() {
        return;
    }
    while let Some(request) = line(&mut input, LONGEST_REQUEST) {
        let request: Value = serde_json::from_slice(&request).unwrap_or(Value::Null);
        let text = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let result = std::thread::scope(|scope| {
            let (done, wait) = mpsc::channel::<()>();
            let (output, step) = (&output, &step);
            scope.spawn(move || {
                let mut told = 0;
                while wait.recv_timeout(Duration::from_millis(100)) == Err(mpsc::RecvTimeoutError::Timeout) {
                    let now = step();
                    if now != told && say(output, &json!({"step": now})).is_err() {
                        return;
                    }
                    told = now;
                }
            });
            let result = answer(&text("do"), &text("token"));
            drop(done);
            result
        });
        let reply = match result {
            Ok(value) => json!({"ok": value}),
            Err(error) => json!({"error": error}),
        };
        if say(&output, &reply).is_err() {
            return;
        }
    }
}

/// Runs this copy of the program as the helper. It serves root only, because everybody else can read as much without it.
pub fn run() -> i32 {
    // SAFETY: a plain question to the system.
    if unsafe { libc::geteuid() } != 0 {
        return 1;
    }
    serve(std::io::stdin().lock(), std::io::stdout(), crate::check_step, answer);
    0
}

/// Everything the helper does. The window asks for one of these by name.
pub fn answer(what: &str, token: &str) -> Result<Value, String> {
    match what {
        "list" => crate::list_with_drives(),
        "health" => Ok(crate::health_now()),
        "check" => crate::check_controller(token).map(|(result, page)| json!({"result": result, "page": page})),
        "page" => crate::captured_page(token),
        crate::makers::LIST => crate::makers::list(token),
        what if what.starts_with(crate::makers::ASKED) => crate::makers::read(token, &what[crate::makers::ASKED.len()..]),
        what => match crate::press::Ask::from(what) {
            Some(ask) => crate::read_on_press(token, ask),
            None => Err("The helper does not know this request.".to_string()),
        },
    }
}

struct Helper {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

static HELPER: Mutex<Option<Helper>> = Mutex::new(None);
/// The same fact without waiting for a read or for the password window.
static RUNNING: AtomicBool = AtomicBool::new(false);
static STARTING: Mutex<()> = Mutex::new(());

fn helper() -> std::sync::MutexGuard<'static, Option<Helper>> {
    HELPER.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The window's side of one request. None when the helper is gone.
fn exchange(input: &mut impl Write, output: &mut impl BufRead, what: &str, token: &str, step: impl Fn(u64)) -> Option<Result<Value, String>> {
    writeln!(input, "{}", json!({"do": what, "token": token})).and_then(|_| input.flush()).ok()?;
    loop {
        let mut reply: Value = serde_json::from_slice(&line(output, LONGEST_ANSWER)?).ok()?;
        if let Some(now) = reply.get("step").and_then(Value::as_u64) {
            step(now);
        } else if let Some(error) = reply.get("error").and_then(Value::as_str) {
            return Some(Err(error.to_string()));
        } else {
            return reply.get_mut("ok").map(|value| Ok(value.take()));
        }
    }
}

/// The helper can have ended after the command of a press was already on its way.
pub fn lost(what: &str) -> String {
    let sent = if crate::press::Ask::from(what).is_some() || what.starts_with(crate::makers::ASKED) { format!(" {}", crate::press::SENT) } else { String::new() };
    format!("SSID lost its administrator access. Allow it again to go on.{sent}")
}

/// Asks the helper. None when there is none, so the caller reads with this account's own rights.
pub fn ask(what: &str, token: &str) -> Option<Result<Value, String>> {
    let mut helper = helper();
    let running = helper.as_mut()?;
    let answer = exchange(&mut running.input, &mut running.output, what, token, crate::set_check_step);
    crate::set_check_step(0);
    if answer.is_none() {
        // Closing its input ends it. Its end code is collected so that nothing is left behind.
        crate::forget_list();
        RUNNING.store(false, Ordering::Relaxed);
        if let Some(Helper { mut child, input, output }) = helper.take() {
            drop((input, output));
            let _ = child.wait();
        }
        return Some(Err(lost(what)));
    }
    answer
}

pub fn is_running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

/// What pkexec's end codes mean (pkexec(1)): 126 when the person closed the window, 127 when it could not ask or was refused.
fn refusal(code: Option<i32>) -> String {
    match code {
        Some(126) => "Access was not allowed. You can try again.",
        Some(127) => "The system did not ask for a password, or refused it. A desktop needs a polkit agent for this. You can also start SSID with sudo.",
        _ => "SSID did not get administrator access.",
    }
    .to_string()
}

/// Whether the file and every folder above it belong to root and nobody else can write there. Otherwise another program of
/// the same account could put its own file in this one's place and get root's rights with the person's password.
fn only_root_can_change(program: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    program.is_absolute() && program.ancestors().all(|path| std::fs::symlink_metadata(path).is_ok_and(|info| !info.is_symlink() && info.uid() == 0 && info.mode() & 0o022 == 0))
}

/// Starts the helper. The system asks the person for a password first, in a window of its own.
pub fn start() -> Result<(), String> {
    let Ok(_one) = STARTING.try_lock() else { return Err("The password window is already open.".to_string()) };
    if is_running() {
        return Ok(());
    }
    let program = std::env::current_exe().and_then(std::fs::canonicalize).map_err(|_| "SSID could not find its own program file.".to_string())?;
    start_from(&program)
}

fn start_from(program: &std::path::Path) -> Result<(), String> {
    if !std::path::Path::new(PKEXEC).is_file() {
        return Err("This system has no pkexec to ask for administrator access. Start SSID with sudo instead.".to_string());
    }
    if !only_root_can_change(program) {
        return Err("SSID gets administrator access only when it is installed: run sudo ./install.sh from its folder, then open it from the menu. You can also start it with sudo.".to_string());
    }
    let mut child = Command::new(PKEXEC)
        .arg("--disable-internal-agent")
        .arg(program)
        .arg(ARGUMENT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| refusal(None))?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else { return Err(refusal(None)) };
    let mut output = BufReader::new(output);
    let ready = line(&mut output, LONGEST_REQUEST).and_then(|line| serde_json::from_slice::<Value>(&line).ok()).is_some_and(|line| line["ready"] == true);
    if !ready {
        drop((input, output));
        return Err(refusal(child.wait().ok().and_then(|status| status.code())));
    }
    let mut helper = helper();
    crate::forget_list();
    *helper = Some(Helper { child, input, output });
    RUNNING.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
fn start_shell(script: &str) {
    let mut child = Command::new("/bin/sh").args(["-c", script]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("a shell");
    let (input, output) = (child.stdin.take().expect("input"), BufReader::new(child.stdout.take().expect("output")));
    *helper() = Some(Helper { child, input, output });
    RUNNING.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_that_is_lost_during_a_press_may_have_sent_the_command() {
        for (what, sent) in [("layout", true), ("flashId", true), ("check", false), ("list", false), ("health", false), ("page", false)] {
            assert_eq!(lost(what).ends_with(crate::press::SENT), sent, "{what}");
        }
    }
    use std::sync::atomic::AtomicU64;

    #[test]
    fn each_request_gets_one_answer_and_unknown_ones_an_error() {
        let requests = "{\"do\":\"list\"}\n{\"do\":\"check\",\"token\":\"t-1\"}\nnot json\n{\"do\":\"format\"}\n{\"do\":\"list\"";
        let mut said = Vec::new();
        serve(requests.as_bytes(), &mut said, || 0, |what, token| match what {
            "list" => Ok(json!([1])),
            "check" => Ok(json!(token)),
            _ => Err("no".to_string()),
        });
        assert_eq!(String::from_utf8(said).unwrap(), "{\"ready\":true}\n{\"ok\":[1]}\n{\"ok\":\"t-1\"}\n{\"error\":\"no\"}\n{\"error\":\"no\"}\n", "a request without its end is not done");
    }

    #[test]
    fn a_request_that_is_too_long_ends_the_helper() {
        let mut said = Vec::new();
        serve(format!("{}\n{{\"do\":\"list\"}}\n", "x".repeat(5000)).as_bytes(), &mut said, || 0, |_, _| Ok(json!(1)));
        assert_eq!(said, b"{\"ready\":true}\n");
    }

    #[test]
    fn steps_come_before_the_answer() {
        let steps = AtomicU64::new(0);
        let mut said = Vec::new();
        serve("{\"do\":\"check\"}\n".as_bytes(), &mut said, || steps.load(Ordering::Relaxed), |_, _| {
            steps.store(3, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(350));
            Ok(json!("done"))
        });
        let mut input = Vec::new();
        let seen = AtomicU64::new(0);
        let mut output = &said[b"{\"ready\":true}\n".len()..];
        assert_eq!(exchange(&mut input, &mut output, "check", "t", |step| seen.store(step, Ordering::Relaxed)), Some(Ok(json!("done"))));
        assert_eq!((seen.load(Ordering::Relaxed), input.as_slice()), (3, b"{\"do\":\"check\",\"token\":\"t\"}\n".as_slice()));
    }

    #[test]
    fn a_helper_that_is_gone_or_talks_nonsense_gives_nothing() {
        for said in ["", "{\"ok\":1", "nonsense\n", "{}\n"] {
            assert_eq!(exchange(&mut Vec::new(), &mut said.as_bytes(), "list", "", |_| ()), None, "{said}");
        }
        assert_eq!(exchange(&mut Vec::new(), &mut "{\"error\":\"no\"}\n".as_bytes(), "list", "", |_| ()), Some(Err("no".to_string())));
        assert!(ask("list", "").is_none(), "without a helper the caller reads itself");
    }

    #[test]
    fn only_a_program_that_belongs_to_root_gets_its_rights() {
        let shell = std::fs::canonicalize("/bin/sh").unwrap();
        assert!(only_root_can_change(&shell), "{}", shell.display());
        let own = std::env::temp_dir().join(format!("ssid-own-{}", std::process::id()));
        std::fs::write(&own, "").unwrap();
        assert!(!only_root_can_change(&own), "everybody can write in the folder for temporary files");
        std::fs::remove_file(&own).unwrap();
        assert!(!only_root_can_change(&own) && !only_root_can_change(std::path::Path::new("ssid")));
    }

    /// The whole way with the installed copy in /opt/ssid: pkexec, the list, the health, and the end of the helper.
    #[test]
    #[ignore = "asks the system for administrator access"]
    fn live_helper() {
        start_from(std::path::Path::new("/opt/ssid/ssid")).unwrap();
        assert!(is_running());
        let list = ask("list", "").unwrap().unwrap();
        println!("disks: {}", list["disks"].as_array().unwrap().len());
        assert_eq!(ask("health", "").unwrap().unwrap()["status"], "ok");
        assert_eq!(ask("check", "no such drive"), Some(Err("Stale or unknown controller selection.".to_string())));
        assert_eq!(ask("format", ""), Some(Err("The helper does not know this request.".to_string())));
        let Helper { mut child, input, output } = helper().take().unwrap();
        drop((input, output));
        println!("helper ended: {:?}", child.wait().unwrap().code());
    }

    /// In a process of its own, because there is one helper for the whole program.
    #[test]
    #[ignore = "a part of the test after it"]
    fn child_with_a_helper() {
        start_shell("read line; case \"$line\" in *maker-reads*token-1*) echo '{\"ok\":[{\"id\":\"one\"}]}';; *) echo '{\"error\":\"another question\"}';; esac; read line");
        assert_eq!(crate::makers::list_for_window("token-1"), Ok(json!([{"id": "one"}])));
        println!("asked the helper");
    }

    #[test]
    fn the_reads_for_a_drive_come_from_the_program_that_made_the_list() {
        let child = Command::new(std::env::current_exe().unwrap()).args(["--exact", "linux_helper::tests::child_with_a_helper", "--ignored", "--nocapture"]).output().unwrap();
        assert!(child.status.success() && String::from_utf8_lossy(&child.stdout).contains("asked the helper"), "{}", String::from_utf8_lossy(&child.stderr));
        assert_eq!(answer(crate::makers::LIST, "no such drive"), Err("Stale or unknown controller selection.".to_string()));
    }

    #[test]
    fn a_refused_password_window_has_its_own_sentence() {
        assert!(refusal(Some(126)).contains("not allowed") && refusal(Some(127)).contains("sudo"));
    }
}
