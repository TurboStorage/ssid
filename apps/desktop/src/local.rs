//! Finds model files and model programs on this computer. It only lists names and sizes:
//! no model is opened and nothing is started.
use crate::folder::is_link;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MOST_ENTRIES: usize = 8192;
const MOST_DEPTH: usize = 5;
const PROGRAM: &str = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The folders people and other model apps keep models in. The chosen folder and SSID's own come first.
pub fn places(data: &Path, chosen: &str) -> Vec<PathBuf> {
    let mut list = vec![data.join("cell").join("models"), data.join("cell").join("bin")];
    if on_a_local_disk(Path::new(chosen)) {
        list.insert(0, PathBuf::from(chosen));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) {
        list.push(Path::new(&local).join("llama.cpp"));
    }
    if let Some(home) = home() {
        list.extend(["Models", "llama.cpp", ".lmstudio/models", ".cache/lm-studio/models", ".cache/huggingface/hub", ".cache/llama.cpp"].map(|part| home.join(part)));
    }
    list
}

/// Network folders are left out: looking there can hang, and an administrator window would sign in to them.
pub fn on_a_local_disk(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        path.is_absolute() && matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    path.is_absolute()
}

/// Part 1 of a model that is split over several files stands for all of them. The total is the "3" of "-00001-of-00003".
fn split(name: &str) -> Option<(&str, u32)> {
    let stem = name.get(..name.len().checked_sub(5)?)?;
    let (rest, total) = stem.rsplit_once("-of-")?;
    let (base, part) = rest.rsplit_once('-')?;
    (part.len() == 5 && total.len() == 5).then_some(())?;
    total.parse::<u32>().ok()?;
    Some((base, part.parse().ok()?))
}

/// Files that belong to another model and cannot chat alone.
fn is_helper(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("mmproj") || name.contains("projector") || name.contains("-lora") || ["dflash", "mtp-", "draft-"].iter().any(|start| name.starts_with(start))
}

pub fn is_model(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
    name.to_ascii_lowercase().ends_with(".gguf") && !is_helper(name) && split(name).is_none_or(|(_, part)| part == 1)
}

pub fn is_program(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.eq_ignore_ascii_case(PROGRAM))
}

#[derive(Default)]
struct Found {
    models: Vec<(PathBuf, u64)>,
    programs: Vec<(PathBuf, SystemTime)>,
}

fn scan(root: &Path, found: &mut Found) {
    // The Hugging Face cache is made of links from readable names to its files.
    let linked = root.ends_with("huggingface/hub");
    let (mut left, mut waiting) = (MOST_ENTRIES, vec![(root.to_path_buf(), 0)]);
    let (before, mut parts): (usize, Vec<(PathBuf, String, u64)>) = (found.models.len(), Vec::new());
    while let Some((dir, depth)) = waiting.pop() {
        if is_link(&dir) {
            continue;
        }
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if left == 0 {
                break;
            }
            left -= 1;
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            let Ok(info) = (if linked { std::fs::metadata(&path) } else { entry.metadata() }) else { continue };
            if info.is_dir() {
                if depth < MOST_DEPTH && !name.starts_with('.') {
                    waiting.push((path, depth + 1));
                }
            } else if is_model(&path) {
                found.models.push((path, info.len()));
            } else if is_program(&path) {
                found.programs.push((path, info.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
            } else if let Some((base, _)) = split(&name).filter(|_| name.to_ascii_lowercase().ends_with(".gguf")) {
                parts.push((dir.clone(), base.to_string(), info.len()));
            }
        }
    }
    for (dir, base, size) in parts {
        let first = found.models[before..].iter_mut().find(|(path, _)| path.parent() == Some(&dir) && path.file_name().and_then(|name| name.to_str()).and_then(split).is_some_and(|(name, _)| name == base));
        if let Some((_, total)) = first {
            *total += size;
        }
    }
}

/// The program SSID may start without being told which: the newest build it downloaded and checked itself,
/// else one the person has made a command of. Programs lying in model folders have to be picked.
pub fn known_program(data: &Path) -> Option<PathBuf> {
    let mut own = Found::default();
    scan(&data.join("cell").join("bin"), &mut own);
    own.programs.sort_by_key(|(_, made)| *made);
    own.programs.pop().map(|(path, _)| path).or_else(|| commands().next())
}

fn commands() -> impl Iterator<Item = PathBuf> {
    let dirs: Vec<PathBuf> = std::env::var_os("PATH").iter().flat_map(std::env::split_paths).collect();
    dirs.into_iter().filter(|dir| on_a_local_disk(dir)).map(|dir| dir.join(PROGRAM)).filter(|file| file.is_file())
}

/// Every model file and every llama-server program in these places. A build from a llama.cpp folder comes first, then the newest.
pub fn catalog(places: &[PathBuf]) -> Value {
    let mut found = Found::default();
    places.iter().for_each(|place| scan(place, &mut found));
    found.programs.extend(commands().map(|file| (file, SystemTime::UNIX_EPOCH)));
    found.models.sort_by_key(|(path, _)| path.file_name().map(|name| name.to_ascii_lowercase()));
    found.programs.sort_by_key(|(path, made)| std::cmp::Reverse((path.to_string_lossy().contains("llama"), path.to_string_lossy().contains("llama.cpp"), *made)));
    let mut seen = std::collections::HashSet::new();
    let models: Vec<Value> = found.models.iter().filter(|(path, _)| seen.insert(path.clone())).map(|(path, bytes)| json!({"path": path, "bytes": bytes})).collect();
    let programs: Vec<&PathBuf> = found.programs.iter().map(|(path, _)| path).filter(|path| seen.insert((*path).clone())).collect();
    json!({"models": models, "programs": programs})
}

/// Where model apps are installed. The first entry of each is the program's own name.
const APPS: [(&str, &str, &[&str]); 5] = if cfg!(windows) {
    [
        ("ollama", "Ollama", &["ollama.exe", "Programs/Ollama/ollama.exe", "Ollama/ollama.exe"]),
        ("lm_studio", "LM Studio", &["LM Studio.exe", "Programs/LM Studio/LM Studio.exe", "LM Studio/LM Studio.exe"]),
        ("jan", "Jan", &["jan.exe", "Programs/Jan/Jan.exe", "Jan/Jan.exe"]),
        ("vllm", "vLLM", &["vllm.exe"]),
        ("gpt4all", "GPT4All", &["gpt4all.exe", "Programs/GPT4All/GPT4All.exe", "Programs/GPT4All/bin/chat.exe"]),
    ]
} else {
    [
        ("ollama", "Ollama", &["ollama", ".local/bin/ollama", "bin/ollama"]),
        ("lm_studio", "LM Studio", &["lms", ".local/bin/lms", "Applications/LM Studio.AppImage"]),
        ("jan", "Jan", &["jan", ".local/bin/jan", "Applications/Jan.AppImage"]),
        ("vllm", "vLLM", &["vllm", ".local/bin/vllm"]),
        ("gpt4all", "GPT4All", &["gpt4all", ".local/bin/gpt4all", "Applications/GPT4All.AppImage"]),
    ]
};

fn installed(app: &str) -> Option<PathBuf> {
    let (_, _, files) = APPS.iter().find(|(id, ..)| *id == app)?;
    let roots: Vec<PathBuf> = if cfg!(windows) {
        ["LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect()
    } else {
        home().into_iter().collect()
    };
    let known = roots.iter().flat_map(|root| files[1..].iter().map(move |file| root.join(file)));
    let path: Vec<PathBuf> = std::env::var_os("PATH").iter().flat_map(std::env::split_paths).filter(|dir| on_a_local_disk(dir)).map(|dir| dir.join(files[0])).collect();
    known.chain(path).find(|file| file.is_file())
}

pub fn ollama_program() -> Option<PathBuf> {
    installed("ollama")
}

/// Apps that are installed while their server is off. Ollama's downloaded models are known even then.
pub fn stopped(running: &[&str]) -> Vec<Value> {
    APPS.iter().filter(|(id, ..)| !running.contains(id) && installed(id).is_some()).map(|(id, name, _)| {
        let models = if *id == "ollama" { ollama_models() } else { Vec::new() };
        json!({"id": id, "name": name, "stopped": true, "models": models})
    }).collect()
}

fn ollama_models() -> Vec<Value> {
    let own = std::env::var_os("OLLAMA_MODELS").map(PathBuf::from).or_else(|| Some(home()?.join(".ollama").join("models")));
    // Ollama's Linux installer starts it as a service with an account and a store of its own.
    let service = cfg!(target_os = "linux").then(|| PathBuf::from("/usr/share/ollama/.ollama/models"));
    own.into_iter().chain(service).filter(|root| on_a_local_disk(root)).map(|root| ollama_store(&root.join("manifests"))).find(|models| !models.is_empty()).unwrap_or_default()
}

/// Ollama names a model by the path of its manifest: host, owner, model and tag. The owner "library" is left out.
fn ollama_store(manifests: &Path) -> Vec<Value> {
    let (mut found, mut left, mut waiting) = (Vec::new(), 2048usize, vec![(manifests.to_path_buf(), 0)]);
    while let Some((dir, depth)) = waiting.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if left == 0 {
                return found;
            }
            left -= 1;
            let path = entry.path();
            if path.is_dir() {
                if depth < 6 { waiting.push((path, depth + 1)); }
                continue;
            }
            let parts: Vec<&str> = path.strip_prefix(manifests).ok().into_iter().flat_map(Path::components).filter_map(|part| part.as_os_str().to_str()).collect();
            let [host, owner @ .., model, tag] = parts.as_slice() else { continue };
            if entry.metadata().map_or(true, |info| info.len() > 64 * 1024) {
                continue;
            }
            let Some(layers) = std::fs::read(&path).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok()).and_then(|value| value["layers"].as_array().cloned()) else { continue };
            let owner = owner.join("/");
            let name = match (*host, owner.as_str()) {
                ("registry.ollama.ai", "library" | "") => format!("{model}:{tag}"),
                ("registry.ollama.ai", owner) => format!("{owner}/{model}:{tag}"),
                (host, "") => format!("{host}/{model}:{tag}"),
                (host, owner) => format!("{host}/{owner}/{model}:{tag}"),
            };
            found.push(json!({"name": name, "loaded": false, "memoryBytes": layers.iter().filter_map(|layer| layer["size"].as_u64()).sum::<u64>(), "context": null}));
        }
    }
    found.sort_by_key(|model| model["name"].as_str().unwrap_or("").to_string());
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::tests::scratch;

    fn put(path: PathBuf, size: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![b' '; size]).unwrap();
    }

    #[test]
    fn models_are_listed_once_and_helpers_are_not() {
        let base = scratch("catalog");
        for (name, size) in [("small.gguf", 10), ("deep/er/big-00001-of-00003.gguf", 5), ("deep/er/big-00002-of-00003.gguf", 6), ("deep/er/big-00003-of-00003.gguf", 7),
            ("mmproj-small.gguf", 1), ("mtp-small.gguf", 1), ("x-LoRA.gguf", 1), ("note.txt", 1)] {
            put(base.join(name), size);
        }
        put(base.join("llama.cpp").join(PROGRAM), 1);
        let found = catalog(&[base.clone(), base.clone(), base.join("missing")]);
        let names: Vec<(String, u64)> = found["models"].as_array().unwrap().iter().map(|model| (Path::new(model["path"].as_str().unwrap()).file_name().unwrap().to_string_lossy().into_owned(), model["bytes"].as_u64().unwrap())).collect();
        assert_eq!(names, [("big-00001-of-00003.gguf".to_string(), 18), ("small.gguf".to_string(), 10)]);
        assert!(found["programs"][0].as_str().unwrap().contains("llama.cpp"));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_program_in_a_model_folder_is_never_started_by_itself() {
        let base = scratch("known");
        put(base.join("cell/models").join(PROGRAM), 1);
        assert!(known_program(&base).is_none_or(|path| !path.starts_with(&base)));
        put(base.join("cell/bin/llama-b1").join(PROGRAM), 1);
        assert!(known_program(&base).unwrap().starts_with(base.join("cell/bin")));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn ollama_models_are_known_while_it_is_off() {
        let base = scratch("ollama");
        for name in ["registry.ollama.ai/library/qwen/8b", "registry.ollama.ai/someone/qwen/latest", "hf.co/owner/repo/Q4"] {
            let file = base.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, r#"{"layers":[{"size":1200},{"size":34}]}"#).unwrap();
        }
        let names: Vec<String> = ollama_store(&base).iter().map(|model| model["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["hf.co/owner/repo:Q4", "qwen:8b", "someone/qwen:latest"]);
        assert_eq!(ollama_store(&base)[0]["memoryBytes"], json!(1234));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn network_folders_are_not_searched() {
        assert!(!on_a_local_disk(Path::new(r"\\server\models")) && !on_a_local_disk(Path::new("models")) && !on_a_local_disk(Path::new("")));
        #[cfg(windows)]
        assert!(on_a_local_disk(Path::new(r"C:\models")));
    }
}
