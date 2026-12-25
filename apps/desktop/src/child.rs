//! Starts a model server that belongs to this app: it runs with the desktop user's normal rights even when
//! SSID runs as administrator, and it ends together with SSID, however SSID ends.

/// Settings of other model tools and proxies are not passed on, so the server does only what SSID asks for.
fn keep_variable(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    !(["LLAMA_", "GGML_", "HF_"].iter().any(|start| name.starts_with(start))
        || name.ends_with("_PROXY")
        || name.ends_with("_API_KEY")
        || ["OLLAMA_HOST", "OLLAMA_ORIGINS", "CUDA_VISIBLE_DEVICES", "HIP_VISIBLE_DEVICES", "ROCR_VISIBLE_DEVICES", "NVIDIA_VISIBLE_DEVICES"].contains(&name.as_str()))
}

/// One argument in the form Windows programs split a command line by.
#[cfg(any(windows, test))]
fn quoted(argument: &str) -> String {
    let (mut out, mut slashes) = (String::from("\""), 0);
    for letter in argument.chars() {
        if letter == '\\' {
            slashes += 1;
            continue;
        }
        let kept = if letter == '"' { slashes * 2 + 1 } else { slashes };
        out.extend(std::iter::repeat_n('\\', kept));
        out.push(letter);
        slashes = 0;
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

#[cfg(windows)]
pub use on_windows::{start, Child};
#[cfg(not(windows))]
pub use on_linux::{start, Child};

#[cfg(windows)]
mod on_windows {
    use super::{keep_variable, quoted};
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_LISTENER};
    use windows::Win32::Networking::WinSock::AF_INET;
    use windows::Win32::Security::{DuplicateTokenEx, GetTokenInformation, SecurityImpersonation, TokenElevation, TokenPrimary, TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};
    use windows::Win32::System::Threading::{CreateProcessW, CreateProcessWithTokenW, GetCurrentProcess, OpenProcess, OpenProcessToken, ResumeThread, TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, LOGON_WITH_PROFILE, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW};
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

    /// Closing the job ends every process in it. Windows closes it too when SSID crashes or is killed.
    pub struct Child {
        job: Option<OwnedHandle>,
        process: OwnedHandle,
        id: u32,
    }

    impl Child {
        pub fn alive(&mut self) -> bool {
            unsafe { WaitForSingleObject(raw(&self.process), 0) != WAIT_OBJECT_0 }
        }
        /// Whether this very process, and no other, waits for calls on the port.
        pub fn listens(&self, port: u16) -> bool {
            let (mut size, mut table) = (0u32, Vec::<u32>::new());
            for _ in 0..4 {
                let place = (!table.is_empty()).then_some(table.as_mut_ptr().cast());
                match unsafe { GetExtendedTcpTable(place, &mut size, false, AF_INET.0.into(), TCP_TABLE_OWNER_PID_LISTENER, 0) } {
                    0 if place.is_some() => break,
                    // The table can grow between the two calls.
                    122 => table = vec![0; size as usize / 4 + 64],
                    _ => return false,
                }
                size = table.len() as u32 * 4;
            }
            // A count, then rows of state, address, port, far address, far port and process.
            let rows = table.first().map_or(0, |count| *count as usize);
            let owners: Vec<u32> = table.get(1..).unwrap_or(&[]).chunks_exact(6).take(rows).filter(|row| u16::from_be(row[2] as u16) == port).map(|row| row[5]).collect();
            !owners.is_empty() && owners.iter().all(|owner| *owner == self.id)
        }
        #[cfg(test)]
        pub fn elevated(&self) -> bool {
            token_of(raw(&self.process)).and_then(|token| is_elevated(&token)).unwrap()
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            drop(self.job.take());
            unsafe { WaitForSingleObject(raw(&self.process), 5000) };
        }
    }

    fn raw(handle: &OwnedHandle) -> HANDLE {
        HANDLE(handle.as_raw_handle())
    }
    /// Takes over a handle that Windows has just handed out.
    fn own(handle: HANDLE) -> OwnedHandle {
        unsafe { OwnedHandle::from_raw_handle(handle.0) }
    }
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn token_of(process: HANDLE) -> windows::core::Result<OwnedHandle> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(process, TOKEN_QUERY | TOKEN_DUPLICATE, &mut token)? };
        Ok(own(token))
    }

    fn is_elevated(token: &OwnedHandle) -> windows::core::Result<bool> {
        let (mut answer, mut length) = (TOKEN_ELEVATION::default(), 0);
        unsafe { GetTokenInformation(raw(token), TokenElevation, Some((&raw mut answer).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut length)? };
        Ok(answer.TokenIsElevated != 0)
    }

    /// The rights of the person at the desktop, taken from the taskbar's process.
    fn desktop_token() -> Result<OwnedHandle, String> {
        let failed = |_| "SSID could not find the normal user's rights to start the model with.".to_string();
        let mut id = 0;
        unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut id)) };
        if id == 0 {
            return Err("The Windows desktop is not running, so the model was not started.".to_string());
        }
        let shell = own(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }.map_err(failed)?);
        let token = token_of(raw(&shell)).map_err(failed)?;
        if is_elevated(&token).map_err(failed)? {
            return Err("The Windows desktop itself runs as administrator, so the model was not started.".to_string());
        }
        // Windows also sets the session and the default permissions on this token, which needs the two adjust rights.
        let rights = TOKEN_ACCESS_MASK(TOKEN_QUERY.0 | TOKEN_DUPLICATE.0 | TOKEN_ASSIGN_PRIMARY.0 | TOKEN_ADJUST_DEFAULT.0 | TOKEN_ADJUST_SESSIONID.0);
        let mut primary = HANDLE::default();
        unsafe { DuplicateTokenEx(raw(&token), rights, None, SecurityImpersonation, TokenPrimary, &mut primary) }.map_err(failed)?;
        Ok(own(primary))
    }

    /// The variables that user would get in a new window, as name and value.
    fn variables_of(token: &OwnedHandle) -> Vec<(String, String)> {
        let mut block: *mut c_void = std::ptr::null_mut();
        let mut found = Vec::new();
        unsafe {
            if CreateEnvironmentBlock(&mut block, Some(raw(token)), false).is_err() {
                return found;
            }
            let mut at = block.cast::<u16>().cast_const();
            while *at != 0 {
                let entry = PCWSTR(at);
                let text = String::from_utf16_lossy(entry.as_wide());
                at = at.add(entry.as_wide().len() + 1);
                if let Some((name, value)) = text.split_once('=').filter(|(name, _)| !name.is_empty()) {
                    found.push((name.to_string(), value.to_string()));
                }
            }
            let _ = DestroyEnvironmentBlock(block);
        }
        found
    }

    fn job() -> windows::core::Result<OwnedHandle> {
        let job = own(unsafe { CreateJobObjectW(None, PCWSTR::null())? });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe { SetInformationJobObject(raw(&job), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)? };
        Ok(job)
    }

    pub fn start(program: &Path, arguments: &[String], variables: &[(&str, String)]) -> Result<Child, String> {
        let failed = |error: windows::core::Error| format!("The model server could not be started: {}", error.message());
        let path = program.to_str().ok_or("The program's path cannot be used.")?;
        let elevated = token_of(unsafe { GetCurrentProcess() }).and_then(|token| is_elevated(&token)).map_err(failed)?;
        let user = if elevated { Some(desktop_token()?) } else { None };

        let mut all: Vec<(String, String)> = match &user {
            Some(token) => variables_of(token),
            None => std::env::vars_os().map(|(name, value)| (name.to_string_lossy().into_owned(), value.to_string_lossy().into_owned())).collect(),
        };
        all.retain(|(name, _)| keep_variable(name) && !name.contains('='));
        all.extend(variables.iter().map(|(name, value)| (name.to_string(), value.clone())));
        all.sort_by_key(|(name, _)| name.to_uppercase());
        let mut block: Vec<u16> = all.iter().flat_map(|(name, value)| wide(&format!("{name}={value}"))).collect();
        block.push(0);

        let line = std::iter::once(path).chain(arguments.iter().map(String::as_str)).map(quoted).collect::<Vec<_>>().join(" ");
        if line.encode_utf16().count() >= 1024 {
            return Err("The paths to the program and the model are too long together.".to_string());
        }
        let (application, mut line) = (wide(path), wide(&line));
        let folder = wide(program.parent().and_then(Path::to_str).ok_or("The program's path cannot be used.")?);
        let job = job().map_err(failed)?;
        let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut made = PROCESS_INFORMATION::default();
        // It starts asleep, so it is in the job before it does anything.
        let flags = CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED;
        let (application, line, block, folder) = (PCWSTR(application.as_ptr()), Some(PWSTR(line.as_mut_ptr())), Some(block.as_ptr().cast::<c_void>()), PCWSTR(folder.as_ptr()));
        unsafe {
            match &user {
                Some(token) => CreateProcessWithTokenW(raw(token), LOGON_WITH_PROFILE, application, line, flags, block, folder, &startup, &mut made),
                None => CreateProcessW(application, line, None, None, false, flags, block, folder, &startup, &mut made),
            }
        }
        .map_err(failed)?;
        let (process, thread) = (own(made.hProcess), own(made.hThread));
        let ready = unsafe { AssignProcessToJobObject(raw(&job), raw(&process)) }.map_err(failed).and_then(|_| {
            if unsafe { ResumeThread(raw(&thread)) } == u32::MAX { Err(failed(windows::core::Error::from_thread())) } else { Ok(()) }
        });
        if let Err(error) = ready {
            let _ = unsafe { TerminateProcess(raw(&process), 1) };
            return Err(error);
        }
        Ok(Child { job: Some(job), process, id: made.dwProcessId })
    }
}

#[cfg(not(windows))]
mod on_linux {
    use super::keep_variable;
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::{Command, Stdio};

    pub struct Child(std::process::Child);

    impl Child {
        pub fn alive(&mut self) -> bool {
            matches!(self.0.try_wait(), Ok(None))
        }
        /// Whether this very process waits for calls on the port.
        pub fn listens(&self, port: u16) -> bool {
            let table = std::fs::read_to_string("/proc/net/tcp").unwrap_or_default();
            let ending = format!(":{port:04X}");
            let sockets: Vec<String> = table.lines().skip(1).map(|line| line.split_whitespace().collect::<Vec<_>>())
                .filter(|row| row.len() > 9 && row[1].ends_with(&ending) && row[3] == "0A").map(|row| format!("socket:[{}]", row[9])).collect();
            let open: Vec<String> = std::fs::read_dir(format!("/proc/{}/fd", self.0.id())).into_iter().flatten().flatten()
                .filter_map(|file| Some(std::fs::read_link(file.path()).ok()?.to_string_lossy().into_owned())).collect();
            !sockets.is_empty() && sockets.iter().all(|socket| open.contains(socket))
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            // The server and everything it started share one process group.
            unsafe { libc::kill(-(self.0.id() as libc::pid_t), libc::SIGKILL) };
            let _ = self.0.wait();
        }
    }

    /// Call this from a thread that lives as long as the server should: Linux ends the server with that thread.
    pub fn start(program: &Path, arguments: &[String], variables: &[(&str, String)]) -> Result<Child, String> {
        if unsafe { libc::geteuid() } == 0 {
            return Err("SSID runs as root, so it does not start a model. Start SSID as your own user, or start the model server yourself.".to_string());
        }
        let mut command = Command::new(program);
        command.args(arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
        for (name, _) in std::env::vars_os() {
            if !keep_variable(&name.to_string_lossy()) {
                command.env_remove(name);
            }
        }
        command.envs(variables.iter().map(|(name, value)| (*name, value.as_str())));
        let parent = std::process::id() as libc::pid_t;
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 || libc::getppid() != parent {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command.spawn().map(Child).map_err(|error| format!("The model server could not be started: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_keep_spaces_quotes_and_backslashes() {
        assert_eq!(quoted(r"C:\a folder\m.gguf"), r#""C:\a folder\m.gguf""#);
        assert_eq!(quoted("x\"y\\"), r#""x\"y\\""#);
        assert_eq!(quoted(""), "\"\"");
    }

    #[test]
    fn settings_of_other_tools_are_left_behind() {
        for name in ["LLAMA_ARG_MODEL", "llama_api_key", "GGML_X", "https_proxy", "HF_TOKEN", "OLLAMA_HOST", "OPENAI_API_KEY"] {
            assert!(!keep_variable(name), "{name}");
        }
        assert!(["SystemRoot", "PATH", "OLLAMA_MODELS"].iter().all(|name| keep_variable(name)));
    }

    #[cfg(windows)]
    #[test]
    fn a_child_has_normal_rights_and_ends_when_it_is_dropped() {
        let ping = std::path::Path::new(r"C:\Windows\System32\PING.EXE");
        let mut child = start(ping, &["-n".into(), "60".into(), "127.0.0.1".into()], &[("SSID_TEST", "1".into())]).unwrap();
        assert!(child.alive() && !child.elevated());
        let ours = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(!child.listens(ours.local_addr().unwrap().port()), "the port belongs to this test, not to the child");
        let begun = std::time::Instant::now();
        drop(child);
        assert!(begun.elapsed() < std::time::Duration::from_secs(4));
        assert!(start(std::path::Path::new(r"C:\Windows\System32\no-such.exe"), &[], &[]).is_err());
    }
}
