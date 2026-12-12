//! Runs a language server: a separate program that understands one language.
//! They talk in JSON messages over its input and output. Everything here happens on
//! background threads, so typing never waits for it.

use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::workspace::Wake;

const START_LIMIT: Duration = Duration::from_secs(60);
const STOP_LIMIT: Duration = Duration::from_secs(3);
const INITIALIZE: u64 = 0;
const SHUTDOWN: u64 = 1;

pub enum Incoming {
    Notice {
        method: String,
        params: Value,
    },
    /// The server is gone, and why. Nothing follows this.
    Stopped(String),
}

enum Outgoing {
    Message(Value),
    Stop,
}

/// A running server. Dropping it stops the program.
pub struct Server {
    outbox: Sender<Outgoing>,
    inbox: Receiver<Incoming>,
}

impl Server {
    /// Returns at once. Messages sent before the server is ready are kept for it.
    pub fn start(root: PathBuf, wake: Wake) -> Self {
        let (outbox, outgoing) = mpsc::channel();
        let (events, inbox) = mpsc::channel();
        let replies = outbox.clone();
        thread::spawn(move || {
            if let Err(reason) = run(&root, &outgoing, replies, &events, &wake) {
                let _ = events.send(Incoming::Stopped(reason));
                wake();
            }
        });
        Self { outbox, inbox }
    }

    pub fn notify(&self, method: &str, params: Value) {
        let message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        let _ = self.outbox.send(Outgoing::Message(message));
    }

    pub fn receive(&self) -> Option<Incoming> {
        self.inbox.try_recv().ok()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.outbox.send(Outgoing::Stop);
    }
}

/// Starts the program and sends it messages until told to stop.
fn run(
    root: &Path,
    outgoing: &Receiver<Outgoing>,
    replies: Sender<Outgoing>,
    events: &Sender<Incoming>,
    wake: &Wake,
) -> Result<(), String> {
    let program = find_rust_analyzer().ok_or(
        "rust-analyzer isn't installed. To add it, run: rustup component add rust-analyzer",
    )?;
    let mut child = quiet(&program)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Can't start rust-analyzer: {error}"))?;
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("Can't talk to rust-analyzer".into());
    };

    let (ready, started) = mpsc::channel();
    {
        let (events, wake) = (events.clone(), wake.clone());
        thread::spawn(move || {
            let reason = listen(BufReader::new(output), &replies, &ready, &events, &wake);
            let _ = events.send(Incoming::Stopped(reason));
            wake();
        });
    }

    if let Err(reason) = talk(root, &mut input, &started, outgoing) {
        // Say why before closing, which would report only that it stopped.
        let _ = events.send(Incoming::Stopped(reason));
        wake();
    }
    finish(child, input);
    Ok(())
}

fn talk(
    root: &Path,
    input: &mut ChildStdin,
    started: &Receiver<Result<(), String>>,
    outgoing: &Receiver<Outgoing>,
) -> Result<(), String> {
    let lost = |error: io::Error| format!("Lost contact with rust-analyzer: {error}");
    write_message(input, &initialize(root)).map_err(lost)?;
    started
        .recv_timeout(START_LIMIT)
        .map_err(|_| "rust-analyzer didn't start".to_string())??;
    let initialized = json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} });
    write_message(input, &initialized).map_err(lost)?;
    while let Ok(Outgoing::Message(message)) = outgoing.recv() {
        write_message(input, &message).map_err(lost)?;
    }
    Ok(())
}

/// Asks the program to leave, and insists if it doesn't.
fn finish(mut child: Child, mut input: ChildStdin) {
    let shutdown = json!({ "jsonrpc": "2.0", "id": SHUTDOWN, "method": "shutdown" });
    let exit = json!({ "jsonrpc": "2.0", "method": "exit" });
    let _ = write_message(&mut input, &shutdown).and_then(|()| write_message(&mut input, &exit));
    drop(input);
    let asked = Instant::now();
    while asked.elapsed() < STOP_LIMIT {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn initialize(root: &Path) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": INITIALIZE,
        "method": "initialize",
        "params": {
            "processId": std::process::id(),
            "clientInfo": { "name": "Raiju" },
            "rootUri": to_uri(root),
            "capabilities": {
                // Columns counted in characters, the same way `Document` counts them.
                "general": { "positionEncodings": ["utf-32", "utf-16"] },
                "textDocument": {
                    "synchronization": { "didSave": true },
                    "publishDiagnostics": {},
                },
                "experimental": { "serverStatusNotification": true },
            },
            "initializationOptions": {
                // Its own build folder, so it never makes `cargo run` wait.
                "cargo": { "targetDir": true },
                // Reading everything ahead of time costs memory that errors don't need.
                "cachePriming": { "enable": false },
            },
        },
    })
}

/// Reads messages until the server goes away. Returns why it did.
fn listen(
    mut output: impl BufRead,
    replies: &Sender<Outgoing>,
    ready: &Sender<Result<(), String>>,
    events: &Sender<Incoming>,
    wake: &Wake,
) -> String {
    loop {
        let mut message = match read_message(&mut output) {
            Ok(Some(message)) => message,
            Ok(None) => return "rust-analyzer stopped".into(),
            Err(error) => return format!("Lost contact with rust-analyzer: {error}"),
        };
        let params = message["params"].take();
        match (message.get("id"), message["method"].as_str()) {
            // It asks for things too, and may wait for the answer.
            (Some(id), Some(method)) => {
                let _ = replies.send(Outgoing::Message(reply(id, method)));
            }
            (None, Some(method)) => {
                let method = method.to_string();
                if events.send(Incoming::Notice { method, params }).is_err() {
                    // Raiju no longer wants news, but the server must not get stuck.
                    continue;
                }
                wake();
            }
            (Some(id), None) if *id == json!(INITIALIZE) => {
                let encoding = &message["result"]["capabilities"]["positionEncoding"];
                let _ = ready.send(if let Some(error) = message["error"]["message"].as_str() {
                    Err(format!("rust-analyzer can't start: {error}"))
                } else if encoding != "utf-32" {
                    Err("This rust-analyzer is too old. Update it with: rustup update".into())
                } else {
                    Ok(())
                });
            }
            _ => {}
        }
    }
}

fn reply(id: &Value, method: &str) -> Value {
    match method {
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/workDoneProgress/create" => json!({ "jsonrpc": "2.0", "id": id, "result": null }),
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": "Raiju doesn't support this" },
        }),
    }
}

// ---- Messages ----

fn write_message(out: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = message.to_string();
    write!(out, "Content-Length: {}\r\n\r\n{body}", body.len())?;
    out.flush()
}

/// `None` means the other side closed the connection.
fn read_message(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let length = length.ok_or_else(|| io::Error::other("a message had no length"))?;
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}

// ---- File addresses ----

/// `C:\my code\a.rs` becomes `file:///C:/my%20code/a.rs`.
pub fn to_uri(path: &Path) -> String {
    let path = path.to_string_lossy();
    let path = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.into_owned()
    };
    let mut uri = String::from(if path.starts_with("//") {
        "file:" // A network folder: //server/share
    } else if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/:-._~".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri += &format!("%{byte:02X}");
        }
    }
    uri
}

pub fn from_uri(uri: &str) -> Option<PathBuf> {
    let encoded = uri.strip_prefix("file://")?.as_bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut at = 0;
    while at < encoded.len() {
        if encoded[at] == b'%' {
            let digits = std::str::from_utf8(encoded.get(at + 1..at + 3)?).ok()?;
            bytes.push(u8::from_str_radix(digits, 16).ok()?);
            at += 3;
        } else {
            bytes.push(encoded[at]);
            at += 1;
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    if !cfg!(windows) {
        return Some(path.into());
    }
    let path = match path.strip_prefix('/') {
        Some(local) => {
            // Servers often write the drive in lower case.
            let (drive, rest) = local.split_at_checked(1)?;
            drive.to_uppercase() + rest
        }
        None => format!("//{path}"),
    };
    Some(path.replace('/', "\\").into())
}

// ---- Finding the program ----

/// Looks for an installed one first, then for the copy inside VS Code's Rust extension.
pub fn find_rust_analyzer() -> Option<PathBuf> {
    let name = format!("rust-analyzer{}", env::consts::EXE_SUFFIX);
    let home = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"));
    let extensions = home.map(|home| PathBuf::from(home).join(".vscode/extensions"));
    let mut bundled: Vec<_> = extensions
        .and_then(|folder| fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            name.to_string_lossy()
                .starts_with("rust-lang.rust-analyzer-")
        })
        .map(|entry| entry.path().join("server").join(&name))
        .filter_map(|path| Some((fs::metadata(&path).ok()?.modified().ok()?, path)))
        .collect();
    bundled.sort();
    let newest_first = bundled.into_iter().rev().map(|(_, path)| path);
    // Rustup leaves a stand-in that only prints an error, so check that it really runs.
    std::iter::once(PathBuf::from(&name))
        .chain(newest_first)
        .find(|program| {
            quiet(program)
                .arg("--version")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        })
}

/// A command that doesn't flash a console window on Windows.
fn quiet(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The other end of a pretend server.
    pub struct Fake {
        sent: Receiver<Outgoing>,
        pub say: Sender<Incoming>,
    }

    impl Fake {
        pub fn new() -> (Server, Self) {
            let (outbox, sent) = mpsc::channel();
            let (say, inbox) = mpsc::channel();
            (Server { outbox, inbox }, Self { sent, say })
        }

        /// What Raiju has sent since the last call.
        pub fn heard(&self) -> Vec<Value> {
            self.sent
                .try_iter()
                .filter_map(|message| match message {
                    Outgoing::Message(message) => Some(message),
                    Outgoing::Stop => None,
                })
                .collect()
        }
    }

    #[test]
    fn messages_survive_the_trip() {
        let messages = [json!({ "text": "héllo\n⚡" }), json!({ "id": 2 })];
        let mut wire = Vec::new();
        for message in &messages {
            write_message(&mut wire, message).unwrap();
        }
        let mut input = wire.as_slice();
        assert_eq!(
            read_message(&mut input).unwrap().as_ref(),
            Some(&messages[0])
        );
        assert_eq!(
            read_message(&mut input).unwrap().as_ref(),
            Some(&messages[1])
        );
        assert_eq!(read_message(&mut input).unwrap(), None);

        assert!(
            read_message(&mut &b"Content-Length: 50\r\n\r\n{}"[..]).is_err(),
            "cut off"
        );
        assert!(read_message(&mut &b"Other: 1\r\n\r\n{}"[..]).is_err());
    }

    #[test]
    fn server_requests_are_answered() {
        let mut wire = Vec::new();
        for id in [7, 8] {
            let method = ["window/workDoneProgress/create", "workspace/unknown"][id - 7];
            write_message(&mut wire, &json!({ "id": id, "method": method })).unwrap();
        }
        let (replies, sent) = mpsc::channel();
        let (ready, _started) = mpsc::channel();
        let (events, _inbox) = mpsc::channel();
        let wake: Wake = std::sync::Arc::new(|| {});
        listen(wire.as_slice(), &replies, &ready, &events, &wake);
        drop(replies);
        let answers: Vec<Value> = sent
            .iter()
            .filter_map(|message| match message {
                Outgoing::Message(message) => Some(message),
                Outgoing::Stop => None,
            })
            .collect();
        assert_eq!(answers[0]["id"], 7);
        assert!(answers[0].get("result").is_some());
        assert_eq!(answers[1]["id"], 8);
        assert!(answers[1]["error"]["code"].is_number());
    }

    #[cfg(windows)]
    #[test]
    fn paths_become_addresses_and_back() {
        for (path, uri) in [
            (r"C:\my code\é#1.rs", "file:///C:/my%20code/%C3%A9%231.rs"),
            (r"\\server\share\a.rs", "file://server/share/a.rs"),
        ] {
            assert_eq!(to_uri(Path::new(path)), uri);
            assert_eq!(from_uri(uri).as_deref(), Some(Path::new(path)));
        }
        assert_eq!(
            from_uri("file:///c%3A/a.rs").as_deref(),
            Some(Path::new(r"C:\a.rs"))
        );
        assert_eq!(from_uri("untitled:1"), None);
        assert_eq!(from_uri("file:///a%2"), None);
    }
}
