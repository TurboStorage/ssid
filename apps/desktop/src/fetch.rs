//! Downloads a starter model or the llama.cpp program when the person asks for it. Every file is checked
//! against the size and checksum its publisher gives before it gets its final name.
use crate::folder::{self, Held};
use crate::local;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Source {
    name: String,
    url: String,
    size: u64,
    sha256: String,
}

fn starter(which: &str) -> Option<Source> {
    let (name, url, size, sha256) = match which {
        "small" => ("Qwen3-1.7B-Q4_K_M.gguf", "https://huggingface.co/ggml-org/Qwen3-1.7B-GGUF/resolve/daeb8e2d528a760970442092f6bf1e55c3b659eb/Qwen3-1.7B-Q4_K_M.gguf", 1_282_439_264, "d2387ca2dbfee2ffabce7120d3770dadca0b293052bc2f0e138fdc940d9bc7b5"),
        "large" => ("Qwen3-8B-Q4_K_M.gguf", "https://huggingface.co/Qwen/Qwen3-8B-GGUF/resolve/7c41481f57cb95916b40956ab2f0b139b296d974/Qwen3-8B-Q4_K_M.gguf", 5_027_783_488, "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785"),
        _ => return None,
    };
    Some(Source { name: name.to_string(), url: url.to_string(), size, sha256: sha256.to_string() })
}

fn agent(redirects: u32) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(redirects)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .into()
}

/// A model file's address on Hugging Face. The page's own address for the file works too.
fn file_address(url: &str) -> Result<(String, String), String> {
    let url = url.trim().split(['?', '#']).next().unwrap_or("").replacen("/blob/", "/resolve/", 1);
    let name = url.rsplit('/').next().unwrap_or("").to_string();
    let known = url.starts_with("https://huggingface.co/") && url.contains("/resolve/") && !url.contains("..");
    if !known || !local::is_model(Path::new(&name)) || name.starts_with('.') || !name.chars().all(|letter| letter.is_ascii_alphanumeric() || "._-+".contains(letter)) {
        return Err("Paste the address of one .gguf file on huggingface.co.".to_string());
    }
    if name.contains("-of-0") {
        return Err("This model is split over several files. Pick one that is a single file.".to_string());
    }
    Ok((url, name))
}

/// Hugging Face names a file's size and checksum in the answer that points to its storage.
fn from_address(url: &str) -> Result<Source, String> {
    let (url, name) = file_address(url)?;
    let answer = agent(0).head(&url).call().map_err(|_| OFFLINE.to_string())?;
    let header = |name: &str| answer.headers().get(name).and_then(|value| value.to_str().ok()).map(|value| value.trim_matches('"').to_string());
    if matches!(answer.status().as_u16(), 401 | 403) {
        return Err("Hugging Face asks for a sign-in for this model. Download it in the browser and pick its folder.".to_string());
    }
    match (header("x-linked-size").and_then(|size| size.parse().ok()), header("x-linked-etag")) {
        (Some(size), Some(sha256)) if sha256.len() == 64 => Ok(Source { name, url, size, sha256 }),
        _ => Err("Hugging Face has no such file, or gives no checksum for it.".to_string()),
    }
}

const OFFLINE: &str = "The download server did not answer. Check the internet connection.";
const PROJECT: &str = "https://github.com/ggml-org/llama.cpp/releases";

fn json_from(url: &str) -> Result<Value, String> {
    let mut answer = agent(5).get(url).header("Accept", "application/vnd.github+json").call().map_err(|_| OFFLINE.to_string())?;
    if matches!(answer.status().as_u16(), 403 | 429) {
        return Err("GitHub is not answering more questions from this network now. Try again in an hour.".to_string());
    }
    let mut body = Vec::new();
    answer.body_mut().as_reader().take(8 * 1024 * 1024).read_to_end(&mut body).map_err(|_| OFFLINE.to_string())?;
    serde_json::from_slice(&body).map_err(|_| "The list of llama.cpp versions could not be read.".to_string())
}

/// The build for this computer. Vulkan runs on every maker's graphics card and falls back to the processor.
fn build_in(release: &Value) -> Option<Source> {
    let wanted = if cfg!(windows) { "-bin-win-vulkan-x64.zip" } else { "-bin-ubuntu-vulkan-x64.tar.gz" };
    let asset = release["assets"].as_array()?.iter().find(|asset| asset["name"].as_str().is_some_and(|name| name.starts_with("llama-") && name.ends_with(wanted)))?;
    let (name, url) = (asset["name"].as_str()?, asset["browser_download_url"].as_str()?);
    let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    (url.starts_with(PROJECT) && sha256.len() == 64).then(|| Source { name: name.to_string(), url: url.to_string(), size: asset["size"].as_u64().unwrap_or(0), sha256: sha256.to_string() })
}

/// The project's latest version only names the build it was made from. Its files are with that build.
fn program_source() -> Result<Source, String> {
    let latest = json_from("https://api.github.com/repos/ggml-org/llama.cpp/releases/latest")?;
    if let Some(source) = build_in(&latest) {
        return Ok(source);
    }
    let missing = || "llama.cpp has no ready program for this computer.".to_string();
    let tag = latest["tag_name"].as_str().filter(|tag| safe_tag(tag)).ok_or_else(missing)?;
    let mut answer = agent(5).get(format!("{PROJECT}/download/{tag}/nightly-tag.txt")).call().map_err(|_| OFFLINE.to_string())?;
    let mut build = String::new();
    answer.body_mut().as_reader().take(64).read_to_string(&mut build).map_err(|_| missing())?;
    let build = Some(build.trim()).filter(|tag| answer.status().is_success() && safe_tag(tag)).ok_or_else(missing)?;
    build_in(&json_from(&format!("https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/{build}"))?).ok_or_else(missing)
}

fn safe_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() < 40 && !tag.starts_with('.') && tag.chars().all(|letter| letter.is_ascii_alphanumeric() || "._-".contains(letter))
}

struct Work {
    canceled: AtomicBool,
    now: Mutex<Value>,
}

impl Work {
    fn tell(&self, now: Value) {
        *self.now.lock().unwrap_or_else(|now| now.into_inner()) = now;
    }
}

static CURRENT: Mutex<Option<Arc<Work>>> = Mutex::new(None);
const RUNNING: [&str; 4] = ["finding", "checking", "loading", "unpacking"];

pub fn progress() -> Value {
    let work = CURRENT.lock().ok().and_then(|current| current.clone());
    work.map_or(Value::Null, |work| work.now.lock().unwrap_or_else(|now| now.into_inner()).clone())
}

pub fn cancel() {
    if let Some(work) = CURRENT.lock().ok().and_then(|current| current.clone()) {
        work.canceled.store(true, Ordering::Relaxed);
    }
}

/// Starts one download. The page asks `progress` how far it is.
pub fn start(data: PathBuf, which: String, url: String, with_program: bool) -> Result<(), String> {
    if !["small", "large", "url", "program"].contains(&which.as_str()) {
        return Err("Pick what to download.".to_string());
    }
    if which == "url" {
        file_address(&url)?;
    }
    let mut current = CURRENT.lock().map_err(|_| "Downloads are not available.".to_string())?;
    if current.as_ref().is_some_and(|work| work.now.lock().is_ok_and(|now| now["stage"].as_str().is_some_and(|stage| RUNNING.contains(&stage)))) {
        return Err("Another download is still running.".to_string());
    }
    let work = Arc::new(Work { canceled: AtomicBool::new(false), now: Mutex::new(json!({"stage": "finding", "what": "the download"})) });
    *current = Some(work.clone());
    drop(current);
    std::thread::spawn(move || {
        let result = (|| {
            let mut done = json!({"stage": "done"});
            if which != "program" {
                let source = if which == "url" { from_address(&url)? } else { starter(&which).ok_or("Pick what to download.")? };
                done["model"] = json!(model(&data, &source, &work)?);
            }
            if which == "program" || with_program {
                done["program"] = json!(program(&data, &work)?);
            }
            Ok::<Value, String>(done)
        })();
        work.tell(result.unwrap_or_else(|error| json!({"stage": if work.canceled.load(Ordering::Relaxed) { "canceled" } else { "error" }, "error": error})));
    });
    Ok(())
}

fn model(data: &Path, source: &Source, work: &Work) -> Result<PathBuf, String> {
    let held = folder::hold(data)?.inside("cell")?.inside("models")?;
    let file = held.path().join(&source.name);
    if already_there(&file, source, work)? {
        return Ok(file);
    }
    let part = download(&held, source, work)?;
    std::fs::rename(&part, &file).map_err(|_| "The model could not be saved.".to_string())?;
    Ok(file)
}

/// A file from an earlier download counts only when its checksum is right too. Any other file is downloaded again.
fn already_there(file: &Path, source: &Source, work: &Work) -> Result<bool, String> {
    if !std::fs::symlink_metadata(file).is_ok_and(|info| info.is_file() && info.len() == source.size) {
        return Ok(false);
    }
    let right = File::open(file).is_ok_and(|mut file| pass_on(&mut file, &mut std::io::sink(), source, work, "checking").is_ok());
    if work.canceled.load(Ordering::Relaxed) { Err(STOPPED.to_string()) } else { Ok(right) }
}

fn program(data: &Path, work: &Work) -> Result<PathBuf, String> {
    work.tell(json!({"stage": "finding", "what": "the llama.cpp program"}));
    let source = program_source()?;
    let name = source.name.split("-bin-").next().filter(|name| safe_tag(name)).ok_or("The llama.cpp program has an odd name.")?.to_string();
    let bin = folder::hold(data)?.inside("cell")?.inside("bin")?;
    // The program is unpacked last, so a build that has it is complete.
    if let Some(ready) = local::known_program(data).filter(|program| program.parent() == Some(&bin.path().join(&name))) {
        return Ok(ready);
    }
    let archive = download(&bin, &source, work)?;
    work.tell(json!({"stage": "unpacking", "what": "llama.cpp"}));
    let old = bin.path().join(&name);
    if !folder::is_link(&old) {
        let _ = std::fs::remove_dir_all(&old);
    }
    let result = bin.inside(&name).and_then(|held| if cfg!(windows) { unzip(&archive, &held) } else { untar(&archive, &held) });
    let _ = std::fs::remove_file(&archive);
    result
}

/// Checks the free room, saves the file under a name of its own and compares size and checksum.
fn download(held: &Held, source: &Source, work: &Work) -> Result<PathBuf, String> {
    let gigabytes = |bytes: u64| format!("{:.1} GB", bytes as f64 / 1e9);
    if let Some(free) = free_room(held.path()).filter(|free| *free < source.size + 200_000_000) {
        return Err(format!("There is not enough room: the file needs {} and {} are free.", gigabytes(source.size), gigabytes(free)));
    }
    let name = format!("{}.part", source.name);
    let part = held.path().join(&name);
    let _ = std::fs::remove_file(&part);
    let mut file = held.create(&name).map_err(|_| "The download could not be saved.".to_string())?;
    let result = agent(8).get(&source.url).call().map_err(|_| OFFLINE.to_string()).and_then(|mut answer| {
        if !answer.status().is_success() {
            return Err(format!("The download server refused with code {}.", answer.status().as_u16()));
        }
        copy(&mut answer.body_mut().as_reader(), &mut file, source, work)
    }).and_then(|_| file.sync_all().map_err(|_| "The download could not be saved.".to_string()));
    drop(file);
    if let Err(error) = result {
        let _ = std::fs::remove_file(&part);
        return Err(error);
    }
    Ok(part)
}

const STOPPED: &str = "The download was stopped.";

fn copy(from: &mut impl Read, to: &mut impl Write, source: &Source, work: &Work) -> Result<(), String> {
    pass_on(from, to, source, work, "loading")
}

/// Passes a file on and compares its size and checksum on the way.
fn pass_on(from: &mut impl Read, to: &mut impl Write, source: &Source, work: &Work, stage: &str) -> Result<(), String> {
    let (mut hash, mut done, mut buffer) = (Sha256::new(), 0u64, vec![0u8; 256 * 1024]);
    loop {
        if work.canceled.load(Ordering::Relaxed) {
            return Err(STOPPED.to_string());
        }
        let read = from.read(&mut buffer).map_err(|_| "The connection broke off. Try again.".to_string())?;
        if read == 0 {
            break;
        }
        done += read as u64;
        if done > source.size {
            break;
        }
        to.write_all(&buffer[..read]).map_err(|_| "The download could not be saved. The drive may be full.".to_string())?;
        hash.update(&buffer[..read]);
        work.tell(json!({"stage": stage, "what": source.name, "done": done, "total": source.size}));
    }
    let sum: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if done != source.size || !sum.eq_ignore_ascii_case(&source.sha256) {
        return Err("The file that arrived is not the one its publisher names, so it was deleted. Try again.".to_string());
    }
    Ok(())
}

/// Every file goes straight into the held folder under its bare name. The program comes last,
/// so an unpacking that was cut off never looks complete.
fn unzip(archive: &Path, held: &Held) -> Result<PathBuf, String> {
    let failed = || "The llama.cpp program could not be unpacked.".to_string();
    let mut zip = zip::ZipArchive::new(File::open(archive).map_err(|_| failed())?).map_err(|_| failed())?;
    let mut order: Vec<(usize, String)> = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|_| failed())?;
        let name = entry.enclosed_name().and_then(|path| path.file_name()?.to_str().map(str::to_string));
        if let Some(name) = name.filter(|_| entry.is_file()) {
            order.push((index, name));
        }
    }
    order.sort_by_key(|(_, name)| local::is_program(Path::new(name)));
    let program = order.last().filter(|(_, name)| local::is_program(Path::new(name))).map(|(_, name)| held.path().join(name)).ok_or_else(failed)?;
    let mut left = 4u64 << 30;
    for (index, name) in order {
        let mut file = held.create(&name).map_err(|_| failed())?;
        left -= std::io::copy(&mut zip.by_index(index).map_err(|_| failed())?.take(left), &mut file).map_err(|_| failed())?;
        if left == 0 {
            return Err(failed());
        }
    }
    Ok(program)
}

fn untar(archive: &Path, held: &Held) -> Result<PathBuf, String> {
    let failed = || "The llama.cpp program could not be unpacked.".to_string();
    let done = std::process::Command::new("tar").args(["--strip-components=1", "--no-same-owner", "-xzf"]).arg(archive).arg("-C").arg(held.path()).status().map_err(|_| failed())?;
    Some(held.path().join("llama-server")).filter(|program| done.success() && program.is_file()).ok_or_else(failed)
}

fn free_room(dir: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        let wide = windows::core::HSTRING::from(dir);
        let mut free = 0;
        unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&wide, Some(&mut free), None, None) }.ok()?;
        Some(free)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        let mut about = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: `path` ends with a zero, and `about` is only read after the call filled it.
        let about = unsafe { (libc::statvfs(path.as_ptr(), about.as_mut_ptr()) == 0).then(|| about.assume_init()) }?;
        Some(about.f_bavail as u64 * about.f_frsize as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::tests::scratch;

    #[test]
    fn free_room_is_known() {
        let dir = scratch("room");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(free_room(&dir).is_some_and(|free| free > 0));
        assert_eq!(free_room(&dir.join("not here")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn work() -> Work {
        Work { canceled: AtomicBool::new(false), now: Mutex::new(Value::Null) }
    }
    fn source(size: u64) -> Source {
        Source { name: "a.gguf".into(), url: String::new(), size, sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into() }
    }

    #[test]
    fn only_the_named_file_is_kept() {
        let mut saved = Vec::new();
        assert!(copy(&mut &b"abc"[..], &mut saved, &source(3), &work()).is_ok());
        assert_eq!(saved, b"abc");
        assert!(copy(&mut &b"abd"[..], &mut Vec::new(), &source(3), &work()).is_err());
        assert!(copy(&mut &b"ab"[..], &mut Vec::new(), &source(3), &work()).is_err());
        assert!(copy(&mut &b"abcd"[..], &mut Vec::new(), &source(3), &work()).is_err());
        let stopped = work();
        stopped.canceled.store(true, Ordering::Relaxed);
        assert_eq!(copy(&mut &b"abc"[..], &mut Vec::new(), &source(3), &stopped), Err("The download was stopped.".into()));
    }

    #[test]
    fn a_file_that_is_already_there_needs_the_right_checksum_too() {
        let dir = scratch("there");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.gguf");
        let there = |work: &Work| already_there(&file, &source(3), work);
        assert_eq!(there(&work()), Ok(false));
        for (held, right) in [("abc", true), ("abd", false), ("abcd", false), ("", false)] {
            std::fs::write(&file, held).unwrap();
            assert_eq!(there(&work()), Ok(right), "{held}");
        }
        std::fs::write(&file, "abc").unwrap();
        let (told, stopped) = (work(), work());
        there(&told).unwrap();
        assert_eq!(told.now.lock().unwrap()["stage"], "checking");
        stopped.canceled.store(true, Ordering::Relaxed);
        assert_eq!(there(&stopped), Err(STOPPED.into()));
        assert_eq!(std::fs::read(&file).unwrap(), b"abc", "a check leaves the file as it is");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_single_model_files_on_hugging_face_are_taken() {
        assert_eq!(file_address(" https://huggingface.co/a/b/blob/main/m-Q4.gguf?download=true ").unwrap(), ("https://huggingface.co/a/b/resolve/main/m-Q4.gguf".into(), "m-Q4.gguf".into()));
        for url in ["http://huggingface.co/a/b/resolve/main/m.gguf", "https://huggingface.co.evil.example/a/resolve/m.gguf", "https://huggingface.co/a/b/resolve/main/m.exe", "https://huggingface.co/a/b/resolve/../m.gguf",
            "https://huggingface.co/a/b/resolve/main/mmproj-m.gguf", "https://huggingface.co/a/b/resolve/main/m-00001-of-00002.gguf", "https://huggingface.co/a/b/resolve/main/%2e.gguf", ""] {
            assert!(file_address(url).is_err(), "{url}");
        }
    }

    #[test]
    fn the_build_for_this_computer_is_picked_with_its_checksum() {
        let asset = |name: &str, digest: Value| json!({"name": name, "size": 5, "digest": digest, "browser_download_url": format!("{PROJECT}/download/b1/{name}")});
        let end = if cfg!(windows) { "win-vulkan-x64.zip" } else { "ubuntu-vulkan-x64.tar.gz" };
        let (right, sum) = (format!("llama-b1-bin-{end}"), format!("sha256:{}", "a".repeat(64)));
        let release = json!({"assets": [asset("llama-b1-bin-win-cpu-x64.zip", json!(sum)), asset(&right, json!(sum))]});
        assert_eq!(build_in(&release).unwrap().name, right);
        assert!(build_in(&json!({"assets": [asset(&right, Value::Null)]})).is_none());
        assert!(build_in(&json!({"assets": [asset("nightly-tag.txt", json!(sum))]})).is_none());
    }

    #[test]
    fn a_zip_is_unpacked_flat_and_without_leaving_the_folder() {
        let base = scratch("unzip");
        std::fs::create_dir_all(&base).unwrap();
        let program = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
        let pack = |names: &[&str]| {
            let path = base.join("a.zip");
            let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
            for name in names {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(b"x").unwrap();
            }
            zip.finish().unwrap();
            path
        };
        let made = unzip(&pack(&[&format!("build/{program}"), "build/ggml.dll", "../../outside.dll"]), &folder::hold(&base.join("one")).unwrap()).unwrap();
        assert!(made.is_file() && made.parent().unwrap().join("ggml.dll").is_file());
        assert!(!base.join("outside.dll").exists() && !base.parent().unwrap().join("outside.dll").exists());
        assert!(unzip(&pack(&["ggml.dll"]), &folder::hold(&base.join("two")).unwrap()).is_err());
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Asks the real servers for the sizes and checksums, without downloading the files.
    #[test]
    #[ignore = "needs the internet"]
    fn the_real_downloads_are_still_there() {
        for which in ["small", "large"] {
            let known = starter(which).unwrap();
            let now = from_address(&known.url).unwrap();
            assert_eq!((now.size, now.sha256), (known.size, known.sha256));
        }
        let program = program_source().unwrap();
        println!("{} {} {}", program.name, program.size, program.sha256);
    }
}
