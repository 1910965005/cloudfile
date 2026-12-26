#![forbid(unsafe_code)]

use clap::Parser;

#[tokio::main]
async fn main() {
    let cli = match cloudfile_cli::args::Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let _ = error.print();
            std::process::exit(error.exit_code());
        }
    };
    let color = cloudfile_cli::color::stderr_enabled(cli.global.effective_color());
    if let Err(error) = cloudfile_cli::run(cli).await {
        eprintln!("{}", cloudfile_cli::error::format_error(&error, color));
        std::process::exit(error.exit_code);
    }
}
