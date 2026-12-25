//! Models that run on a provider's computers. They are asked only when the person picked one,
//! and they get the same text a local model gets.
use crate::cell::Piece;
use crate::keys;
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;
use ureq::http::Uri;

/// Id, name and API address. "custom" is any server that speaks the OpenAI format, at an address the person typed.
const PROVIDERS: [(&str, &str, &str); 5] = [
    ("openai", "OpenAI", "https://api.openai.com/v1"), ("anthropic", "Anthropic", "https://api.anthropic.com/v1"), ("xai", "xAI", "https://api.x.ai/v1"),
    ("gemini", "Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai"), ("custom", "The server", ""),
];
const MOST_LIST: u64 = 8 * 1024 * 1024;

pub fn is_cloud(provider: &str) -> bool {
    PROVIDERS.iter().any(|(id, ..)| *id == provider)
}

pub fn name(provider: &str) -> &'static str {
    PROVIDERS.iter().find(|(id, ..)| *id == provider).map_or("The server", |(_, name, _)| name)
}

/// The address the person typed, without a trailing slash or the name of one call.
fn custom_base(url: &str, has_key: bool) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix("/chat/completions").unwrap_or(url);
    let parsed: Uri = url.parse().map_err(|_| "Type the server's address, such as https://example.com/v1.".to_string())?;
    let host = parsed.host().unwrap_or("");
    let here = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    match parsed.scheme_str() {
        _ if host.is_empty() || url.contains(['@', '?', '#']) => Err("Type the server's address, such as https://example.com/v1.".to_string()),
        Some("https") => Ok(url.to_string()),
        Some("http") if here || !has_key => Ok(url.to_string()),
        Some("http") => Err("This address starts with http, so the key would be readable on the way. Use https.".to_string()),
        _ => Err("The address must start with https.".to_string()),
    }
}

/// The part of a typed address that says which server it is.
pub fn origin(url: &str) -> Result<String, String> {
    let parsed: Uri = custom_base(url, false)?.parse().map_err(|_| "Type the server's address first.".to_string())?;
    Ok(format!("{}://{}", parsed.scheme_str().unwrap_or(""), parsed.authority().map_or("", |place| place.as_str())).to_ascii_lowercase())
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        // A redirect could carry the text to another address, so none is followed.
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(300)))
        .timeout_per_read(Some(Duration::from_secs(300)))
        .build()
        .into()
}

/// The address and the headers for one call to a provider.
pub fn target(provider: &str, custom: &str, call: &str) -> Result<(String, Vec<(&'static str, String)>), String> {
    with_key(provider, custom, call, keys::get(provider, custom))
}

fn with_key(provider: &str, custom: &str, call: &str, key: Option<String>) -> Result<(String, Vec<(&'static str, String)>), String> {
    let (_, name, base) = PROVIDERS.iter().find(|(id, ..)| *id == provider).ok_or("Choose a model in Settings.")?;
    let base = if provider == "custom" { custom_base(custom, key.is_some())? } else { base.to_string() };
    let headers = match (provider, key) {
        ("anthropic", Some(key)) => vec![("x-api-key", key), ("anthropic-version", "2026-10-21".to_string())],
        (_, Some(key)) => vec![("Authorization", format!("Bearer {key}"))],
        ("custom", None) => Vec::new(),
        _ => return Err(format!("{name} needs a key. Add it in Settings.")),
    };
    Ok((format!("{base}/{call}"), headers))
}

/// The names of the models this key may use.
pub fn models(provider: &str, custom: &str) -> Result<Value, String> {
    let (url, headers) = target(provider, custom, if provider == "anthropic" { "models?limit=1000" } else { "models" })?;
    let mut request = agent().get(url);
    for (name, value) in &headers {
        request = request.header(*name, value);
    }
    let mut answer = request.config().timeout_global(Some(Duration::from_secs(30))).build().call().map_err(|_| format!("{} did not answer. Check the internet connection.", name(provider)))?;
    let mut body = Vec::new();
    answer.body_mut().as_reader().take(MOST_LIST).read_to_end(&mut body).map_err(|_| format!("{} did not answer. Check the internet connection.", name(provider)))?;
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if !answer.status().is_success() {
        return Err(refused(provider, answer.status().as_u16(), crate::cell::refusal(&body)));
    }
    let mut names: Vec<String> = body["data"].as_array().into_iter().flatten().filter_map(|model| model["id"].as_str())
        .map(|name| name.trim_start_matches("models/").chars().filter(|letter| !letter.is_control()).take(300).collect()).collect();
    names.sort();
    names.dedup();
    Ok(json!(names))
}

pub fn refused(provider: &str, code: u16, words: Option<String>) -> String {
    let about_key = words.as_ref().is_some_and(|words| words.to_ascii_lowercase().contains("api key"));
    let words = words.map(|words| format!(" It said: {words}")).unwrap_or_default();
    match code {
        400 if about_key => format!("{} did not accept the key.{words}", name(provider)),
        401 | 403 => format!("{} did not accept the key.{words}", name(provider)),
        402 | 429 => format!("{} has no more room for this key now: a limit or the balance was reached.{words}", name(provider)),
        404 => format!("{} does not know this model or address.{words}", name(provider)),
        _ => format!("{} refused with code {code}.{words}", name(provider)),
    }
}

/// The question in Anthropic's own format: the rules stand apart, and the first message is the person's.
pub fn anthropic_body(model: &str, messages: &Value, tools: Option<Value>) -> Value {
    let (mut rules, mut list): (Vec<&str>, Vec<Value>) = (Vec::new(), Vec::new());
    for message in messages.as_array().into_iter().flatten() {
        let (role, text) = (message["role"].as_str().unwrap_or(""), message["content"].as_str().unwrap_or(""));
        match (role, list.last_mut()) {
            ("system", _) => rules.push(text),
            ("assistant", None) => {}
            (_, Some(last)) if last["role"] == role => last["content"] = json!(format!("{}\n\n{text}", last["content"].as_str().unwrap_or(""))),
            _ => list.push(json!({"role": role, "content": text})),
        }
    }
    let mut body = json!({"model": model, "max_tokens": 16000, "stream": true, "system": rules.join("\n\n"), "messages": list});
    if let Some(tool) = tools {
        body["tools"] = json!([{"name": tool["name"], "description": tool["description"], "input_schema": tool["parameters"]}]);
    }
    body
}

/// One event of Anthropic's stream. The second value says that the answer is complete.
pub fn anthropic_piece(kind: &str, event: &Value) -> (Option<Piece>, bool) {
    let index = event["index"].as_u64().unwrap_or(0);
    let piece = match (kind, event["delta"]["type"].as_str()) {
        ("content_block_start", _) if event["content_block"]["type"] == "tool_use" => Some(Piece::Action(index, event["content_block"]["name"].as_str().unwrap_or("").to_string(), String::new())),
        ("content_block_start", _) if event["content_block"]["type"] == "thinking" => Some(Piece::Thinking),
        ("content_block_delta", Some("text_delta")) => event["delta"]["text"].as_str().filter(|text| !text.is_empty()).map(|text| Piece::Text(text.to_string())),
        ("content_block_delta", Some("thinking_delta")) => Some(Piece::Thinking),
        ("content_block_delta", Some("input_json_delta")) => event["delta"]["partial_json"].as_str().map(|text| Piece::Action(index, String::new(), text.to_string())),
        ("message_delta", _) => event["delta"]["stop_reason"].as_str().map(|reason| Piece::End(if reason == "max_tokens" { "length" } else { reason }.to_string())),
        _ => None,
    };
    (piece, kind == "message_stop")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_provider_gets_its_own_address_and_key_header() {
        let key = || Some("k".to_string());
        assert_eq!(with_key("openai", "", "chat/completions", key()).unwrap(), ("https://api.openai.com/v1/chat/completions".into(), vec![("Authorization", "Bearer k".into())]));
        let (url, headers) = with_key("anthropic", "", "messages", key()).unwrap();
        assert_eq!((url.as_str(), headers[0].0), ("https://api.anthropic.com/v1/messages", "x-api-key"));
        assert!(with_key("openai", "", "models", None).unwrap_err().contains("needs a key"));
        assert!(with_key("llama_cpp", "", "models", key()).is_err());
    }

    #[test]
    fn a_key_never_travels_readable() {
        assert_eq!(custom_base(" https://example.com/v1/ ", true).unwrap(), "https://example.com/v1");
        assert_eq!(custom_base("https://example.com/v1/chat/completions", true).unwrap(), "https://example.com/v1");
        assert!(custom_base("http://example.com/v1", true).is_err());
        assert!(custom_base("http://127.0.0.1:5000/v1", true).is_ok() && custom_base("http://192.168.1.5:5000/v1", false).is_ok());
        for url in ["", "example.com", "ftp://example.com", "https://user:pw@example.com", "https://example.com/?k=1", "https://"] {
            assert!(custom_base(url, false).is_err(), "{url}");
        }
    }

    #[test]
    fn anthropic_gets_rules_apart_and_the_person_first() {
        let messages = json!([{"role": "system", "content": "rules"}, {"role": "assistant", "content": "old"}, {"role": "user", "content": "a"}, {"role": "user", "content": "b"}, {"role": "assistant", "content": "c"}, {"role": "user", "content": "d"}]);
        let body = anthropic_body("m", &messages, Some(json!({"name": "t", "description": "d", "parameters": {"type": "object"}})));
        assert_eq!((&body["system"], body["messages"].as_array().unwrap().len()), (&json!("rules"), 3));
        assert_eq!(body["messages"][0], json!({"role": "user", "content": "a\n\nb"}));
        assert_eq!(body["tools"][0]["input_schema"], json!({"type": "object"}));
        assert!(body.get("temperature").is_none());
    }
}
