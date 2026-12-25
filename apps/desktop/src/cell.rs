//! Cell, the assistant. It asks the model the person picked: a server on this computer, SSID's own
//! llama.cpp server, or a cloud provider. A model may propose one of a few fixed actions. They are only
//! handed to the page, which asks the person first.
use crate::{cloud, engine, local};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Servers with a fixed address on this computer: id, name and port.
const SERVERS: [(&str, &str, u16); 6] = [
    ("llama_cpp", "llama.cpp", 8080), ("lm_studio", "LM Studio", 1234), ("ollama", "Ollama", 11434),
    ("jan", "Jan", 1337), ("vllm", "vLLM", 8000), ("gpt4all", "GPT4All", 4891),
];
const MOST_LIST: u64 = 2 * 1024 * 1024;
const MOST_LINE: usize = 1024 * 1024;
const MOST_ANSWER: usize = 256 * 1024;
const MOST_QUESTION: usize = 256 * 1024;

/// Every address is on this computer. "other" is a server on a port the user typed.
fn address(server: &str, port: u16) -> Result<String, String> {
    let port = match SERVERS.iter().find(|(id, ..)| *id == server) {
        Some((_, _, port)) => *port,
        None if server == "other" && port >= 1024 => port,
        None => return Err("Choose a model server in Settings.".to_string()),
    };
    Ok(format!("http://127.0.0.1:{port}/v1"))
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(1)))
        // A server that loads the model first can take minutes before it answers at all.
        .timeout_recv_response(Some(Duration::from_secs(600)))
        .timeout_per_read(Some(Duration::from_secs(600)))
        .build()
        .into()
}

/// Name, state and memory need of each model. The rest of the list, such as file paths, stays here.
fn models(body: &Value) -> Vec<Value> {
    let text = |value: &Value| value.as_str().map(|text| text.chars().filter(|c| !c.is_control()).take(300).collect::<String>());
    body["data"].as_array().into_iter().flatten().take(256).filter_map(|model| {
        let name = text(&model["id"]).filter(|name| !name.is_empty())?;
        let devices = model["memory"]["max"]["devices"].as_array();
        let memory: u64 = devices.into_iter().flatten().filter(|device| device["kind"] == "device")
            .map(|device| ["model", "context", "compute"].iter().filter_map(|part| device[part].as_u64()).sum::<u64>()).sum();
        Some(json!({
            "name": name,
            "loaded": model["status"]["value"].as_str().map(|state| state == "loaded"),
            "memoryBytes": if memory > 0 { json!(memory) } else { Value::Null },
            "context": model["context_length"].as_u64(),
        }))
    }).collect()
}

fn look(id: &str, name: &str, port: u16) -> Option<Value> {
    let mut answer = agent().get(format!("http://127.0.0.1:{port}/v1/models")).config()
        .timeout_global(Some(Duration::from_secs(4))).build().call().ok()?;
    if !answer.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    answer.body_mut().as_reader().take(MOST_LIST).read_to_end(&mut body).ok()?;
    let body: Value = serde_json::from_slice(&body).ok()?;
    body["data"].as_array()?;
    // LocalAI uses the same port as llama.cpp, which names itself as the owner of its models.
    let local_ai = id == "llama_cpp" && body["data"][0]["owned_by"].as_str().is_some_and(|owner| owner != "llamacpp");
    Some(json!({"id": id, "name": if local_ai { "LocalAI" } else { name }, "port": port, "models": models(&body)}))
}

/// The model servers that answer now, asked all at once, and the installed ones that are off.
pub fn servers(other_port: u16) -> Value {
    let mut list = SERVERS.to_vec();
    if other_port >= 1024 && !list.iter().any(|(_, _, port)| *port == other_port) {
        list.push(("other", "Other server", other_port));
    }
    let mut found: Vec<Value> = std::thread::scope(|scope| {
        let asked: Vec<_> = list.into_iter().map(|(id, name, port)| scope.spawn(move || look(id, name, port))).collect();
        asked.into_iter().filter_map(|task| task.join().ok().flatten()).collect()
    });
    let running: Vec<String> = found.iter().filter_map(|server| server["id"].as_str().map(str::to_string)).collect();
    found.extend(local::stopped(&running.iter().map(String::as_str).collect::<Vec<_>>()));
    json!(found)
}

#[derive(Debug, PartialEq)]
pub enum Piece {
    Text(String),
    Thinking,
    /// A part of a proposed action: its place in the answer, its name and a part of its values.
    Action(u64, String, String),
    End(String),
}

/// Splits the server's event stream into pieces of the answer. Chunks may end anywhere, even inside a letter.
#[derive(Default)]
struct Stream {
    pending: Vec<u8>,
    ended: bool,
}

impl Stream {
    fn feed(&mut self, chunk: &[u8]) -> Result<Vec<Piece>, String> {
        self.pending.extend_from_slice(chunk);
        let mut pieces = Vec::new();
        while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let Some(data) = line.strip_prefix(b"data:").map(<[u8]>::trim_ascii) else { continue };
            if data == b"[DONE]" {
                self.ended = true;
                continue;
            }
            let event: Value = serde_json::from_slice(data).map_err(|_| "The model server sent an answer SSID cannot read.".to_string())?;
            if let Some(reason) = refusal(&event) {
                return Err(format!("The model server said: {reason}"));
            }
            if let Some(kind) = event["type"].as_str() {
                let (piece, ended) = cloud::anthropic_piece(kind, &event);
                pieces.extend(piece);
                self.ended |= ended;
                continue;
            }
            let choice = &event["choices"][0];
            for call in choice["delta"]["tool_calls"].as_array().into_iter().flatten() {
                let text = |part: &str| call["function"][part].as_str().unwrap_or("").to_string();
                pieces.push(Piece::Action(call["index"].as_u64().unwrap_or(0), text("name"), text("arguments")));
            }
            if let Some(text) = choice["delta"]["content"].as_str().filter(|text| !text.is_empty()) {
                pieces.push(Piece::Text(text.to_string()));
            } else if ["reasoning_content", "reasoning"].iter().any(|key| choice["delta"][key].as_str().is_some_and(|text| !text.is_empty())) {
                pieces.push(Piece::Thinking);
            }
            if let Some(reason) = choice["finish_reason"].as_str() {
                self.ended = true;
                pieces.push(Piece::End(reason.to_string()));
            }
        }
        if self.pending.len() > MOST_LINE {
            return Err("The model server sent an answer SSID cannot read.".to_string());
        }
        Ok(pieces)
    }
}

/// The server's own words for why it refused, if it gave any.
pub fn refusal(answer: &Value) -> Option<String> {
    // Google wraps its answer in a list.
    let answer = answer.get(0).unwrap_or(answer);
    let error = answer.get("error").filter(|error| !error.is_null())?;
    let words = error.as_str().or_else(|| error["message"].as_str()).unwrap_or("no reason given");
    Some(words.chars().filter(|c| !c.is_control()).take(400).collect())
}

#[derive(Default)]
struct Answer {
    text: String,
    calls: BTreeMap<u64, (String, String)>,
    stage: &'static str,
    error: Option<String>,
}

struct Job {
    id: String,
    canceled: AtomicBool,
    answer: Mutex<Answer>,
}

impl Job {
    fn set(&self, change: impl FnOnce(&mut Answer)) {
        if let Ok(mut answer) = self.answer.lock() {
            change(&mut answer);
        }
    }
}

static CURRENT: Mutex<Option<Arc<Job>>> = Mutex::new(None);

fn checked_messages(messages: &Value) -> Result<(), String> {
    let list = messages.as_array().filter(|list| !list.is_empty() && list.len() <= 64).ok_or("The question could not be sent.")?;
    let mut size = 0;
    for message in list {
        let known = matches!(message["role"].as_str(), Some("system" | "user" | "assistant"));
        size += message["content"].as_str().filter(|_| known).ok_or("The question could not be sent.")?.len();
    }
    if size > MOST_QUESTION { Err("This chat is too long. Start a new one.".to_string()) } else { Ok(()) }
}

/// The actions a model may propose. Reading drives and moving around is all there is: no tool runs,
/// downloads, exports or settings changes.
fn tool() -> Value {
    json!({
        "name": "ssid_action",
        "description": "Offer the person one step in SSID as a button. SSID asks them first, and nothing happens until they press it. Use it only when they ask for that step or it clearly helps. Kinds: open_drive opens a drive's page, open_area opens one part of a checked drive's report, check_drive reads one drive's details, check_all reads every drive, open_settings opens SSID's settings.",
        "parameters": {
            "type": "object",
            "properties": {
                "kind": {"type": "string", "enum": ["open_drive", "open_area", "check_drive", "check_all", "open_settings"]},
                "drive": {"type": "integer", "description": "The drive's number as listed under SCREEN. Needed for every kind that names a drive."},
                "area": {"type": "string", "enum": AREAS, "description": "Only for open_area."},
            },
            "required": ["kind"],
        },
    })
}
const AREAS: [&str; 7] = ["overview", "flash", "controller", "power", "health", "security", "raw"];

/// A proposed action with only its known parts, or None when anything about it is off.
fn action(name: &str, values: &str) -> Option<Value> {
    let values: Value = serde_json::from_str(values).ok().filter(|_| name == "ssid_action")?;
    let kind = values["kind"].as_str()?;
    let drive = values["drive"].as_u64().filter(|drive| (1..=256).contains(drive));
    let area = values["area"].as_str().filter(|area| AREAS.contains(area));
    match kind {
        "check_all" | "open_settings" => Some(json!({"kind": kind})),
        "open_drive" | "check_drive" => Some(json!({"kind": kind, "drive": drive?})),
        "open_area" => Some(json!({"kind": kind, "drive": drive?, "area": area?})),
        _ => None,
    }
}

/// What to ask and how. `model` is a file for SSID's own server and a name everywhere else.
pub struct Question {
    pub server: String,
    pub port: u16,
    pub model: String,
    pub messages: Value,
    pub actions: bool,
}

impl Question {
    fn body(&self, actions: bool) -> String {
        let tool = actions.then(tool);
        if self.server == "anthropic" {
            return cloud::anthropic_body(&self.model, &self.messages, tool).to_string();
        }
        let mut body = json!({"model": self.model, "messages": self.messages, "stream": true});
        if !cloud::is_cloud(&self.server) {
            // Models that can skip thinking are asked to, and the others to keep it short. Servers ignore what they do not know.
            body["max_tokens"] = json!(8192);
            body["temperature"] = json!(0.3);
            body["reasoning_effort"] = json!("low");
            body["chat_template_kwargs"] = json!({"enable_thinking": false, "reasoning_effort": "low"});
        }
        if let Some(tool) = tool {
            body["tools"] = json!([{"type": "function", "function": tool}]);
        }
        body.to_string()
    }
}

/// Asks the question on its own thread. The page then polls for the text that has arrived.
pub fn send(id: String, question: Question, settings: Value, data: &Path) -> Result<(), String> {
    checked_messages(&question.messages)?;
    if question.model.is_empty() || question.model.len() > 1000 {
        return Err("Choose a model first.".to_string());
    }
    let own = if question.server == "own" { Some(engine::Setup::new(&settings, &question.model, data)?) } else { None };
    if own.is_none() && !cloud::is_cloud(&question.server) {
        address(&question.server, question.port)?;
    }
    let job = Arc::new(Job { id, canceled: AtomicBool::new(false), answer: Mutex::new(Answer { stage: "waiting", ..Answer::default() }) });
    let mut current = CURRENT.lock().map_err(|_| "Cell is not available.".to_string())?;
    if let Some(old) = current.replace(job.clone()) {
        old.canceled.store(true, Ordering::Relaxed);
    }
    drop(current);
    std::thread::spawn(move || {
        let result = ask(&question, own, &settings, &job);
        job.set(|answer| match result {
            Ok(()) => answer.stage = "done",
            Err(error) => { answer.stage = "error"; answer.error = Some(error); }
        });
    });
    Ok(())
}

/// Gets the model ready, asks it, and asks once more without actions when it cannot use them.
fn ask(question: &Question, own: Option<engine::Setup>, settings: &Value, job: &Arc<Job>) -> Result<(), String> {
    let _in_use = engine::InUse::new();
    let (cloud, waiting) = (cloud::is_cloud(&question.server), job.clone());
    let stopped = move || waiting.canceled.load(Ordering::Relaxed);
    let (url, headers) = if let Some(setup) = own {
        job.set(|answer| answer.stage = "starting");
        let address = engine::ready(setup, stopped)?;
        (format!("{}/v1/chat/completions", address.url), vec![("Authorization", format!("Bearer {}", address.key))])
    } else if cloud {
        cloud::target(&question.server, settings["cellUrl"].as_str().unwrap_or(""), if question.server == "anthropic" { "messages" } else { "chat/completions" })?
    } else {
        if question.server == "ollama" {
            job.set(|answer| answer.stage = "starting");
            engine::ollama(settings["cellContext"].as_u64().unwrap_or(16384).clamp(2048, 262_144), stopped)?;
        }
        (format!("{}/chat/completions", address(&question.server, question.port)?), Vec::new())
    };
    if job.canceled.load(Ordering::Relaxed) {
        return Ok(());
    }
    job.set(|answer| answer.stage = "waiting");
    let agent = if cloud { cloud::agent() } else { agent() };
    let post = |actions: bool| {
        let mut request = agent.post(&url).content_type("application/json");
        for (name, value) in &headers {
            request = request.header(*name, value);
        }
        request.send(question.body(actions)).map_err(|error| match (error, cloud) {
            (ureq::Error::Timeout(_), false) => "The model server took too long to answer.".to_string(),
            (_, false) => "The model server did not answer. Check that it is still running.".to_string(),
            (_, true) => format!("{} did not answer. Check the internet connection.", cloud::name(&question.server)),
        })
    };
    let refused = |answer: &mut ureq::http::Response<ureq::Body>| {
        let mut body = Vec::new();
        let _ = answer.body_mut().as_reader().take(64 * 1024).read_to_end(&mut body);
        serde_json::from_slice(&body).ok().and_then(|body| refusal(&body))
    };
    let mut answer = post(question.actions)?;
    let mut words = if answer.status().is_success() { None } else { refused(&mut answer) };
    let no_tools = words.as_ref().is_some_and(|words| ["tool", "function", "template", "jinja"].iter().any(|word| words.to_ascii_lowercase().contains(word)));
    if question.actions && no_tools {
        answer = post(false)?;
        words = if answer.status().is_success() { None } else { refused(&mut answer) };
    }
    let status = answer.status();
    if !status.is_success() {
        if cloud {
            return Err(cloud::refused(&question.server, status.as_u16(), words));
        }
        let words = words.map_or_else(|| format!("The model server refused with code {}.", status.as_u16()), |words| format!("The model server said: {words}"));
        return Err(match engine::hint(&words) { Some(help) => format!("{words} {help}"), None => words });
    }
    read_answer(&mut answer.body_mut().as_reader(), job)
}

fn read_answer(reader: &mut impl Read, job: &Job) -> Result<(), String> {
    let (mut stream, mut buffer, mut finish) = (Stream::default(), [0u8; 8192], String::new());
    loop {
        // Leaving here drops the connection, which tells the server to stop writing.
        if job.canceled.load(Ordering::Relaxed) {
            return Ok(());
        }
        let read = reader.read(&mut buffer).map_err(|_| "The connection to the model server broke off.".to_string())?;
        if read == 0 {
            break;
        }
        for piece in stream.feed(&buffer[..read])? {
            match piece {
                Piece::Text(text) => job.set(|answer| { answer.stage = "answering"; answer.text.push_str(&text); }),
                Piece::Action(index, name, values) => job.set(|answer| {
                    if index < 8 {
                        let call = answer.calls.entry(index).or_default();
                        call.0.push_str(&name);
                        call.1.push_str(&values);
                    }
                }),
                Piece::Thinking => job.set(|answer| if answer.text.is_empty() { answer.stage = "thinking" }),
                Piece::End(reason) => finish = reason,
            }
        }
        if job.answer.lock().is_ok_and(|answer| answer.text.len() + answer.calls.values().map(|(name, values)| name.len() + values.len()).sum::<usize>() > MOST_ANSWER) {
            return Err("The answer was too long and was cut off.".to_string());
        }
    }
    let empty = job.answer.lock().is_ok_and(|answer| answer.text.trim().is_empty() && !answer.calls.values().any(|(name, values)| action(name, values).is_some()));
    match (stream.ended, empty, finish.as_str()) {
        (false, ..) => Err("The model server stopped before the answer was complete.".to_string()),
        (.., "refusal" | "content_filter") => Err("The model's provider declined to answer this.".to_string()),
        (_, true, "length") => Err("The model used all its room thinking and gave no answer. Try another model.".to_string()),
        (_, true, _) => Err("The model gave an empty answer. Ask again or try another model.".to_string()),
        (_, false, "length") => Err("The answer reached the length limit.".to_string()),
        _ => Ok(()),
    }
}

/// What has arrived so far for this question.
pub fn progress(id: &str) -> Value {
    let job = CURRENT.lock().ok().and_then(|current| current.clone()).filter(|job| job.id == id);
    let Some(job) = job else { return json!({"stage": "gone", "text": "", "error": null, "actions": []}) };
    let answer = job.answer.lock().unwrap_or_else(|answer| answer.into_inner());
    let actions: Vec<Value> = if answer.stage == "done" { answer.calls.values().filter_map(|(name, values)| action(name, values)).take(3).collect() } else { Vec::new() };
    json!({"stage": answer.stage, "text": answer.text, "error": answer.error, "actions": actions})
}

/// Lets go of the question at once. A worker that is still waiting for the server ends when it hears from it.
pub fn cancel() {
    if let Some(job) = CURRENT.lock().ok().and_then(|mut current| current.take()) {
        job.canceled.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::time::Instant;

    // The current question is shared, so tests that use it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn hello() -> Value {
        json!([{"role": "user", "content": "hi"}])
    }
    fn send(id: String, server: &str, port: u16, model: &str, messages: Value) -> Result<(), String> {
        super::send(id, Question { server: server.into(), port, model: model.into(), messages, actions: true }, json!({}), Path::new(""))
    }
    /// The whole request. Closing a connection with unread text in it would cut off the answer.
    fn read_all(peer: &mut std::net::TcpStream) -> String {
        let (mut asked, mut buffer) = (Vec::new(), [0u8; 65536]);
        loop {
            let read = peer.read(&mut buffer).unwrap();
            asked.extend(&buffer[..read]);
            let text = String::from_utf8_lossy(&asked).into_owned();
            let size = text.to_ascii_lowercase().split_once("content-length: ").and_then(|(_, rest)| rest.split("\r\n").next().unwrap().parse::<usize>().ok());
            if read == 0 || text.split_once("\r\n\r\n").is_some_and(|(_, body)| Some(body.len()) >= size) {
                return text;
            }
        }
    }
    /// A server that takes one request, waits, and sends the given answer.
    fn server(wait: Duration, answer: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            read_all(&mut peer);
            std::thread::sleep(wait);
            let _ = peer.write_all(answer.as_bytes());
        });
        port
    }
    fn settled(id: &str) -> Value {
        let start = Instant::now();
        loop {
            let now = progress(id);
            if matches!(now["stage"].as_str(), Some("done" | "error" | "gone")) || start.elapsed() > Duration::from_secs(10) {
                return now;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn only_this_computer_is_ever_asked() {
        assert_eq!(address("ollama", 0).unwrap(), "http://127.0.0.1:11434/v1");
        assert_eq!(address("other", 5001).unwrap(), "http://127.0.0.1:5001/v1");
        for (server, port) in [("other", 80), ("other", 0), ("http://10.0.0.5", 5001), ("127.0.0.1@example.com", 5001), ("", 5001)] {
            assert!(address(server, port).is_err(), "{server} {port}");
        }
    }

    #[test]
    fn a_stream_split_anywhere_gives_the_same_answer() {
        let sent = "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"hm\"}}]}\r\n\r\n: note\ndata: {\"choices\":[{\"delta\":{\"content\":\"56 °C\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\" ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{}}\n\ndata: [DONE]\n\n".as_bytes();
        let whole = [Piece::Thinking, Piece::Text("56 °C".into()), Piece::Text(" ok".into()), Piece::End("stop".into())];
        for size in 1..sent.len() {
            let mut stream = Stream::default();
            let pieces: Vec<Piece> = sent.chunks(size).flat_map(|chunk| stream.feed(chunk).unwrap()).collect();
            assert_eq!(pieces, whole, "chunks of {size}");
            assert!(stream.ended);
        }
        assert!(Stream::default().feed(b"data: {broken\n").is_err());
        assert_eq!(Stream::default().feed(b"data: {\"error\":{\"message\":\"no memory\"}}\n"), Err("The model server said: no memory".into()));
        assert!(Stream::default().feed(&vec![b'x'; MOST_LINE + 1]).is_err());
    }

    #[test]
    fn the_model_list_leaves_paths_behind() {
        let list = models(&json!({"data": [
            {"id": "small", "status": {"value": "loaded", "args": ["C:/private/small.gguf"]}, "context_length": 8192,
             "memory": {"max": {"devices": [{"kind": "device", "model": 10, "context": 5, "compute": 1}, {"kind": "host", "model": 99}]}}},
            {"id": ""}, {"object": "model"}, {"id": "plain"}]}));
        assert_eq!(list, [json!({"name": "small", "loaded": true, "memoryBytes": 16, "context": 8192}), json!({"name": "plain", "loaded": null, "memoryBytes": null, "context": null})]);
        assert!(!json!(list).to_string().contains("private"));
    }

    #[test]
    fn an_answer_arrives_and_a_refusal_is_told_in_the_servers_words() {
        let _turn = TURN.lock().unwrap_or_else(|turn| turn.into_inner());
        let ok = server(Duration::ZERO, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"Fine\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n");
        send("a".into(), "other", ok, "m", hello()).unwrap();
        assert_eq!(settled("a"), json!({"stage": "done", "text": "Fine", "error": null, "actions": []}));
        let no = server(Duration::ZERO, "HTTP/1.1 400 Bad Request\r\nContent-Length: 40\r\nConnection: close\r\n\r\n{\"error\":{\"message\":\"context too long\"}}");
        send("b".into(), "other", no, "m", hello()).unwrap();
        assert_eq!(settled("b")["error"], json!("The model server said: context too long"));
        let cut = server(Duration::ZERO, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"Fi\"}}]}\n\n");
        send("c".into(), "other", cut, "m", hello()).unwrap();
        let cut = settled("c");
        assert_eq!((&cut["stage"], &cut["text"]), (&json!("error"), &json!("Fi")));
    }

    /// A server that answers each request in turn and gives back what it was asked.
    fn turns(answers: Vec<&'static str>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        (port, std::thread::spawn(move || answers.into_iter().map(|answer| {
            let (mut peer, _) = listener.accept().unwrap();
            let text = read_all(&mut peer);
            let _ = peer.write_all(answer.as_bytes());
            text
        }).collect()))
    }

    #[test]
    fn a_proposed_action_is_checked_and_needs_no_text() {
        let _turn = TURN.lock().unwrap_or_else(|turn| turn.into_inner());
        let (port, asked) = turns(vec!["HTTP/1.1 200 OK\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"ssid_action\",\"arguments\":\"{\\\"kind\\\":\\\"open_\"}}]}}]}\n\ndata: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"drive\\\",\\\"drive\\\":2}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n\n"]);
        send("act".into(), "other", port, "m", hello()).unwrap();
        assert_eq!(settled("act"), json!({"stage": "done", "text": "", "error": null, "actions": [{"kind": "open_drive", "drive": 2}]}));
        assert!(asked.join().unwrap()[0].contains("ssid_action"));
        for (name, values) in [("ssid_action", r#"{"kind":"erase_drive","drive":1}"#), ("ssid_action", r#"{"kind":"open_drive"}"#), ("ssid_action", r#"{"kind":"open_area","drive":1,"area":"https://x"}"#), ("run", r#"{"kind":"check_all"}"#), ("ssid_action", r#"{"kind":"check_all""#)] {
            assert_eq!(action(name, values), None, "{values}");
        }
        assert_eq!(action("ssid_action", r#"{"kind":"check_all","path":"C:/"}"#), Some(json!({"kind": "check_all"})));
    }

    #[test]
    fn a_model_without_actions_is_asked_again_without_them() {
        let _turn = TURN.lock().unwrap_or_else(|turn| turn.into_inner());
        let (port, asked) = turns(vec!["HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n{\"error\":\"m does not support tools\"}", "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"Hi\"},\"finish_reason\":\"stop\"}]}\n\n"]);
        send("again".into(), "other", port, "m", hello()).unwrap();
        assert_eq!(settled("again")["text"], json!("Hi"));
        let asked = asked.join().unwrap();
        assert!(asked[0].contains("ssid_action") && !asked[1].contains("ssid_action"));
    }

    #[test]
    fn anthropic_streams_are_read_and_other_providers_get_no_local_settings() {
        let job = Job { id: "x".into(), canceled: AtomicBool::new(false), answer: Mutex::new(Answer::default()) };
        let stream = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{}}\n\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\"}}\n\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Fine\"}}\n\ndata: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"name\":\"ssid_action\",\"input\":{}}}\n\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"kind\\\":\\\"check_all\\\"}\"}}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n";
        read_answer(&mut stream.as_bytes(), &job).unwrap();
        let answer = job.answer.lock().unwrap();
        assert_eq!((answer.text.as_str(), action(&answer.calls[&2].0, &answer.calls[&2].1)), ("Fine", Some(json!({"kind": "check_all"}))));
        drop(answer);
        let refused = "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"refusal\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n";
        assert!(read_answer(&mut refused.as_bytes(), &job).unwrap_err().contains("declined"));
        assert!(read_answer(&mut "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n".as_bytes(), &job).unwrap_err().contains("Overloaded"));
        for server in ["openai", "xai", "gemini", "custom", "anthropic"] {
            let body = Question { server: server.into(), port: 0, model: "m".into(), messages: hello(), actions: true }.body(true);
            assert!(!body.contains("chat_template_kwargs") && !body.contains("temperature") && !body.contains("reasoning_effort"), "{server}");
        }
    }

    /// Asks each real provider with a made-up key: this shows that the connection and the error text work.
    #[test]
    #[ignore = "needs the internet"]
    fn a_wrong_key_is_told_plainly() {
        for (provider, base) in [("openai", "https://api.openai.com/v1"), ("xai", "https://api.x.ai/v1"), ("gemini", "https://generativelanguage.googleapis.com/v1beta/openai"), ("anthropic", "https://api.anthropic.com/v1")] {
            let anthropic = provider == "anthropic";
            let request = cloud::agent().post(format!("{base}/{}", if anthropic { "messages" } else { "chat/completions" })).content_type("application/json");
            let request = if anthropic { request.header("x-api-key", "not-a-key").header("anthropic-version", "2026-10-21") } else { request.header("Authorization", "Bearer not-a-key") };
            let mut answer = request.send(Question { server: provider.into(), port: 0, model: "m".into(), messages: hello(), actions: true }.body(true)).unwrap();
            let body: Value = serde_json::from_str(&answer.body_mut().read_to_string().unwrap()).unwrap();
            println!("{provider} {}: {}", answer.status(), cloud::refused(provider, answer.status().as_u16(), refusal(&body)));
            assert!(answer.status().is_client_error() && refusal(&body).is_some());
        }
    }

    #[test]
    fn cancel_does_not_wait_for_a_silent_server() {
        let _turn = TURN.lock().unwrap_or_else(|turn| turn.into_inner());
        let slow = server(Duration::from_secs(3), "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        send("slow".into(), "other", slow, "m", hello()).unwrap();
        assert_eq!(progress("slow")["stage"], json!("waiting"));
        let start = Instant::now();
        cancel();
        assert_eq!(progress("slow")["stage"], json!("gone"));
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn odd_questions_are_refused() {
        for messages in [json!([]), json!("hi"), json!([{"role": "tool", "content": "x"}]), json!([{"role": "user", "content": 5}]), json!([{"role": "user", "content": "x".repeat(MOST_QUESTION + 1)}])] {
            assert!(send("x".into(), "other", 5001, "m", messages).is_err());
        }
        assert!(send("x".into(), "other", 5001, "", hello()).is_err());
    }
}
