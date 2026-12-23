//! Runs a language server: a separate program that understands one language.
//! They talk in JSON messages over its input and output. Everything here happens on
//! background threads, so typing never waits for it.

use std::{
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    document::Units,
    tools::{Tool, quiet},
    workspace::Wake,
};

const START_LIMIT: Duration = Duration::from_secs(60);
const STOP_LIMIT: Duration = Duration::from_secs(3);
const INITIALIZE: u64 = 0;
const SHUTDOWN: u64 = 1;
const FIRST_REQUEST: u64 = 2;

pub enum Incoming {
    Ready {
        /// How it counts columns.
        units: Units,
        /// Characters after which it has suggestions, such as a dot.
        triggers: Vec<String>,
        /// It reports problems only when asked, instead of by itself.
        wants_asking: bool,
        /// It can tidy a whole file.
        formats: bool,
    },
    /// The reply to `Server::ask`. `None` if it couldn't answer.
    Answer {
        id: u64,
        value: Option<Value>,
        /// Why it couldn't.
        error: Option<String>,
    },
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
    next_id: u64,
}

impl Server {
    /// Returns at once. Messages sent before the server is ready are kept for it.
    pub fn start(tool: &'static Tool, root: PathBuf, wake: Wake) -> Self {
        let (outbox, outgoing) = mpsc::channel();
        let (events, inbox) = mpsc::channel();
        let replies = outbox.clone();
        thread::spawn(move || {
            if let Err(reason) = run(tool, &root, &outgoing, replies, &events, &wake) {
                let _ = events.send(Incoming::Stopped(reason));
                wake();
            }
        });
        Self {
            outbox,
            inbox,
            next_id: FIRST_REQUEST,
        }
    }

    pub fn notify(&self, method: &str, params: Value) {
        let message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        let _ = self.outbox.send(Outgoing::Message(message));
    }

    /// Sends a question. The answer arrives later, with the same number.
    pub fn ask(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let _ = self.outbox.send(Outgoing::Message(message));
        id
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
    tool: &'static Tool,
    root: &Path,
    outgoing: &Receiver<Outgoing>,
    replies: Sender<Outgoing>,
    events: &Sender<Incoming>,
    wake: &Wake,
) -> Result<(), String> {
    let name = tool.program;
    let program = tool.find().ok_or_else(|| tool.missing())?;
    let mut child = quiet(&program)
        .args(tool.arguments)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Can't start {name}: {error}"))?;
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(format!("Can't talk to {name}"));
    };

    let (ready, started) = mpsc::channel();
    {
        let (events, wake) = (events.clone(), wake.clone());
        thread::spawn(move || {
            let reason = listen(
                tool,
                BufReader::new(output),
                &replies,
                &ready,
                &events,
                &wake,
            );
            let _ = events.send(Incoming::Stopped(reason));
            wake();
        });
    }

    if let Err(reason) = talk(tool, root, &mut input, &started, outgoing) {
        // Say why before closing, which would report only that it stopped.
        let _ = events.send(Incoming::Stopped(reason));
        wake();
    }
    finish(child, input);
    Ok(())
}

fn talk(
    tool: &Tool,
    root: &Path,
    input: &mut ChildStdin,
    started: &Receiver<Result<(), String>>,
    outgoing: &Receiver<Outgoing>,
) -> Result<(), String> {
    let name = tool.program;
    let lost = |error: io::Error| format!("Lost contact with {name}: {error}");
    write_message(input, &initialize(tool, root)).map_err(lost)?;
    started
        .recv_timeout(START_LIMIT)
        .map_err(|_| format!("{name} didn't start"))??;
    let initialized = json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} });
    write_message(input, &initialized).map_err(lost)?;
    let settings = tool.settings();
    if !settings.is_null() {
        let message = json!({
            "jsonrpc": "2.0",
            "method": "workspace/didChangeConfiguration",
            "params": { "settings": settings },
        });
        write_message(input, &message).map_err(lost)?;
    }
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

fn initialize(tool: &Tool, root: &Path) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": INITIALIZE,
        "method": "initialize",
        "params": {
            "processId": std::process::id(),
            "clientInfo": { "name": "Raiju" },
            "rootUri": to_uri(root),
            "workspaceFolders": [{ "uri": to_uri(root), "name": "project" }],
            "capabilities": {
                // Columns counted in characters are best, the same way `Document` counts.
                "general": { "positionEncodings": ["utf-32", "utf-16"] },
                "workspace": { "workspaceEdit": { "documentChanges": true } },
                "textDocument": {
                    "synchronization": { "didSave": true },
                    "publishDiagnostics": {},
                    "hover": { "contentFormat": ["markdown", "plaintext"] },
                    "completion": { "completionItem": {
                        "labelDetailsSupport": true,
                        "snippetSupport": tool.wants_snippets,
                        // Lets it work out which `use` lines to add only once asked.
                        "resolveSupport": {
                            "properties": ["detail", "documentation", "additionalTextEdits"],
                        },
                    }},
                    "formatting": {},
                    "rename": {},
                    "codeAction": {
                        "codeActionLiteralSupport": {
                            "codeActionKind": { "valueSet": ["quickfix"] },
                        },
                        "isPreferredSupport": true,
                        "disabledSupport": true,
                        "dataSupport": true,
                        // Lets it work out the changes only for the fix that is chosen.
                        "resolveSupport": { "properties": ["edit"] },
                    },
                },
                "experimental": { "serverStatusNotification": true },
            },
            "initializationOptions": tool.options(),
        },
    })
}

/// Reads messages until the server goes away. Returns why it did.
fn listen(
    tool: &Tool,
    mut output: impl BufRead,
    replies: &Sender<Outgoing>,
    ready: &Sender<Result<(), String>>,
    events: &Sender<Incoming>,
    wake: &Wake,
) -> String {
    let name = tool.program;
    let mut introduced = false;
    loop {
        let mut message = match read_message(&mut output) {
            Ok(Some(message)) => message,
            // Often an old version, which doesn't know how to do this yet.
            Ok(None) if !introduced => {
                return tool.silent();
            }
            Ok(None) => return format!("{name} stopped"),
            Err(error) => return format!("Lost contact with {name}: {error}"),
        };
        let params = message["params"].take();
        match (message.get("id"), message["method"].as_str()) {
            // It asks for things too, and may wait for the answer.
            (Some(id), Some(method)) => {
                let _ = replies.send(Outgoing::Message(reply(id, method, &params)));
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
                if let Some(error) = message["error"]["message"].as_str() {
                    let _ = ready.send(Err(format!("{name} can't start: {error}")));
                    continue;
                }
                let able = &message["result"]["capabilities"];
                let units = match able["positionEncoding"].as_str() {
                    Some("utf-32") => Units::Characters,
                    _ => Units::Utf16,
                };
                let triggers = able["completionProvider"]["triggerCharacters"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|name| name.as_str().map(str::to_string))
                    .collect();
                introduced = true;
                let _ = ready.send(Ok(()));
                let _ = events.send(Incoming::Ready {
                    units,
                    triggers,
                    wants_asking: able["diagnosticProvider"].is_object(),
                    formats: tool.tidies
                        && match &able["documentFormattingProvider"] {
                            Value::Bool(can) => *can,
                            options => options.is_object(),
                        },
                });
                wake();
            }
            (Some(id), None) => {
                let value = message.get("result").cloned();
                let error = message["error"]["message"].as_str().map(str::to_string);
                if let Some(id) = id.as_u64() {
                    let _ = events.send(Incoming::Answer { id, value, error });
                    wake();
                }
            }
            _ => {}
        }
    }
}

fn reply(id: &Value, method: &str, params: &Value) -> Value {
    match method {
        "workspace/configuration" => {
            // One answer for each setting it asks about: there is no preference.
            let count = params["items"].as_array().map_or(0, Vec::len);
            json!({ "jsonrpc": "2.0", "id": id, "result": vec![Value::Null; count] })
        }
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/showMessageRequest"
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
            let server = Server {
                outbox,
                inbox,
                next_id: FIRST_REQUEST,
            };
            (server, Self { sent, say })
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
        listen(
            &crate::tools::TOOLS[0],
            wire.as_slice(),
            &replies,
            &ready,
            &events,
            &wake,
        );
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
