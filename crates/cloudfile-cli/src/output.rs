//! Output conventions: stdout carries results only, diagnostics/progress go to stderr.

use std::io::IsTerminal;

use serde::Serialize;

#[derive(Debug, Clone, Copy)]
pub struct Output {
    pub json: bool,
    pub quiet: bool,
    pub verbose: bool,
    pub progress: bool,
    pub detail: bool,
}

impl Output {
    pub fn new(json: bool, quiet: bool, verbose: bool, no_progress: bool, detail: bool) -> Self {
        let progress = !no_progress && std::io::stderr().is_terminal() && !quiet;
        Self {
            json,
            quiet,
            verbose,
            progress,
            detail,
        }
    }

    /// Print a concise human-readable result line (suppressed by --quiet).
    pub fn line(&self, message: impl AsRef<str>) {
        self.info(message);
    }

    /// Print aligned human-readable key/value rows on stdout.
    pub fn key_values(&self, pairs: &[(&str, String)]) {
        if self.quiet || pairs.is_empty() {
            return;
        }
        let width = pairs
            .iter()
            .map(|(key, _)| key.chars().count())
            .max()
            .unwrap_or(0);
        for (key, value) in pairs {
            let padding = width.saturating_sub(key.chars().count());
            println!("{key}{}  {value}", " ".repeat(padding));
        }
    }

    /// Print an aligned human-readable table on stdout.
    pub fn table(&self, headers: &[&str], rows: &[Vec<String>]) {
        if self.quiet || headers.is_empty() {
            return;
        }
        let columns = headers.len();
        let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
        for row in rows {
            for (index, value) in row.iter().take(columns).enumerate() {
                widths[index] = widths[index].max(value.chars().count());
            }
        }
        let render = |values: &[String]| {
            let mut parts = Vec::with_capacity(columns);
            for (index, width) in widths.iter().enumerate() {
                let value = values.get(index).map(String::as_str).unwrap_or("");
                if index + 1 == columns {
                    parts.push(value.to_owned());
                } else {
                    let padding = width.saturating_sub(value.chars().count());
                    parts.push(format!("{value}{}", " ".repeat(padding + 2)));
                }
            }
            parts.join("").trim_end().to_owned()
        };
        let header_row: Vec<String> = headers.iter().map(|h| (*h).to_owned()).collect();
        println!("{}", render(&header_row));
        for row in rows {
            println!("{}", render(row));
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
        if !self.quiet && !self.json {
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
