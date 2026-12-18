//! Runs one command for the agent and keeps its output. When the command ends, or is
//! stopped, everything that it started stops too.

use std::{
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{tools::quiet, workspace::Wake};

const LONGEST: Duration = Duration::from_secs(600);
/// How much output to keep from the start, and from the end.
const KEPT: (usize, usize) = (8_000, 24_000);

pub struct Shell {
    done: Receiver<Result<Finished, String>>,
    stop: Arc<AtomicBool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    /// `None` if it was stopped for taking too long.
    pub code: Option<i32>,
    pub output: String,
}

impl Shell {
    pub fn start(command: &str, folder: &Path, wake: Wake) -> Self {
        let (sender, done) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let mut program = program(command);
        program
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let stopped = stop.clone();
        thread::spawn(move || {
            let _ = sender.send(run(program, &stopped));
            wake();
        });
        Self { done, stop }
    }

    /// `None` while it is still running.
    pub fn finished(&self) -> Option<Result<Finished, String>> {
        match self.done.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("The command broke off".into())),
        }
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(windows)]
fn program(command: &str) -> Command {
    let mut program = quiet(Path::new("powershell"));
    let script = format!(
        "$ProgressPreference='SilentlyContinue'\n\
         [Console]::OutputEncoding=[Text.Encoding]::UTF8\n\
         {command}\n\
         $raiju=$?\n\
         if ($null -ne $LASTEXITCODE) {{ exit $LASTEXITCODE }} elseif (-not $raiju) {{ exit 1 }}"
    );
    program.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    program
}

#[cfg(not(windows))]
fn program(command: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut program = quiet(Path::new("sh"));
    program.args(["-c", command]).process_group(0);
    program
}

fn run(mut program: Command, stop: &AtomicBool) -> Result<Finished, String> {
    let mut child = program.spawn().map_err(|error| error.to_string())?;
    let family = match Family::of(&child) {
        Ok(family) => family,
        Err(error) => {
            let _ = child.kill();
            return Err(error.to_string());
        }
    };
    let output = Arc::new(Mutex::new(Output::default()));
    let streams: [Option<Box<dyn Read + Send>>; 2] = [
        child.stdout.take().map(|it| Box::new(it) as _),
        child.stderr.take().map(|it| Box::new(it) as _),
    ];
    let readers = streams.into_iter().flatten().map(|mut stream| {
        let output = output.clone();
        thread::spawn(move || {
            let mut buffer = [0; 8_192];
            while let Ok(count @ 1..) = stream.read(&mut buffer) {
                if let Ok(mut output) = output.lock() {
                    output.add(&buffer[..count]);
                }
            }
        })
    });
    let readers: Vec<_> = readers.collect();
    let began = Instant::now();
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status.code().unwrap_or(-1)),
            Ok(None) if stop.load(Ordering::Relaxed) || began.elapsed() > LONGEST => break None,
            Ok(None) => thread::sleep(Duration::from_millis(30)),
            Err(error) => return Err(error.to_string()),
        }
    };
    // Programs that it left behind would also keep the output open.
    drop(family);
    let _ = child.wait();
    for reader in readers {
        let _ = reader.join();
    }
    let output = output.lock().map(|it| it.text()).unwrap_or_default();
    Ok(Finished { code, output })
}

#[derive(Default)]
struct Output {
    start: Vec<u8>,
    end: Vec<u8>,
    left_out: usize,
}

impl Output {
    fn add(&mut self, bytes: &[u8]) {
        let room = KEPT.0.saturating_sub(self.start.len()).min(bytes.len());
        self.start.extend(&bytes[..room]);
        self.end.extend(&bytes[room..]);
        if self.end.len() > 2 * KEPT.1 {
            self.shorten();
        }
    }

    fn shorten(&mut self) {
        let extra = self.end.len().saturating_sub(KEPT.1);
        self.end.drain(..extra);
        self.left_out += extra;
    }

    fn text(&self) -> String {
        let mut end = Self {
            end: self.end.clone(),
            left_out: self.left_out,
            ..Self::default()
        };
        end.shorten();
        let mut bytes = self.start.clone();
        if end.left_out > 0 {
            let note = format!("\n[… {} bytes left out …]\n", end.left_out);
            bytes.extend(note.as_bytes());
        }
        bytes.extend(&end.end);
        let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        text.trim_end().to_string()
    }
}

/// A program and everything it starts. They all stop when this is dropped, and also when
/// Raiju itself stops in any way.
#[cfg(windows)]
struct Family(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Family {
    fn of(child: &Child) -> std::io::Result<Self> {
        use std::{io::Error, os::windows::io::AsRawHandle, ptr::null};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        // SAFETY: the handles are open, and the size is that of the value pointed to.
        unsafe {
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return Err(Error::last_os_error());
            }
            let family = Self(job);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            );
            if set == 0 || AssignProcessToJobObject(job, child.as_raw_handle()) == 0 {
                return Err(Error::last_os_error());
            }
            Ok(family)
        }
    }
}

#[cfg(windows)]
impl Drop for Family {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and nothing uses it after this.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(not(windows))]
struct Family(u32);

#[cfg(not(windows))]
impl Family {
    fn of(child: &Child) -> std::io::Result<Self> {
        Ok(Self(child.id()))
    }
}

#[cfg(not(windows))]
impl Drop for Family {
    fn drop(&mut self) {
        let group = format!("-{}", self.0);
        let _ = quiet(Path::new("kill"))
            .args(["-KILL", "--", &group])
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_output_keeps_both_ends() {
        let mut output = Output::default();
        output.add(b"first ");
        for _ in 0..20_000 {
            output.add(b"0123456789");
        }
        output.add(b" last\r\n");
        let text = output.text();
        assert!(text.starts_with("first 0") && text.ends_with(" last"));
        assert!(text.contains("bytes left out") && text.len() < 33_000);
    }
}
