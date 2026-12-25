//! Runs llama.cpp's own server for a model file on this computer, and starts Ollama when it is off.
//! One thread owns both, because Linux ends a child together with the thread that started it.
use crate::child::{self, Child};
use crate::{folder, local};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// The model leaves the graphics card after this long without a question.
const IDLE: Duration = Duration::from_secs(300);
const MOST_LOG: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    program: PathBuf,
    model: PathBuf,
    context: u64,
    cache: String,
    layers: String,
    logs: PathBuf,
}

impl Setup {
    /// Reads the saved settings. `model` is the file that was picked.
    pub fn new(settings: &Value, model: &str, data: &Path) -> Result<Setup, String> {
        let text = |key: &str| settings[key].as_str().unwrap_or("");
        let model = PathBuf::from(model);
        if !local::on_a_local_disk(&model) || !local::is_model(&model) || !model.is_file() {
            return Err("The model file was not found. Pick another one in Settings.".to_string());
        }
        let program = match text("cellProgram") {
            "" => local::known_program(data).ok_or("Pick a llama.cpp program in Settings, or download one there.")?,
            chosen => PathBuf::from(chosen),
        };
        if !local::on_a_local_disk(&program) || !local::is_program(&program) || !program.is_file() {
            return Err("The llama.cpp program was not found. Pick it in Settings.".to_string());
        }
        let layers = match text("cellGpu") {
            "cpu" => "0".to_string(),
            "layers" => settings["cellLayers"].as_u64().unwrap_or(0).min(999).to_string(),
            _ => "auto".to_string(),
        };
        let context = settings["cellContext"].as_u64().unwrap_or(16384).clamp(2048, 262_144);
        let cache = if text("cellCache") == "f16" { "f16" } else { "q8_0" }.to_string();
        Ok(Setup { program, model, context, cache, layers, logs: data.to_path_buf() })
    }

    fn arguments(&self, port: u16, log: &Path) -> Vec<String> {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        [
            "--offline", "--host", "127.0.0.1", "--port", &port.to_string(), "--parallel", "1", "--no-webui",
            "--model", &text(&self.model), "--ctx-size", &self.context.to_string(), "--cache-type-k", &self.cache, "--cache-type-v", &self.cache,
            "--gpu-layers", &self.layers, "--log-verbosity", "4", "--log-file", &text(log),
        ].map(str::to_string).to_vec()
    }
}

/// Where to ask, and the key that only SSID knows.
#[derive(Clone, Debug)]
pub struct Address {
    pub url: String,
    pub key: String,
}

type Reply = Sender<Result<Address, String>>;
/// Says whether the person has stopped waiting.
type Stopped = Box<dyn Fn() -> bool + Send>;

enum Order {
    Model(Setup, Stopped, Reply),
    Ollama(u64, Stopped, Reply),
    LetGo(Sender<()>),
}

static OWNER: LazyLock<Sender<Order>> = LazyLock::new(|| {
    let (sender, orders) = channel();
    std::thread::spawn(move || own(&orders));
    sender
});
static NOW: Mutex<Value> = Mutex::new(Value::Null);
static ANSWERING: AtomicUsize = AtomicUsize::new(0);

/// While this lives, the model is not let go.
pub struct InUse;
impl InUse {
    pub fn new() -> InUse {
        ANSWERING.fetch_add(1, Ordering::Relaxed);
        InUse
    }
}
impl Drop for InUse {
    fn drop(&mut self) {
        ANSWERING.fetch_sub(1, Ordering::Relaxed);
    }
}

fn tell(now: Value) {
    *NOW.lock().unwrap_or_else(|now| now.into_inner()) = now;
}

/// What SSID's own server is doing: null, or its stage, model file and a report.
pub fn status() -> Value {
    NOW.lock().unwrap_or_else(|now| now.into_inner()).clone()
}

fn ask(order: impl FnOnce(Reply) -> Order) -> Result<Address, String> {
    let (reply, answer) = channel();
    let _ = OWNER.send(order(reply));
    answer.recv().unwrap_or_else(|_| Err("The model server could not be started.".to_string()))
}

/// Waits until the model answers. It is started when it is not running, or when its settings changed.
pub fn ready(setup: Setup, stopped: impl Fn() -> bool + Send + 'static) -> Result<Address, String> {
    ask(|reply| Order::Model(setup, Box::new(stopped), reply))
}

/// Waits until Ollama answers, and starts it when it is off.
pub fn ollama(context: u64, stopped: impl Fn() -> bool + Send + 'static) -> Result<(), String> {
    ask(|reply| Order::Ollama(context, Box::new(stopped), reply)).map(|_| ())
}

/// Ends SSID's own server, which frees the memory it used.
pub fn let_go() {
    let (done, wait) = channel();
    let _ = OWNER.send(Order::LetGo(done));
    let _ = wait.recv_timeout(Duration::from_secs(10));
}

struct Running {
    setup: Setup,
    address: Address,
    port: u16,
    child: Child,
    log: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        tell(Value::Null);
    }
}

fn own(orders: &Receiver<Order>) {
    let (mut model, mut ollama, mut used): (Option<Running>, Option<Child>, Instant) = (None, None, Instant::now());
    loop {
        match orders.recv_timeout(Duration::from_secs(2)) {
            Ok(Order::Model(setup, stopped, reply)) => {
                let same = model.as_mut().is_some_and(|running| running.setup == setup && running.child.alive() && running.child.listens(running.port));
                if !same {
                    end(&mut model);
                    match start(setup, &stopped) {
                        Ok(running) => model = Some(running),
                        Err(error) => {
                            tell(Value::Null);
                            let _ = reply.send(Err(error));
                            continue;
                        }
                    }
                }
                used = Instant::now();
                if let Some(running) = &model {
                    let _ = reply.send(Ok(running.address.clone()));
                }
            }
            Ok(Order::Ollama(context, stopped, reply)) => {
                let _ = reply.send(start_ollama(&mut ollama, context, &stopped));
            }
            Ok(Order::LetGo(done)) => {
                end(&mut model);
                let _ = done.send(());
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                if ANSWERING.load(Ordering::Relaxed) > 0 {
                    used = Instant::now();
                } else if used.elapsed() > IDLE || model.as_mut().is_some_and(|running| !running.child.alive()) {
                    end(&mut model);
                }
            }
        }
    }
}

/// The log can hold parts of a chat, so it goes when the server does.
fn end(model: &mut Option<Running>) {
    if let Some(running) = model.take() {
        let log = running.log.clone();
        drop(running);
        remove_log(&log);
    }
}

fn remove_log(log: &Path) {
    if let Some((dir, name)) = log.parent().zip(log.file_name()) {
        if let Ok(held) = folder::hold(dir) {
            let _ = std::fs::remove_file(held.path().join(name));
        }
    }
}

fn answers(url: &str) -> bool {
    crate::cell::agent().get(url).config().timeout_global(Some(Duration::from_secs(2))).build().call().is_ok_and(|answer| answer.status().is_success())
}

fn start(setup: Setup, stopped: &Stopped) -> Result<Running, String> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|_| "The model server could not be started.".to_string())?;
    let key: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).and_then(|free| free.local_addr()).map_err(|_| "This computer has no free port for the model server.".to_string())?.port();
    let held = folder::hold(&setup.logs)?.inside("cell")?.inside("logs")?;
    // Logs of a server that was cut off with SSID are cleared here.
    for old in std::fs::read_dir(held.path()).into_iter().flatten().flatten().filter(|old| old.file_name().to_string_lossy().ends_with(".log")) {
        let _ = std::fs::remove_file(old.path());
    }
    let log = held.path().join(format!("{}.log", &key[..16]));
    drop(held);
    tell(json!({"stage": "starting", "model": setup.model}));
    // Other programs can read a command line, so the key goes another way.
    let mut child = child::start(&setup.program, &setup.arguments(port, &log), &[("LLAMA_API_KEY", key.clone())])?;
    let address = Address { url: format!("http://127.0.0.1:{port}"), key };
    let begun = Instant::now();
    let failed = |child: Child, words: String| {
        drop(child);
        remove_log(&log);
        Err(words)
    };
    loop {
        if stopped() {
            return failed(child, "Stopped.".to_string());
        }
        if !child.alive() {
            let words = why(&tail(&log));
            return failed(child, words);
        }
        // Another program could have taken the port in between, so the server there must be the one just started.
        if child.listens(port) && answers(&format!("{}/health", address.url)) {
            break;
        }
        if begun.elapsed() > Duration::from_secs(600) {
            return failed(child, "The model took longer than 10 minutes to load. Try a smaller one.".to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    tell(json!({"stage": "ready", "model": setup.model, "report": report(&tail(&log)), "seconds": begun.elapsed().as_secs()}));
    Ok(Running { setup, address, port, child, log })
}

fn tail(log: &Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let mut bytes = Vec::new();
    if let Ok(mut file) = std::fs::File::open(log) {
        let length = file.metadata().map_or(0, |info| info.len());
        let _ = file.seek(SeekFrom::Start(length.saturating_sub(MOST_LOG)));
        let _ = file.take(MOST_LOG).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// How much of the model is on the graphics card, from the server's own log.
fn report(log: &str) -> Option<String> {
    let line = log.lines().rev().find(|line| line.contains("offloaded ") && line.contains(" layers to GPU"))?;
    let (on, all) = line.split_once("offloaded ")?.1.split_whitespace().next()?.split_once('/')?;
    let (on, all): (u32, u32) = (on.parse().ok()?, all.parse().ok()?);
    Some(match on {
        0 => "Runs on the processor.".to_string(),
        _ if on == all => format!("All {all} layers are on the graphics card."),
        _ => format!("{on} of {all} layers are on the graphics card."),
    })
}

/// The server's last complaint and what helps against it.
fn why(log: &str) -> String {
    let complaint = log.lines().rev().find(|line| ["error", "failed", "unable", "invalid"].iter().any(|word| line.to_ascii_lowercase().contains(word))).unwrap_or("");
    let words: String = complaint.chars().filter(|letter| !letter.is_control()).take(240).collect();
    let whole = log.to_ascii_lowercase();
    let help = hint(&whole).unwrap_or("Pick another model or another llama.cpp program in Settings.");
    if words.is_empty() { format!("The model server closed while it was starting. {help}") } else { format!("The model server closed while it was starting: {} {help}", words.trim()) }
}

/// What helps against a known problem.
pub fn hint(words: &str) -> Option<&'static str> {
    let words = words.to_ascii_lowercase();
    let has = |parts: &[&str]| parts.iter().any(|part| words.contains(part));
    if has(&["exceed_context", "exceeds the available context", "context length", "context size", "context_length"]) {
        Some("Start a new chat, or raise the context in Settings.")
    } else if has(&["unknown model architecture", "unsupported model", "chat template"]) {
        Some("This llama.cpp is too old for the model, or the model cannot chat. Get a newer program in Settings or pick another model.")
    } else if has(&["out of memory", "failed to alloc", "allocation failed", "unable to allocate", "memory allocation"]) {
        Some("There is not enough memory. Pick a smaller model, lower the context, or use the processor in Settings.")
    } else {
        None
    }
}

fn start_ollama(running: &mut Option<Child>, context: u64, stopped: &Stopped) -> Result<Address, String> {
    let address = Address { url: "http://127.0.0.1:11434".to_string(), key: String::new() };
    let check = format!("{}/api/version", address.url);
    if answers(&check) {
        return Ok(address);
    }
    let program = local::ollama_program().ok_or("Ollama is not installed.")?;
    let set = |name, value: &str| (name, value.to_string());
    // It answers this computer only, does not use its cloud models, and keeps unfinished downloads.
    let variables = [set("OLLAMA_HOST", "127.0.0.1:11434"), set("OLLAMA_NO_CLOUD", "1"), set("OLLAMA_NOPRUNE", "1"), set("OLLAMA_CONTEXT_LENGTH", &context.to_string())];
    *running = None;
    *running = Some(child::start(&program, &["serve".to_string()], &variables)?);
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(30) && !stopped() {
        if answers(&check) {
            return Ok(address);
        }
        if !running.as_mut().is_some_and(Child::alive) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    *running = None;
    Err("Ollama did not start. Open it yourself and ask again.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_only_listens_here() {
        let setup = Setup { program: "p".into(), model: "m.gguf".into(), context: 8192, cache: "q8_0".into(), layers: "auto".into(), logs: "d".into() };
        let arguments = setup.arguments(5123, Path::new("x.log"));
        for pair in [["--host", "127.0.0.1"], ["--port", "5123"], ["--ctx-size", "8192"], ["--gpu-layers", "auto"], ["--cache-type-k", "q8_0"], ["--parallel", "1"]] {
            assert!(arguments.windows(2).any(|two| two == pair), "{pair:?}");
        }
        assert!(arguments.contains(&"--offline".to_string()) && arguments.contains(&"--no-webui".to_string()) && !arguments.contains(&"--api-key".to_string()));
    }

    #[test]
    fn a_setup_needs_a_real_model_and_program() {
        let base = crate::folder::tests::scratch("setup");
        std::fs::create_dir_all(&base).unwrap();
        let (model, program) = (base.join("a.gguf"), base.join(if cfg!(windows) { "llama-server.exe" } else { "llama-server" }));
        let settings = json!({"cellProgram": program, "cellGpu": "layers", "cellLayers": 12, "cellContext": 5, "cellCache": "f16"});
        assert!(Setup::new(&settings, model.to_str().unwrap(), &base).is_err());
        std::fs::write(&model, "x").unwrap();
        assert!(Setup::new(&settings, model.to_str().unwrap(), &base).is_err());
        std::fs::write(&program, "x").unwrap();
        let setup = Setup::new(&settings, model.to_str().unwrap(), &base).unwrap();
        assert_eq!((setup.layers.as_str(), setup.context, setup.cache.as_str()), ("12", 2048, "f16"));
        assert!(Setup::new(&json!({"cellProgram": model}), model.to_str().unwrap(), &base).is_err());
        assert!(Setup::new(&settings, program.to_str().unwrap(), &base).is_err());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_log_gives_a_report_and_a_reason() {
        assert_eq!(report("x\nload_tensors: offloaded 29/29 layers to GPU\ny"), Some("All 29 layers are on the graphics card.".into()));
        assert_eq!(report("load_tensors: offloaded 12/29 layers to GPU"), Some("12 of 29 layers are on the graphics card.".into()));
        assert_eq!(report("load_tensors: offloaded 0/29 layers to GPU"), Some("Runs on the processor.".into()));
        assert_eq!(report("nothing"), None);
        assert!(why("ok\nllama_model_load: error loading model: unknown model architecture: 'zz'\n").contains("too old"));
        assert!(why("ggml: failed to allocate buffer, out of memory\n").contains("smaller model"));
        assert!(why("").starts_with("The model server closed"));
    }
}
