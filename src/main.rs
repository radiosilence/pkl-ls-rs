//! The command line: serves the protocol over standard input and output.

use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use lsp_server::Connection;
use tracing_subscriber::{filter::LevelFilter, prelude::*};

/// Runs a language server for Pkl that speaks over standard input and output.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Log what is done, and not only what goes wrong.
    #[arg(long)]
    verbose: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // The protocol has standard output, so the log goes to standard error, which editors keep.
    let log = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .without_time()
        .with_filter(if cli.verbose {
            LevelFilter::DEBUG
        } else {
            LevelFilter::WARN
        });
    tracing_subscriber::registry().with(log).init();
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pkl-ls-rs: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<()> {
    let (connection, threads) = Connection::stdio();
    pkl_ls::server::run(connection)?;
    threads.join()?;
    Ok(())
}
