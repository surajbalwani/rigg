//! Terminal output helpers: colors and the single-line progress display.

use std::io::{IsTerminal, Write};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[cfg(windows)]
fn enable_vt() {
    unsafe extern "system" {
        fn GetStdHandle(which: u32) -> isize;
        fn GetConsoleMode(h: isize, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: isize, mode: u32) -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    // SAFETY: plain console-mode query/update on the process's own stdout handle.
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0u32;
        if GetConsoleMode(h, &mut mode) != 0 {
            SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }
    }
}

/// Write to stdout (flushing) and end the process quietly when the pipe is closed: a reader
/// that stops early (`| head`, `| Select-Object -First 1`) is not an error. Any other write
/// failure is reported and exits 1.
pub fn write_out(args: std::fmt::Arguments<'_>, newline: bool) {
    let mut out = std::io::stdout().lock();
    let r = out
        .write_fmt(args)
        .and_then(|()| {
            if newline {
                out.write_all(
                    b"
",
                )
            } else {
                Ok(())
            }
        })
        .and_then(|()| out.flush());
    if let Err(e) = r {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            std::process::exit(0);
        }
        let _ = writeln!(std::io::stderr(), "rigg: cannot write to stdout: {e}");
        std::process::exit(1);
    }
}

/// Colors only when stdout is a terminal and `NO_COLOR` is unset.
pub fn color_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
        #[cfg(windows)]
        if on {
            enable_vt();
        }
        on
    })
}

fn paint(code: &str, s: &str) -> String {
    if color_enabled() {
        format!("\x1b[{code}m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

pub fn green(s: &str) -> String {
    paint("32", s)
}
pub fn yellow(s: &str) -> String {
    paint("33", s)
}
pub fn red(s: &str) -> String {
    paint("31", s)
}
pub fn dim(s: &str) -> String {
    paint("2", s)
}

/// A single updating line on stderr (`\r` rewrite, throttled to ~10 updates/s).
/// When stderr is not a terminal only forced updates are printed, one per line.
pub struct ProgressLine {
    tty: bool,
    last: Option<Instant>,
    open: bool,
    width: usize,
}

impl ProgressLine {
    pub fn new() -> Self {
        ProgressLine {
            tty: std::io::stderr().is_terminal(),
            last: None,
            open: false,
            width: 0,
        }
    }

    /// Show `text`. Unforced updates arriving within 100 ms of the previous one are dropped.
    pub fn set(&mut self, text: &str, force: bool) {
        if !force
            && self
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_millis(100))
        {
            return;
        }
        self.last = Some(Instant::now());
        let mut err = std::io::stderr().lock();
        if self.tty {
            let len = text.chars().count();
            let pad = self.width.saturating_sub(len);
            let _ = write!(err, "\r{text}{}", " ".repeat(pad));
            let _ = err.flush();
            self.width = self.width.max(len);
            self.open = true;
        } else if force {
            let _ = writeln!(err, "{text}");
        }
    }

    /// End the line with a newline (if one is open).
    pub fn finish(&mut self) {
        if self.tty && self.open {
            eprintln!();
        }
        self.open = false;
        self.width = 0;
    }
}
