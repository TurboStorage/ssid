//! Keys for cloud models. They are kept by Windows Credential Manager, or the keyring on Linux, and never
//! written to a file of SSID's or handed back to the page.
use keyring::Entry;
use serde_json::{json, Value};

const FAILED: &str = "The key could not be saved on this computer.";

/// The key for a server the person typed belongs to that address. Another address does not get it.
fn entry(provider: &str, custom: &str) -> Result<Entry, String> {
    let name = match provider {
        "custom" => format!("cell:custom:{}", crate::cloud::origin(custom)?),
        _ if crate::cloud::is_cloud(provider) => format!("cell:{provider}"),
        _ => return Err("This provider has no key.".to_string()),
    };
    Entry::new("SSID", &name).map_err(|_| FAILED.to_string())
}

fn stored(provider: &str, custom: &str) -> Option<String> {
    let key = entry(provider, custom).ok()?.get_password().ok()?.trim().to_string();
    (!key.is_empty()).then_some(key)
}

fn variable(provider: &str) -> Option<&'static str> {
    match provider {
        "openai" => Some("OPENAI_API_KEY"),
        "anthropic" => Some("ANTHROPIC_API_KEY"),
        "xai" => Some("XAI_API_KEY"),
        "gemini" => Some("GEMINI_API_KEY"),
        _ => None,
    }
}

fn from_variable(provider: &str) -> Option<String> {
    std::env::var(variable(provider)?).ok().map(|key| key.trim().to_string()).filter(|key| !key.is_empty())
}

/// The saved key, else the one other tools use from the environment.
pub fn get(provider: &str, custom: &str) -> Option<String> {
    stored(provider, custom).or_else(|| from_variable(provider))
}

/// Where the key comes from. The key itself stays here.
pub fn status(provider: &str, custom: &str) -> Value {
    json!({"stored": stored(provider, custom).is_some(), "variable": from_variable(provider).and(variable(provider))})
}

/// An empty key deletes the saved one.
pub fn set(provider: &str, custom: &str, key: &str) -> Result<(), String> {
    let (entry, key) = (entry(provider, custom)?, key.trim());
    if key.is_empty() {
        return match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("The key could not be deleted.".to_string()),
        };
    }
    if key.len() > 1024 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err("This does not look like a key. Copy it again.".to_string());
    }
    entry.set_password(key).map_err(|_| FAILED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_cloud_providers_have_keys_and_bad_keys_are_refused() {
        assert!(set("llama_cpp", "", "abc").is_err() && set("custom", "", "abc").is_err());
        for key in ["two words", "line\nbreak", &"x".repeat(1025)] {
            assert!(set("custom", "https://example.com", key).is_err());
        }
        assert!(!status("llama_cpp", "")["stored"].as_bool().unwrap());
    }

    /// Saves and deletes a made-up key under an address that cannot exist. A Linux build machine has no keyring to do this with.
    #[cfg(windows)]
    #[test]
    fn a_key_stays_with_its_address() {
        let (here, there) = (format!("https://ssid-test-{}.invalid/v1", std::process::id()), "https://other.invalid/v1");
        set("custom", &here, "made-up").unwrap();
        assert_eq!(get("custom", &here.replace("/v1", "/v2")).as_deref(), Some("made-up"));
        assert_eq!(get("custom", there), None);
        assert_eq!(get("custom", &here.replace("https", "http")), None);
        set("custom", &here, "").unwrap();
        assert_eq!(get("custom", &here), None);
        assert!(set("custom", &here, "").is_ok());
    }
}
