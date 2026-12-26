//! Output conventions: stdout carries results only, diagnostics/progress go to stderr.

use std::io::IsTerminal;

use serde::Serialize;

#[derive(Debug, Clone, Copy)]
pub struct Output {
    pub json: bool,
    pub quiet: bool,
    pub verbose: bool,
    pub progress: bool,
}

impl Output {
    pub fn new(json: bool, quiet: bool, verbose: bool, no_progress: bool) -> Self {
        let progress = !no_progress && std::io::stderr().is_terminal() && !quiet;
        Self {
            json,
            quiet,
            verbose,
            progress,
        }
    }

    pub fn print_json(&self, value: &impl Serialize) {
        match serde_json::to_string_pretty(value) {
            Ok(text) => println!("{text}"),
            Err(error) => eprintln!("error: failed to serialize JSON output: {error}"),
        }
    }

    /// Print one TSV row for table-oriented list commands.
    pub fn row(&self, fields: &[String]) {
        println!(
            "{}",
            fields
                .iter()
                .map(|field| sanitize_tsv(field))
                .collect::<Vec<_>>()
                .join("\t")
        );
    }

    /// Print a human-readable action result on stdout (suppressed by --quiet).
    pub fn info(&self, message: impl AsRef<str>) {
        if !self.quiet {
            println!("{}", message.as_ref());
        }
    }

    /// Diagnostic note on stderr (suppressed by --quiet).
    pub fn note(&self, message: impl AsRef<str>) {
        if !self.quiet {
            eprintln!("{}", message.as_ref());
        }
    }

    /// Verbose diagnostics on stderr.
    pub fn debug(&self, message: impl AsRef<str>) {
        if self.verbose && !self.quiet {
            eprintln!("debug: {}", message.as_ref());
        }
    }

    /// Progress output on stderr (only when interactive and not disabled).
    pub fn progress(&self, message: impl AsRef<str>) {
        if self.progress {
            eprintln!("{}", message.as_ref());
        }
    }

    /// Emit either JSON (when --json) or a TSV row.
    pub fn emit_list(&self, value: &impl Serialize, rows: Vec<Vec<String>>) {
        if self.json {
            self.print_json(value);
        } else {
            for row in rows {
                self.row(&row);
            }
        }
    }

    pub fn emit_value(&self, value: &impl Serialize, human: Option<String>) {
        if self.json {
            self.print_json(value);
        } else if let Some(human) = human {
            self.info(human);
        }
    }
}

fn sanitize_tsv(value: &str) -> String {
    value.replace(['\t', '\n', '\r'], " ").trim().to_owned()
}
