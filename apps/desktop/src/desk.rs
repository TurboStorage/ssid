//! What SSID's window and Cell's own window hand each other. It stays in memory only.
use serde_json::Value;
use std::sync::Mutex;

pub const WINDOW: &str = "cell";
const MOST: usize = 4 * 1024 * 1024;

struct Desk {
    view: Value,
    chat: Value,
    steps: Vec<Value>,
}

static DESK: Mutex<Desk> = Mutex::new(Desk { view: Value::Null, chat: Value::Null, steps: Vec::new() });

pub fn put(name: &str, value: Value) -> Result<(), String> {
    if value.to_string().len() > MOST {
        return Err("There is too much to hand over.".to_string());
    }
    let mut desk = DESK.lock().map_err(|_| "The windows cannot talk to each other.".to_string())?;
    match name {
        "view" => desk.view = value,
        "chat" => desk.chat = value,
        "step" if desk.steps.len() < 16 => desk.steps.push(value),
        _ => return Err("The windows cannot talk to each other.".to_string()),
    }
    Ok(())
}

/// The view can be read again and again. A chat and a step are handed over once.
pub fn take(name: &str) -> Value {
    let Ok(mut desk) = DESK.lock() else { return Value::Null };
    match name {
        "view" => desk.view.clone(),
        "chat" => desk.chat.take(),
        "steps" => Value::Array(std::mem::take(&mut desk.steps)),
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_step_is_handed_over_once_and_the_view_stays() {
        put("view", json!({"name": "a"})).unwrap();
        put("step", json!(1)).unwrap();
        put("step", json!(2)).unwrap();
        put("chat", json!("c")).unwrap();
        assert_eq!((take("steps"), take("steps")), (json!([1, 2]), json!([])));
        assert_eq!((take("chat"), take("chat")), (json!("c"), Value::Null));
        assert_eq!((take("view"), take("view")), (json!({"name": "a"}), json!({"name": "a"})));
        assert!(put("other", json!(1)).is_err());
    }
}
