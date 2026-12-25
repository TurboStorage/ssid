use std::io::{self, BufRead, Write};

fn print_usage(stdout: bool) {
    let text = "Usage: ssid\n\
        \n\
        Foreground SSID service.\n\
        \n\
        Reads JSON requests from stdin, one per line, and writes one JSON\n\
        response per line to stdout.\n\
        \n\
        Requests:\n\
          {\"op\":\"components\",\"disk\":{...}}\n\
          {\"op\":\"components\",\"text\":\"...\"}\n\
        \n\
        The components op inspects exactly one source: a live\n\
        inventory disk row (observed metadata only) or saved VLO text.\n\
        It never launches a tool, selects by model or serial, or combines\n\
        sources.\n\
        \n\
        Only the components operation is accepted. Any other operation\n\
        receives an explicit error response.\n\
        \n\
        Options:\n\
          -h, --help    Show this usage\n";
    if stdout {
        print!("{text}");
    } else {
        eprint!("{text}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "-h" || arg == "--help" || arg == "help") {
        print_usage(true);
        return;
    }
    if !args.is_empty() {
        eprintln!("error: unexpected argument: {}", args[0]);
        print_usage(false);
        return;
    }
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut saw_request = false;
    loop {
        let mut line = String::new();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => {
                eprintln!("error: failed to read stdin");
                return;
            }
        }
        let request = line.trim();
        if request.is_empty() {
            continue;
        }
        saw_request = true;
        let parsed: Result<serde_json::Value, _> = serde_json::from_str(request);
        let response_value: serde_json::Value = match parsed {
            Ok(value) => {
                if value.get("op").and_then(|op| op.as_str()) == Some("components") {
                    ssid_service::dispatch_value(value)
                } else {
                    serde_json::json!({"ok": false, "error": "Unsupported operation: only \"components\" is supported."})
                }
            }
            Err(_) => serde_json::json!({"ok": false, "error": "Invalid JSON request."}),
        };
        let response = serde_json::to_string(&response_value)
            .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"Failed to serialize response.\"}".to_string());
        if writeln!(out, "{response}").is_err() {
            return;
        }
        if out.flush().is_err() {
            eprintln!("error: failed to write stdout");
            return;
        }
    }
    if let Err(e) = out.flush() {
        eprintln!("error: failed to write stdout: {e}");
        return;
    }
    if !saw_request {
        print_usage(false);
    }
}
