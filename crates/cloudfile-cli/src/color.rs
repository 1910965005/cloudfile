//! Terminal color capability detection and minimal ANSI styling.

use std::io::IsTerminal;

use clap::ValueEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorChoice {
    Auto,
    Always,
    Never,
}

pub fn enabled(choice: ColorChoice, tty: bool) -> bool {
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => {
            if !tty {
                return false;
            }
            if std::env::var_os("NO_COLOR").is_some() {
                return false;
            }
            if std::env::var("TERM").is_ok_and(|value| value.eq_ignore_ascii_case("dumb")) {
                return false;
            }
            true
        }
    }
}

pub fn stderr_enabled(choice: ColorChoice) -> bool {
    enabled(choice, std::io::stderr().is_terminal())
}

pub fn stdout_enabled(choice: ColorChoice) -> bool {
    enabled(choice, std::io::stdout().is_terminal())
}

pub const RESET: &str = "\x1b[0m";
pub const RED: &str = "\x1b[31m";
pub const GREEN: &str = "\x1b[32m";
pub const YELLOW: &str = "\x1b[33m";
pub const BLUE: &str = "\x1b[34m";
pub const MAGENTA: &str = "\x1b[35m";
pub const CYAN: &str = "\x1b[36m";
pub const BOLD: &str = "\x1b[1m";
pub const DIM: &str = "\x1b[2m";
pub const RED_BOLD: &str = "\x1b[1;31m";
pub const GREEN_BOLD: &str = "\x1b[1;32m";
pub const YELLOW_BOLD: &str = "\x1b[1;33m";

pub fn paint(text: &str, style: &str, color: bool) -> String {
    if color {
        format!("{style}{text}{RESET}")
    } else {
        text.to_owned()
    }
}
