use std::io::{BufRead, IsTerminal, Write};
#[cfg(unix)]
use std::sync::atomic::AtomicBool;
#[cfg(windows)]
use std::sync::atomic::AtomicU64;
use std::sync::{Once, atomic::Ordering};

use hoplix_core::{BoxFuture, PromptRequest, Prompter, shown_name};

// Constants

pub const REPEATED: &str = "The server did not accept the answer and asks again.";
#[cfg(unix)]
const EXIT_INTERRUPTED: i32 = 130;
#[cfg(unix)]
const EXIT_TERMINATED: i32 = 143;

// Types

pub struct TerminalPrompter;

// Prompting

impl Prompter for TerminalPrompter {
    fn answer(&self, request: PromptRequest) -> BoxFuture<'_, Option<Vec<String>>> {
        Box::pin(async move {
            watch_signals();
            tokio::task::spawn_blocking(move || ask(&request))
                .await
                .ok()
                .flatten()
        })
    }
}

/// Lets a command that stops cleanly on Ctrl+C (such as `watch`) keep the interrupt for itself
/// once a prompt has installed its signal handlers; during a prompt Ctrl+C still ends the program.
pub fn caller_handles_interrupt() {
    #[cfg(unix)]
    CALLER_HANDLES_INTERRUPT.store(true, Ordering::SeqCst);
}

pub fn is_available() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

pub fn heading(request: &PromptRequest) -> Vec<String> {
    let host = shown_name(&request.host);
    let mut lines = vec![if request.jump {
        format!("The jump host {host} asks:")
    } else {
        format!("{host} asks:")
    }];
    if request.repeated {
        lines.push(REPEATED.to_string());
    }
    lines.extend(
        [&request.name, &request.instruction]
            .into_iter()
            .filter(|text| !text.is_empty())
            .cloned(),
    );
    lines
}

fn label(text: &str) -> String {
    if text.is_empty() {
        "> ".to_string()
    } else if text.ends_with(char::is_whitespace) {
        text.to_string()
    } else {
        format!("{text} ")
    }
}

fn ask(request: &PromptRequest) -> Option<Vec<String>> {
    if !is_available() {
        return None;
    }
    let _asking = Asking::start();
    let mut output = std::io::stderr();
    for line in heading(request) {
        let _ = writeln!(output, "{line}");
    }
    let mut answers = Vec::with_capacity(request.fields.len());
    for field in &request.fields {
        let label = label(&field.text);
        let answer = if field.echo {
            show_label(&mut output, &label);
            read_line()
        } else {
            let echo = Echo::hide();
            show_label(&mut output, &label);
            let answer = read_line();
            drop(echo);
            if !at_line_start() {
                let _ = writeln!(output);
            }
            answer
        };
        answers.push(answer?);
    }
    Some(answers)
}

fn show_label(output: &mut impl Write, label: &str) {
    let _ = write!(output, "{label}");
    let _ = output.flush();
}

fn read_line() -> Option<String> {
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim_end_matches(['\n', '\r']).to_string()),
    }
}

// Echo

struct Echo {
    hidden: bool,
}

impl Drop for Echo {
    fn drop(&mut self) {
        if self.hidden {
            show_input();
        }
    }
}

#[cfg(unix)]
static HIDDEN: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
static ASKING: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
static CALLER_HANDLES_INTERRUPT: AtomicBool = AtomicBool::new(false);

struct Asking;

impl Asking {
    fn start() -> Self {
        #[cfg(unix)]
        ASKING.store(true, Ordering::SeqCst);
        Self
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        #[cfg(unix)]
        ASKING.store(false, Ordering::SeqCst);
    }
}

#[cfg(unix)]
impl Echo {
    fn hide() -> Self {
        HIDDEN.store(true, Ordering::SeqCst);
        let hidden = stty("-echo");
        if !hidden {
            HIDDEN.store(false, Ordering::SeqCst);
        }
        Self { hidden }
    }
}

#[cfg(unix)]
fn stty(setting: &str) -> bool {
    std::process::Command::new("stty")
        .arg(setting)
        .stdin(std::process::Stdio::inherit())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(unix)]
fn show_input() {
    if HIDDEN.swap(false, Ordering::SeqCst) {
        stty("echo");
    }
}

#[cfg(unix)]
fn watch_signals() {
    use tokio::signal::unix::{SignalKind, signal};
    static WATCHING: Once = Once::new();
    WATCHING.call_once(|| {
        for (kind, code) in [
            (SignalKind::interrupt(), EXIT_INTERRUPTED),
            (SignalKind::terminate(), EXIT_TERMINATED),
        ] {
            let Ok(mut stream) = signal(kind) else {
                continue;
            };
            tokio::spawn(async move {
                while stream.recv().await.is_some() {
                    if code == EXIT_INTERRUPTED
                        && CALLER_HANDLES_INTERRUPT.load(Ordering::SeqCst)
                        && !ASKING.load(Ordering::SeqCst)
                    {
                        continue;
                    }
                    show_input();
                    eprintln!();
                    std::process::exit(code);
                }
            });
        }
    });
}

#[cfg(unix)]
fn at_line_start() -> bool {
    false
}

#[cfg(windows)]
const NO_MODE: u64 = u64::MAX;

#[cfg(windows)]
static SAVED_MODE: AtomicU64 = AtomicU64::new(NO_MODE);

#[cfg(windows)]
#[allow(unsafe_code)]
impl Echo {
    fn hide() -> Self {
        use windows_sys::Win32::System::Console::{
            ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
        };
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        let mut mode = 0;
        if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
            return Self { hidden: false };
        }
        let original = visible_mode(mode);
        SAVED_MODE.store(u64::from(original), Ordering::SeqCst);
        if unsafe { SetConsoleMode(handle, original & !ENABLE_ECHO_INPUT) } == 0 {
            SAVED_MODE.store(NO_MODE, Ordering::SeqCst);
            return Self { hidden: false };
        }
        Self { hidden: true }
    }
}

#[cfg(windows)]
fn visible_mode(mode: u32) -> u32 {
    use windows_sys::Win32::System::Console::{ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT};
    if mode & ENABLE_LINE_INPUT == 0 {
        mode
    } else {
        mode | ENABLE_ECHO_INPUT
    }
}

#[cfg(windows)]
fn take_saved_mode() -> Option<u32> {
    u32::try_from(SAVED_MODE.swap(NO_MODE, Ordering::SeqCst)).ok()
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn show_input() {
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode};
    if let Some(mode) = take_saved_mode() {
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        unsafe { SetConsoleMode(handle, mode) };
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn watch_signals() {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    static WATCHING: Once = Once::new();
    WATCHING.call_once(|| {
        unsafe { SetConsoleCtrlHandler(Some(on_console_event), 1) };
    });
}

#[cfg(windows)]
extern "system" fn on_console_event(_event: u32) -> windows_sys::core::BOOL {
    show_input();
    0
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn at_line_start() -> bool {
    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo, GetStdHandle, STD_ERROR_HANDLE,
    };
    let handle = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
    let read = unsafe { GetConsoleScreenBufferInfo(handle, &mut info) };
    read != 0 && info.dwCursorPosition.X == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoplix_core::PromptField;

    #[test]
    fn headings_name_the_host_and_the_server_text() {
        let mut request = PromptRequest {
            host: "demo@example.test".to_string(),
            jump: false,
            name: String::new(),
            instruction: "Enter the code from your app".to_string(),
            fields: vec![PromptField {
                text: "Code:".to_string(),
                echo: false,
            }],
            repeated: false,
        };
        assert_eq!(
            heading(&request),
            ["demo@example.test asks:", "Enter the code from your app"]
        );
        request.jump = true;
        request.name = "otp".to_string();
        assert_eq!(
            heading(&request)[0],
            "The jump host demo@example.test asks:"
        );
        assert_eq!(heading(&request).len(), 3);
        assert!(!heading(&request).iter().any(|line| line == REPEATED));
    }

    #[test]
    fn headings_show_the_host_without_control_characters() {
        let mut request = PromptRequest {
            host: "demo\u{1b}]52;c;YQ==\u{7}@ex\u{202e}ample.test".to_string(),
            jump: false,
            name: String::new(),
            instruction: String::new(),
            fields: Vec::new(),
            repeated: false,
        };
        let shown = r"demo\u{1b}]52;c;YQ==\u{7}@example.test";
        assert_eq!(heading(&request), [format!("{shown} asks:")]);
        request.jump = true;
        assert_eq!(heading(&request), [format!("The jump host {shown} asks:")]);
    }

    #[test]
    fn repeated_rounds_say_the_answer_was_not_accepted() {
        let request = PromptRequest {
            host: "demo@example.test".to_string(),
            jump: false,
            name: String::new(),
            instruction: String::new(),
            fields: vec![PromptField {
                text: "Password:".to_string(),
                echo: false,
            }],
            repeated: true,
        };
        assert_eq!(
            heading(&request),
            [
                "demo@example.test asks:",
                "The server did not accept the answer and asks again."
            ]
        );
    }

    #[test]
    fn labels_end_with_one_space() {
        assert_eq!(label(""), "> ");
        assert_eq!(label("Code:"), "Code: ");
        assert_eq!(label("Verification code: "), "Verification code: ");
    }

    #[cfg(windows)]
    #[test]
    fn hidden_input_restores_echo_even_if_it_was_already_off() {
        use windows_sys::Win32::System::Console::{ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT};
        let broken = 0x1f3;
        assert_eq!(broken & ENABLE_ECHO_INPUT, 0);
        assert_eq!(visible_mode(broken), 0x1f7);
        assert_eq!(visible_mode(0x1f7), 0x1f7);
        let raw = 0x1f1;
        assert_eq!(raw & ENABLE_LINE_INPUT, 0);
        assert_eq!(visible_mode(raw), raw);
    }

    #[cfg(windows)]
    #[test]
    fn the_saved_mode_is_restored_only_once() {
        SAVED_MODE.store(0x1f7, Ordering::SeqCst);
        assert_eq!(take_saved_mode(), Some(0x1f7));
        assert_eq!(take_saved_mode(), None);
        show_input();
        assert_eq!(take_saved_mode(), None);
    }
}
