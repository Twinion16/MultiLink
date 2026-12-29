use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};
use multilink_proto::{Psk, generate_static_keypair};
use multilink_server::config::Settings;
use multilink_server::keys::{encode_key, write_secret};

/// MultiLink aggregation server.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server until it is stopped (Linux, needs CAP_NET_ADMIN).
    Run { config: PathBuf },
    /// Check a configuration file and its key files without starting.
    Check { config: PathBuf },
    /// Create a private key file and print the matching public key.
    NewKey { file: PathBuf },
    /// Create a pre-shared key file.
    NewPsk { file: PathBuf },
}

fn main() -> ExitCode {
    match execute(Arguments::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn execute(command: Command) -> Result<()> {
    match command {
        Command::Run { config } => run(Settings::load(&config)?),
        Command::Check { config } => {
            let settings = Settings::load(&config)?;
            println!(
                "configuration is valid, clients: {}",
                settings.client_names.len()
            );
            Ok(())
        }
        Command::NewKey { file } => {
            let pair = generate_static_keypair()?;
            write_secret(&file, pair.private.as_bytes())?;
            println!("{}", *encode_key(pair.public.as_bytes()));
            Ok(())
        }
        Command::NewPsk { file } => write_secret(&file, Psk::generate()?.as_bytes()),
    }
}

#[cfg(target_os = "linux")]
fn run(settings: Settings) -> Result<()> {
    multilink_server::linux::run(settings)
}

#[cfg(not(target_os = "linux"))]
fn run(_settings: Settings) -> Result<()> {
    anyhow::bail!("the server runs on Linux only")
}
