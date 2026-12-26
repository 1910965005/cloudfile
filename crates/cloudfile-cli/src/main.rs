#![forbid(unsafe_code)]

use clap::Parser;

#[tokio::main]
async fn main() {
    let cli = cloudfile_cli::args::Cli::parse();
    if let Err(error) = cloudfile_cli::run(cli).await {
        eprintln!("error: {error}");
        std::process::exit(error.exit_code);
    }
}
