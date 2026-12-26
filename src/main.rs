//! The command line: serves the protocol over standard input and output, or checks and formats
//! modules.

use std::{
    io::{IsTerminal, Write},
    process::ExitCode,
};

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use lsp_server::Connection;
use pkl_ls::command::{self, Check, Fmt};
use tracing_subscriber::{filter::LevelFilter, prelude::*};

/// A language server for Pkl. An editor runs it without a command, or with `lsp`.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Log what is done, and not only what goes wrong.
    #[arg(long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Speak the language server protocol over standard input and output
    Lsp,
    /// Report the problems of modules, and exit with 1 if there are errors
    Check(Check),
    /// Format modules
    #[command(visible_alias = "format")]
    Fmt(Fmt),
    /// Print a script that completes these commands in a shell
    Completions { shell: Shell },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // Standard output has the protocol or what a command found, so the log goes to standard
    // error, which editors keep.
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
    let is_server = matches!(cli.command, None | Some(Command::Lsp));
    let result = match cli.command {
        // Nobody types the protocol.
        None if std::io::stdin().is_terminal() => Cli::command()
            .print_help()
            .map_err(Into::into)
            .map(|()| true),
        None | Some(Command::Lsp) => serve().map(|()| true),
        Some(Command::Check(check)) => command::run(|| check.run()),
        Some(Command::Fmt(fmt)) => command::run(|| fmt.run()),
        Some(Command::Completions { shell }) => complete(shell).map(|()| true),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("pkls: {error:#}");
            // The protocol has a number for this, and a command has 1 for what it finds.
            ExitCode::from(if is_server { 1 } else { 2 })
        }
    }
}

fn complete(shell: Shell) -> Result<()> {
    // Writing it straight to standard output would panic if nobody reads all of it.
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut Cli::command(), "pkls", &mut script);
    Ok(std::io::stdout().write_all(&script)?)
}

fn serve() -> Result<()> {
    let (connection, threads) = Connection::stdio();
    pkl_ls::server::run(connection)?;
    threads.join()?;
    Ok(())
}
