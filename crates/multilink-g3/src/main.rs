use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use multilink_g3::steps;

/// Harness for the manual G3 test of MultiLink.
///
/// Without a command it only shows the steps. It changes nothing unless both
/// owners approved the step, for this build and this virtual machine.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Show all steps. Changes nothing
    Plan,
    /// Show what speaks against a run here, and an empty approval. Changes nothing
    Inspect,
    /// Do one step. Without an approval it only shows the step
    Run {
        step: String,
        #[arg(long)]
        approval: Option<PathBuf>,
    },
    /// Clean up after the program ended in the middle of a step
    Recover {
        #[arg(long)]
        approval: Option<PathBuf>,
    },
}

/// The gate said no.
const REFUSED: u8 = 2;

fn main() -> ExitCode {
    match Arguments::parse().command.unwrap_or(Command::Plan) {
        Command::Plan => {
            print!("{}", steps::describe_all());
            ExitCode::SUCCESS
        }
        Command::Inspect => inspect(),
        Command::Run { step, approval } => {
            let Some(step) = steps::find(&step) else {
                eprintln!("There is no step with this name. `plan` shows them all.");
                return ExitCode::from(REFUSED);
            };
            if approval.is_none() {
                print!("{}", steps::describe(1, step));
            }
            attempt(Some(step), approval)
        }
        Command::Recover { approval } => attempt(None, approval),
    }
}

#[cfg(not(windows))]
fn inspect() -> ExitCode {
    eprintln!("Refused: this is not Windows. Nothing was done.");
    ExitCode::from(REFUSED)
}

#[cfg(not(windows))]
fn attempt(_: Option<&'static steps::Step>, _: Option<PathBuf>) -> ExitCode {
    inspect()
}

#[cfg(windows)]
fn inspect() -> ExitCode {
    use multilink_g3::{facts, gate};
    let facts = facts::collect();
    let _ = refuse(&gate::check(None, &facts, None).err().unwrap_or_default());
    println!("\nAn approval for this machine and this build starts like this:\n");
    print!("{}", gate::template(&facts));
    ExitCode::SUCCESS
}

#[cfg(windows)]
fn refuse(against: &[String]) -> ExitCode {
    eprintln!("Refused. Nothing was done, because:");
    for why in against {
        eprintln!("  - {why}");
    }
    ExitCode::from(REFUSED)
}

#[cfg(windows)]
fn attempt(step: Option<&'static steps::Step>, approval: Option<PathBuf>) -> ExitCode {
    use multilink_g3::{facts, gate};
    let approval = approval.map(|path| {
        std::fs::read_to_string(path)
            .map_err(|error| format!("the approval cannot be read: {error}"))
            .and_then(|text| gate::Approval::parse(&text))
    });
    let approval = match approval.transpose() {
        Ok(approval) => approval,
        Err(why) => return refuse(&[why]),
    };
    let facts = facts::collect();
    match gate::check(approval.as_ref(), &facts, step.map(|step| step.name)) {
        Err(against) => refuse(&against),
        Ok(permit) => permitted(step, &permit),
    }
}

/// The gate never permits a build without the writer.
#[cfg(all(windows, not(all(target_arch = "x86_64", feature = "network-writer"))))]
fn permitted(_: Option<&'static steps::Step>, _: &multilink_g3::gate::Permit) -> ExitCode {
    refuse(&["this build cannot change Windows".to_owned()])
}

#[cfg(all(windows, target_arch = "x86_64", feature = "network-writer"))]
fn permitted(step: Option<&'static steps::Step>, permit: &multilink_g3::gate::Permit) -> ExitCode {
    use multilink_g3::harness::End;
    match carry_out(step, permit) {
        Ok(End::Passed | End::NextRound) => ExitCode::SUCCESS,
        Ok(End::Declined) => ExitCode::from(REFUSED),
        Ok(End::Failed | End::Halted) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("Stopped: {error:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64", feature = "network-writer"))]
fn carry_out(
    step: Option<&'static steps::Step>,
    permit: &multilink_g3::gate::Permit,
) -> anyhow::Result<multilink_g3::harness::End> {
    use multilink_g3::{harness::Harness, lab::Owner, windows::Machine};
    use std::io::{self, Write};

    struct Console;
    impl Owner for Console {
        fn show(&mut self, text: &str) {
            println!("{text}");
        }
        fn ask(&mut self, text: &str) -> io::Result<String> {
            print!("{text}");
            io::stdout().flush()?;
            let mut answer = String::new();
            match io::stdin().read_line(&mut answer)? {
                0 => Err(io::ErrorKind::UnexpectedEof.into()),
                _ => Ok(answer.trim().to_owned()),
            }
        }
    }

    let data = std::env::var_os("ProgramData")
        .ok_or_else(|| anyhow::anyhow!("Windows does not name its folder for program data"))?;
    let path = PathBuf::from(data).join("MultiLink-G3");
    // Also refuses a second harness at the same time.
    let _folder = multilink_windows::PrivateFolder::open(&path)?;
    let machine = Machine::new(path.clone(), permit)?;
    let mut console = Console;
    let mut harness = Harness::new(&machine, &path, &mut console, permit)?;
    match step {
        Some(step) => harness.run(step),
        None => harness.recover(),
    }
}
