use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use multilink_client::config::Settings;
use multilink_client::keys::{Secret, write_secret};
use multilink_proto::generate_static_keypair;
use multilink_proto::key_text::{decode_key, encode_key};
use zeroize::Zeroizing;

/// MultiLink background service for Windows.
///
/// It is not installed by this program. Use `multilink` to control it.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run without an adapter and without changing anything in Windows. The
    /// client really connects to the configured server. Control it with
    /// `multilink --simulation`.
    Simulate { config: PathBuf },
    /// Check a client configuration and its key files.
    Check { config: PathBuf },
    /// Create a private key file for this computer and print the matching
    /// public key, which the server configuration needs.
    NewKey { file: PathBuf },
    /// Read the pre-shared key of the server from the standard input and store
    /// it encrypted for this computer.
    ImportPsk { file: PathBuf },
    /// Started by Windows only.
    #[cfg(all(windows, target_arch = "x86_64", feature = "network-writer"))]
    Service,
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
        Command::Simulate { config } => simulate(config),
        Command::Check { config } => {
            let settings = Settings::load(&config)?;
            println!(
                "the configuration is valid, networks: {}",
                settings.paths.len()
            );
            Ok(())
        }
        Command::NewKey { file } => {
            let pair = generate_static_keypair()?;
            write_secret(&file, Secret::PrivateKey, pair.private.as_bytes())?;
            println!("{}", *encode_key(pair.public.as_bytes()));
            Ok(())
        }
        Command::ImportPsk { file } => {
            let mut text = Zeroizing::new(String::new());
            io::stdin().read_line(&mut text)?;
            let key = decode_key(text.trim()).context("the pre-shared key")?;
            write_secret(&file, Secret::Psk, &key)
        }
        #[cfg(all(windows, target_arch = "x86_64", feature = "network-writer"))]
        Command::Service => multilinkd::windows::run(),
    }
}

#[cfg(windows)]
fn simulate(config: PathBuf) -> Result<()> {
    use multilink_control::SIMULATION_PIPE;
    use multilink_control::pipe::{Access, Server, current_user};
    use multilinkd::log::Log;
    use multilinkd::runner::Runner;
    use multilinkd::service::Service;
    use multilinkd::simulation::Simulation;
    use std::sync::Arc;

    // Report mistakes now, and not when somebody connects.
    Settings::load(&config)?;
    let log = Log::new(io::stderr());
    let runner = Runner::new(Simulation { config }, log.clone());
    let service = Arc::new(Service::start(runner, log));
    let access = Access::OnlyMe(current_user()?);
    let server = Server::start(SIMULATION_PIPE, &access, service.clone())?;
    println!("Simulation: nothing in Windows changes. Press Enter to stop.");
    io::stdin().read_line(&mut String::new())?;
    // No new commands while the connection ends.
    drop(server);
    service.close();
    Ok(())
}

#[cfg(not(windows))]
fn simulate(_: PathBuf) -> Result<()> {
    anyhow::bail!("the client runs on Windows only")
}
