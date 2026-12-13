//! Reading a secret from the terminal without echoing it.
//!
//! In a terminal the input is read in raw mode, key by key, and nothing is
//! drawn (not even asterisks, which reveal the length). When standard input
//! is not a terminal (a pipe from a password manager), one line is read.
//! The secret never goes through process arguments or temporary files.

use std::io::{self, BufRead, IsTerminal, Write};

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal;

/// Restores the terminal even on early return or panic.
struct RawMode;

impl RawMode {
    fn enable() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

/// Prints `prompt` to standard error and reads a hidden line. `Ok(None)`
/// when cancelled (Esc, Ctrl-C, Ctrl-D on an empty line, end of input).
pub fn read_hidden(prompt: &str) -> io::Result<Option<String>> {
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        let mut line = String::new();
        let read = stdin.lock().read_line(&mut line)?;
        return Ok((read > 0).then(|| line.trim_end_matches(['\r', '\n']).to_owned()));
    }
    let mut err = io::stderr();
    write!(err, "{prompt}")?;
    err.flush()?;
    let mut text = String::new();
    let answer = {
        let _raw = RawMode::enable()?;
        loop {
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind == KeyEventKind::Release {
                continue;
            }
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            match key.code {
                KeyCode::Enter => break Some(std::mem::take(&mut text)),
                KeyCode::Esc => break None,
                KeyCode::Char('c') if ctrl => break None,
                KeyCode::Char('d') if ctrl && text.is_empty() => break None,
                KeyCode::Char('u') if ctrl => text.clear(),
                KeyCode::Backspace => {
                    text.pop();
                }
                KeyCode::Char(c) if !ctrl && text.len() < 1024 => text.push(c),
                _ => {}
            }
        }
    };
    writeln!(err)?;
    Ok(answer)
}
