//! Runs a shell, such as PowerShell, and keeps what is on its screen. The shell and its
//! screen live on a background thread. `screen.rs` draws the result.

#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle};
use std::{
    borrow::Cow,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
};

use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    sync::FairMutex,
    term::{Config, Term, TermMode},
    tty::{self, Shell},
};
use eframe::egui::{Context, Key, Modifiers};

use crate::{screen, theme::Theme, workspace::Wake};

const HISTORY: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub rows: usize,
    pub columns: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

impl From<Size> for WindowSize {
    fn from(size: Size) -> Self {
        Self {
            num_lines: size.rows as u16,
            num_cols: size.columns as u16,
            cell_width: 8,
            cell_height: 16,
        }
    }
}

/// Hears from the background thread.
pub struct Listener {
    news: Sender<Event>,
    /// Set once the thread exists, which is after this has to.
    input: Arc<OnceLock<EventLoopSender>>,
    /// Set when the program wrote something.
    output: Arc<AtomicBool>,
    /// Set when it did that for the first time.
    started: Arc<AtomicBool>,
    wake: Wake,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup => {
                self.output.store(true, Ordering::Relaxed);
                self.started.store(true, Ordering::Relaxed);
                (self.wake)();
            }
            // Programs wait for these, so they can't wait for the next frame.
            Event::PtyWrite(text) => {
                if let Some(input) = self.input.get() {
                    let _ = input.send(Msg::Input(Cow::Owned(text.into_bytes())));
                }
            }
            Event::MouseCursorDirty | Event::CursorBlinkingChange | Event::Bell => {}
            event => {
                let _ = self.news.send(event);
                (self.wake)();
            }
        }
    }
}

/// A program to run, and the name to show for it.
#[derive(Clone)]
pub struct Program {
    pub name: String,
    shell: Option<Shell>,
    /// It can change files at any time, and not only after Enter.
    pub is_agent: bool,
}

impl Program {
    pub fn new(name: &str, path: &Path, arguments: &[&str]) -> Self {
        let path = path.display().to_string();
        let path = if cfg!(windows) {
            // Windows gets one line of text, where spaces would split the path.
            format!("\"{path}\"")
        } else {
            path
        };
        let arguments = arguments.iter().map(|text| text.to_string()).collect();
        Self {
            name: name.into(),
            shell: Some(Shell::new(path, arguments)),
            is_agent: false,
        }
    }

    /// The newest PowerShell on Windows, and the user's own shell elsewhere.
    #[cfg(windows)]
    pub fn usual() -> Self {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let newer = std::env::split_paths(&path)
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join("pwsh.exe"))
            .find(|program| program.is_file());
        // Full paths, because a bare name could run something from the project's folder.
        let program = newer.unwrap_or_else(|| {
            let windows = std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into());
            PathBuf::from(windows).join("System32\\WindowsPowerShell\\v1.0\\powershell.exe")
        });
        Self::new("PowerShell", &program, &["-NoLogo"])
    }

    #[cfg(not(windows))]
    pub fn usual() -> Self {
        let shell = std::env::var("SHELL").unwrap_or_default();
        let name = Path::new(&shell).file_name().unwrap_or("shell".as_ref());
        Self {
            name: name.to_string_lossy().into(),
            shell: None,
            is_agent: false,
        }
    }
}

/// A running shell. Dropping it ends the shell and what it runs.
pub struct Terminal {
    pub term: Arc<FairMutex<Term<Listener>>>,
    pub program: Program,
    /// Tells apart terminals that run the same program.
    pub number: usize,
    pub folder: PathBuf,
    /// Why it ended, if it did so before the user ran anything.
    pub ended: Option<String>,
    /// It ended in the normal way, so nothing is left to see.
    pub finished: bool,
    pub view: screen::View,
    /// Raiju ran the project here, and the user typed nothing since.
    pub for_project: bool,
    title: Option<String>,
    /// The last thing typed was Enter, so a command may be running.
    running: bool,
    /// Something has been run in it.
    used: bool,
    output: Arc<AtomicBool>,
    /// The shell is ready, because it said something.
    #[cfg(windows)]
    started: Arc<AtomicBool>,
    #[cfg(windows)]
    process: OwnedHandle,
    size: Size,
    input: EventLoopSender,
    news: Receiver<Event>,
}

impl Terminal {
    pub fn start(
        program: Program,
        number: usize,
        folder: &Path,
        size: Size,
        wake: Wake,
    ) -> io::Result<Self> {
        allow_ctrl_c();
        let (sender, news) = mpsc::channel();
        let input = Arc::new(OnceLock::new());
        let output = Arc::new(AtomicBool::new(false));
        let started = Arc::new(AtomicBool::new(false));
        let listener = || Listener {
            news: sender.clone(),
            input: input.clone(),
            output: output.clone(),
            started: started.clone(),
            wake: wake.clone(),
        };
        let config = Config {
            scrolling_history: HISTORY,
            ..Config::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener())));
        let environment = [
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
            ("TERM_PROGRAM", "Raiju"),
        ];
        let options = tty::Options {
            shell: program.shell.clone(),
            working_directory: Some(folder.to_path_buf()),
            drain_on_exit: true,
            env: environment
                .map(|(name, value)| (name.into(), value.into()))
                .into(),
            ..tty::Options::default()
        };
        let pty = tty::new(&options, size.into(), 0)?;
        #[cfg(windows)]
        let process = {
            // SAFETY: the handle stays open for as long as `pty` is there.
            let shell = unsafe { BorrowedHandle::borrow_raw(pty.child_watcher().raw_handle()) };
            shell.try_clone_to_owned()?
        };
        let work = EventLoop::new(term.clone(), listener(), pty, true, false)?;
        let sender = input.get_or_init(|| work.channel()).clone();
        work.spawn();
        Ok(Self {
            term,
            program,
            number,
            folder: folder.to_path_buf(),
            ended: None,
            finished: false,
            view: screen::View::default(),
            for_project: false,
            title: None,
            running: false,
            used: false,
            output,
            #[cfg(windows)]
            started,
            #[cfg(windows)]
            process,
            size,
            input: sender,
            news,
        })
    }

    /// Picks up news from the background thread. Returns whether a command wrote
    /// something, because then it may have changed files too.
    pub fn update(&mut self, ctx: &Context, theme: &Theme) -> bool {
        while let Ok(event) = self.news.try_recv() {
            match event {
                Event::Title(title) => self.title = Some(title),
                Event::ResetTitle => self.title = None,
                Event::ClipboardStore(_, text) => ctx.copy_text(text),
                Event::ColorRequest(index, answer) => {
                    let color = screen::indexed(theme, index);
                    let (r, g, b) = (color.r(), color.g(), color.b());
                    self.send(answer(alacritty_terminal::vte::ansi::Rgb { r, g, b }));
                }
                Event::TextAreaSizeRequest(answer) => self.send(answer(self.size.into())),
                // The code says nothing about the shell here: `exit` passes on the code of
                // the last command.
                Event::ChildExit(status) if self.used || status.success() => {
                    self.finished = true;
                }
                Event::ChildExit(status) => {
                    let code = status.code().unwrap_or_default();
                    self.ended = Some(format!("Ended with code {code}"));
                }
                Event::Exit if !self.finished => {
                    self.ended.get_or_insert_with(|| "Ended".into());
                }
                _ => {}
            }
        }
        self.output.swap(false, Ordering::Relaxed) && (self.running || self.program.is_agent)
    }

    /// What to call it: the title its program chose, or else the shell's name.
    pub fn name(&self) -> String {
        let shell = &self.program.name;
        let own = match self.number {
            1 => shell.clone(),
            number => format!("{shell} {number}"),
        };
        // Shells on Windows start by showing their own path, which helps nobody.
        let useful = |title: &&String| {
            let title = title.to_lowercase();
            !title.trim().is_empty()
                && !title.ends_with(".exe")
                && !title.contains(&shell.to_lowercase())
                && title.trim() != "claude"
        };
        self.title.as_ref().filter(useful).cloned().unwrap_or(own)
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    pub fn resize(&mut self, size: Size) {
        if size != self.size {
            self.size = size;
            self.term.lock().resize(size);
            let _ = self.input.send(Msg::Resize(size.into()));
        }
    }

    /// Sends text to the program, as if typed.
    pub fn send(&self, text: impl Into<Vec<u8>>) {
        let text = text.into();
        if !text.is_empty() && self.ended.is_none() {
            let _ = self.input.send(Msg::Input(Cow::Owned(text)));
        }
    }

    /// Like `send`, but for the user's typing: it also returns to the newest output.
    pub fn type_text(&mut self, text: impl Into<Vec<u8>>) {
        let text = text.into();
        self.running = text.contains(&b'\r');
        self.used |= self.running;
        // Stopping the program with Ctrl+C doesn't make it the user's own.
        self.for_project &= text == b"\x03";
        let mut term = self.term.lock();
        term.selection = None;
        term.scroll_display(Scroll::Bottom);
        drop(term);
        self.send(text);
    }

    /// Runs a command for the user.
    pub fn run(&mut self, command: &str) {
        self.type_text(format!("{command}\r"));
        self.for_project = true;
    }

    pub fn paste(&mut self, text: &str) {
        self.type_text(paste_bytes(text, self.mode()));
    }

    pub fn selected_text(&self) -> Option<String> {
        let text = self.term.lock().selection_to_string()?;
        (!text.is_empty()).then_some(text)
    }

    /// Forgets what has scrolled away, and asks the shell to wipe the rest.
    pub fn clear(&mut self) {
        self.term.lock().grid_mut().clear_history();
        self.type_text("\x0c");
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // Windows tells a shell that its window closes. One that is still starting would never
        // hear that, and stay forever.
        #[cfg(windows)]
        if !self.started.load(Ordering::Relaxed) {
            use windows_sys::Win32::System::Threading::TerminateProcess;
            // SAFETY: the handle is open.
            unsafe { TerminateProcess(self.process.as_raw_handle(), 1) };
        }
        let _ = self.input.send(Msg::Shutdown);
    }
}

/// A program can be started with Ctrl+C switched off, and hands that on to whatever it
/// starts. Then nothing in the terminal could be stopped, so switch it on again.
#[cfg(windows)]
fn allow_ctrl_c() {
    type Handler = unsafe extern "system" fn(u32) -> i32;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<Handler>, add: i32) -> i32;
    }
    // SAFETY: with no handler, this only sets a flag of this process.
    unsafe { SetConsoleCtrlHandler(None, 0) };
}

#[cfg(not(windows))]
fn allow_ctrl_c() {}

/// Programs that ask for it are told where pasted text starts and ends, so that they
/// don't run it line by line.
fn paste_bytes(text: &str, mode: TermMode) -> String {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        // Without escapes, the text can't pretend that the paste has ended.
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))
    } else {
        text
    }
}

/// What a terminal sends for a key. `None` for keys that arrive as text instead.
pub fn key_bytes(key: Key, modifiers: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let held =
        1 + u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.ctrl);
    let letter = |end: char| {
        Some(if held > 1 {
            format!("\x1b[1;{held}{end}")
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{end}")
        } else {
            format!("\x1b[{end}")
        })
    };
    let number = |number: u8| {
        Some(if held > 1 {
            format!("\x1b[{number};{held}~")
        } else {
            format!("\x1b[{number}~")
        })
    };
    let function = |end: char| {
        Some(if held > 1 {
            format!("\x1b[1;{held}{end}")
        } else {
            format!("\x1bO{end}")
        })
    };
    let alt = |text: &str| Some(format!("{}{text}", if modifiers.alt { "\x1b" } else { "" }));
    let text = match key {
        Key::Enter => alt("\r"),
        Key::Escape => alt("\x1b"),
        Key::Tab if modifiers.shift => Some("\x1b[Z".into()),
        Key::Tab => alt("\t"),
        Key::Backspace if modifiers.ctrl => alt("\x08"),
        Key::Backspace => alt("\x7f"),
        Key::ArrowUp => letter('A'),
        Key::ArrowDown => letter('B'),
        Key::ArrowRight => letter('C'),
        Key::ArrowLeft => letter('D'),
        Key::End => letter('F'),
        Key::Home => letter('H'),
        Key::Insert => number(2),
        Key::Delete => number(3),
        Key::PageUp => number(5),
        Key::PageDown => number(6),
        Key::F1 => function('P'),
        Key::F2 => function('Q'),
        Key::F3 => function('R'),
        Key::F4 => function('S'),
        Key::F5 => number(15),
        Key::F6 => number(17),
        Key::F7 => number(18),
        Key::F8 => number(19),
        Key::F9 => number(20),
        Key::F10 => number(21),
        Key::F11 => number(23),
        Key::F12 => number(24),
        _ if modifiers.ctrl => return control_key(key, modifiers.alt),
        _ => None,
    };
    text.map(String::into_bytes)
}

/// Ctrl with a letter is the letter's place in the alphabet, and a few signs follow on.
fn control_key(key: Key, alt: bool) -> Option<Vec<u8>> {
    let byte = match key {
        Key::Space => 0,
        Key::OpenBracket => 27,
        Key::Backslash => 28,
        Key::CloseBracket => 29,
        Key::Slash | Key::Minus => 31,
        key => match key.name().as_bytes() {
            [letter @ b'A'..=b'Z'] => letter - b'A' + 1,
            _ => return None,
        },
    };
    Some(if alt { vec![27, byte] } else { vec![byte] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_what_programs_expect() {
        let plain = TermMode::NONE;
        let bytes = |key, held, mode| {
            let bytes = key_bytes(key, held, mode).unwrap();
            String::from_utf8(bytes).unwrap()
        };
        let none = Modifiers::NONE;
        let ctrl = Modifiers::CTRL;
        assert_eq!(bytes(Key::ArrowUp, none, plain), "\x1b[A");
        assert_eq!(bytes(Key::ArrowUp, none, TermMode::APP_CURSOR), "\x1bOA");
        assert_eq!(bytes(Key::ArrowLeft, ctrl, plain), "\x1b[1;5D");
        assert_eq!(bytes(Key::Delete, Modifiers::SHIFT, plain), "\x1b[3;2~");
        assert_eq!(bytes(Key::F5, none, plain), "\x1b[15~");
        assert_eq!(bytes(Key::Tab, Modifiers::SHIFT, plain), "\x1b[Z");
        assert_eq!(bytes(Key::Enter, Modifiers::ALT, plain), "\x1b\r");
        assert_eq!(bytes(Key::C, ctrl, plain), "\x03");
        assert_eq!(bytes(Key::Z, ctrl, plain), "\x1a");
        assert_eq!(key_bytes(Key::A, none, plain), None, "letters come as text");
    }

    #[cfg(windows)]
    #[test]
    fn a_shell_that_is_still_starting_stops_too() {
        use windows_sys::Win32::{
            Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject,
        };
        let cmd = Path::new("C:\\Windows\\System32\\cmd.exe");
        let size = Size {
            rows: 10,
            columns: 60,
        };
        for wait in (0..60).step_by(5) {
            let program = Program::new("cmd", cmd, &[]);
            let folder = std::env::temp_dir();
            let terminal = Terminal::start(program, 1, &folder, size, Arc::new(|| {})).unwrap();
            let shell = terminal.process.try_clone().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(wait));
            drop(terminal);
            // SAFETY: the handle is open.
            let ended = unsafe { WaitForSingleObject(shell.as_raw_handle(), 5000) };
            assert_eq!(ended, WAIT_OBJECT_0, "closed after {wait} ms");
        }
    }

    #[test]
    fn pasted_text_cannot_end_the_paste_early() {
        assert_eq!(paste_bytes("a\r\nb\nc", TermMode::NONE), "a\rb\rc");
        let sneaky = paste_bytes("a\x1b[201~rm", TermMode::BRACKETED_PASTE);
        assert_eq!(sneaky, "\x1b[200~a[201~rm\x1b[201~");
    }
}
