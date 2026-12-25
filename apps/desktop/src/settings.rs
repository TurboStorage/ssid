//! Settings and saved chats, kept as JSON in the app's own data folder.
//! The normal and the administrator window have separate browser storage, so both read these files instead.
use crate::folder;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

const SETTINGS: &str = "settings.json";
const CHATS: &str = "chats.json";
const MOST_SETTINGS: usize = 256 * 1024;
const MOST_CHATS: usize = 4 * 1024 * 1024;
static WRITING: Mutex<()> = Mutex::new(());

/// The file's JSON, or None when it is missing, damaged, too large or not a plain file.
fn read(dir: &Path, name: &str, most: usize) -> Option<Value> {
    let path = dir.join(name);
    let info = std::fs::symlink_metadata(&path).ok()?;
    if !info.is_file() || info.len() > most as u64 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Writes beside the file and then swaps it in, so an interrupted save keeps the old one.
fn write(dir: &Path, name: &str, value: &Value, most: usize) -> Result<(), String> {
    let failed = |_| "The file could not be saved.".to_string();
    let bytes = serde_json::to_vec_pretty(value).map_err(|_| "The file could not be saved.".to_string())?;
    if bytes.len() > most {
        return Err("There is too much to save.".to_string());
    }
    let held = folder::hold(dir)?;
    let staged_name = format!(".{name}.{}.new", std::process::id());
    let staged = held.path().join(&staged_name);
    let _ = std::fs::remove_file(&staged);
    let result = held.create(&staged_name).and_then(|mut file| {
        file.write_all(&bytes)?;
        file.sync_all()
    }).and_then(|_| std::fs::rename(&staged, held.path().join(name)));
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    result.map_err(failed)
}

pub fn load(dir: &Path) -> Value {
    read(dir, SETTINGS, MOST_SETTINGS).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

/// Changes only the given settings, so two open windows do not undo each other. A null removes one.
pub fn change(dir: &Path, changes: &Map<String, Value>) -> Result<Value, String> {
    let _guard = WRITING.lock().map_err(|_| "The file could not be saved.".to_string())?;
    let mut all = load(dir);
    if let Some(settings) = all.as_object_mut() {
        for (key, value) in changes {
            if value.is_null() { settings.remove(key); } else { settings.insert(key.clone(), value.clone()); }
        }
    }
    write(dir, SETTINGS, &all, MOST_SETTINGS)?;
    Ok(all)
}

pub fn chats(dir: &Path) -> Value {
    read(dir, CHATS, MOST_CHATS).filter(Value::is_array).unwrap_or_else(|| json!([]))
}

pub fn save_chats(dir: &Path, chats: &Value) -> Result<(), String> {
    let _guard = WRITING.lock().map_err(|_| "The file could not be saved.".to_string())?;
    match chats.as_array() {
        None => Err("The chats could not be saved.".to_string()),
        Some(list) if list.is_empty() => match std::fs::remove_file(folder::hold(dir)?.path().join(CHATS)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err("The chats could not be deleted.".to_string()),
            _ => Ok(()),
        },
        Some(_) => write(dir, CHATS, chats, MOST_CHATS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        crate::folder::tests::scratch(&format!("settings-{name}"))
    }
    fn set(dir: &Path, value: Value) -> Result<Value, String> {
        change(dir, value.as_object().unwrap())
    }

    #[test]
    fn changes_merge_and_a_null_removes() {
        let dir = folder("merge");
        assert_eq!(load(&dir), json!({}));
        set(&dir, json!({"theme": "dark", "cellModel": "a"})).unwrap();
        assert_eq!(set(&dir, json!({"theme": "light", "cellModel": null})), Ok(json!({"theme": "light"})));
        assert_eq!(load(&dir), json!({"theme": "light"}));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_file_gives_defaults_and_can_be_saved_over() {
        let dir = folder("damaged");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(SETTINGS), b"{\"theme\": ").unwrap();
        assert_eq!(load(&dir), json!({}));
        std::fs::write(dir.join(SETTINGS), b"[1]").unwrap();
        assert_eq!(load(&dir), json!({}));
        assert_eq!(set(&dir, json!({"theme": "dark"})), Ok(json!({"theme": "dark"})));
        assert!(set(&dir, json!({"shapes": "x".repeat(MOST_SETTINGS)})).is_err());
        assert_eq!(load(&dir), json!({"theme": "dark"}));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn chats_are_saved_and_deleted() {
        let dir = folder("chats");
        assert_eq!(chats(&dir), json!([]));
        save_chats(&dir, &json!([])).unwrap();
        save_chats(&dir, &json!([{"title": "one"}])).unwrap();
        assert_eq!(chats(&dir), json!([{"title": "one"}]));
        assert!(save_chats(&dir, &json!({})).is_err());
        save_chats(&dir, &json!([])).unwrap();
        assert!(!dir.join(CHATS).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
