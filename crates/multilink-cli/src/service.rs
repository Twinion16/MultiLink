//! Commands for the MultiLink service: status, connect and disconnect.

use std::io::{self, BufRead, ErrorKind, Write};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use multilink_control::messages::{Plan, Tunnel};
use multilink_control::{Refusal, Request, Response, State, Status};

const POLL: Duration = Duration::from_millis(500);
/// How long `connect` waits for the server before it leaves the rest to the
/// service.
const MAX_POLLS: u32 = 60;

#[derive(Subcommand, Debug, Clone, Copy)]
pub enum Command {
    /// Show whether MultiLink is connected
    Status {
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Show what connecting changes, ask, and connect
    Connect {
        /// Confirm the shown changes without asking
        #[arg(long)]
        yes: bool,
    },
    /// Disconnect and undo all network changes
    Disconnect,
}

/// How to reach the service and the person. Tests replace it.
pub trait Outside {
    fn send(&mut self, request: Request) -> io::Result<Response>;
    fn wait(&mut self, time: Duration);
}

/// The real service, or the one of `multilinkd simulate`.
pub struct Service {
    pub simulation: bool,
}

impl Outside for Service {
    #[cfg(windows)]
    fn send(&mut self, request: Request) -> io::Result<Response> {
        use multilink_control::pipe::{self, Owner};
        use multilink_control::{SERVICE_PIPE, SIMULATION_PIPE};
        match self.simulation {
            true => pipe::request(SIMULATION_PIPE, &Owner::Me(pipe::current_user()?), &request),
            false => pipe::request(SERVICE_PIPE, &Owner::Service, &request),
        }
    }

    #[cfg(not(windows))]
    fn send(&mut self, _: Request) -> io::Result<Response> {
        let _ = self.simulation;
        Err(ErrorKind::Unsupported.into())
    }

    fn wait(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// Returns whether the wanted state was reached.
pub fn run(
    command: Command,
    outside: &mut impl Outside,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<bool> {
    match command {
        Command::Status { json } => {
            let status = ask(outside, Request::Status {})?;
            match json {
                true => writeln!(out, "{}", serde_json::to_string_pretty(&status)?)?,
                false => print_status(&status, out)?,
            }
            Ok(true)
        }
        Command::Connect { yes } => connect(yes, outside, input, out),
        Command::Disconnect => {
            let mut status = ask(outside, Request::Disconnect {})?;
            let mut polls = 0;
            while status.state != State::Disconnected && polls < MAX_POLLS {
                polls += 1;
                outside.wait(POLL);
                status = ask(outside, Request::Status {})?;
            }
            print_status(&status, out)?;
            Ok(status.state == State::Disconnected && status.last_error.is_none())
        }
    }
}

fn connect(
    yes: bool,
    outside: &mut impl Outside,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<bool> {
    let plan = match send(outside, Request::Plan {})? {
        Response::Plan(plan) => plan,
        _ => bail!("the service gave an unexpected answer"),
    };
    print_plan(&plan, out)?;
    if !yes {
        write!(out, "Type yes to connect: ")?;
        out.flush()?;
        let mut answer = String::new();
        input.read_line(&mut answer)?;
        if answer.trim() != "yes" {
            writeln!(out, "Nothing was changed.")?;
            return Ok(false);
        }
    }
    let confirmed = Request::Connect {
        plan_id: plan.plan_id,
        confirmed: true,
    };
    let mut status = ask(outside, confirmed)?;
    for _ in 0..MAX_POLLS {
        if [State::Connected, State::Disconnected].contains(&status.state) {
            break;
        }
        outside.wait(POLL);
        status = ask(outside, Request::Status {})?;
    }
    print_status(&status, out)?;
    if ![State::Connected, State::Disconnected].contains(&status.state) {
        writeln!(
            out,
            "The service keeps trying. `multilink disconnect` ends it."
        )?;
    }
    Ok(status.state == State::Connected)
}

/// Commands whose answer is the status.
fn ask(outside: &mut impl Outside, request: Request) -> Result<Status> {
    match send(outside, request)? {
        Response::Status(status) => Ok(status),
        _ => bail!("the service gave an unexpected answer"),
    }
}

fn send(outside: &mut impl Outside, request: Request) -> Result<Response> {
    let response = outside.send(request).map_err(|error| {
        // Our own errors, for example about a false service, explain themselves.
        let known = error.raw_os_error().map(|_| error.kind());
        let why = match known {
            Some(ErrorKind::NotFound) => "the MultiLink service is not running",
            Some(ErrorKind::PermissionDenied) => {
                "only administrators and the user who installed MultiLink can control it"
            }
            _ => "the MultiLink service cannot be reached",
        };
        anyhow::Error::new(error).context(why)
    })?;
    match response {
        Response::Refused(Refusal { message, .. }) => {
            Err(anyhow::Error::msg(message)).context("the MultiLink service refused this command")
        }
        other => Ok(other),
    }
}

fn print_plan(plan: &Plan, out: &mut impl Write) -> io::Result<()> {
    if plan.simulated {
        writeln!(
            out,
            "SIMULATION: this only shows what would change. Nothing in Windows changes."
        )?;
    }
    writeln!(out, "Networks: {}", plan.networks.join(", "))?;
    writeln!(out, "Connecting will:")?;
    for change in &plan.changes {
        writeln!(out, "  - {change}")?;
    }
    writeln!(out, "Please note:")?;
    for warning in &plan.warnings {
        writeln!(out, "  - {warning}")?;
    }
    Ok(())
}

fn print_status(status: &Status, out: &mut impl Write) -> io::Result<()> {
    let state = match status.state {
        State::Disconnected => "disconnected",
        State::WaitingForNetwork => "waiting for a network",
        State::Connecting => "connecting",
        State::Connected => "connected",
        State::Reconnecting => "connecting again",
        State::Disconnecting => "disconnecting",
    };
    let simulated = if status.simulated {
        " (simulation)"
    } else {
        ""
    };
    writeln!(out, "MultiLink is {state}{simulated}.")?;
    if let Some(tunnel) = &status.tunnel {
        print_tunnel(tunnel, out)?;
    }
    if let Some(error) = &status.last_error {
        writeln!(out, "Last error: {}", error.message)?;
    }
    Ok(())
}

fn print_tunnel(tunnel: &Tunnel, out: &mut impl Write) -> io::Result<()> {
    writeln!(
        out,
        "Server {}, address {}, DNS {}, packets up to {} bytes",
        tunnel.server, tunnel.address, tunnel.dns, tunnel.mtu
    )?;
    writeln!(
        out,
        "Sent {} bytes, received {} bytes",
        tunnel.sent_bytes, tunnel.received_bytes
    )?;
    for path in &tunnel.paths {
        let role = if path.backup { " (backup)" } else { "" };
        match (path.interface, &path.health) {
            (None, _) => writeln!(out, "- {}{role}: not connected", path.name)?,
            (Some(_), None) => writeln!(out, "- {}{role}: no answer yet", path.name)?,
            (Some(_), Some(health)) => writeln!(
                out,
                "- {}{role}: {health}, {} ms, {}.{}% loss, {} bytes sent",
                path.name,
                path.rtt_us / 1_000,
                path.loss_ppm / 10_000,
                path.loss_ppm / 1_000 % 10,
                path.sent_bytes
            )?,
        }
    }
    if let Some(problem) = &tunnel.last_problem {
        writeln!(out, "Last problem: {problem}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use multilink_control::ErrorCode;
    use multilink_control::messages::Path;
    use std::collections::VecDeque;

    #[derive(Default)]
    struct Script {
        answers: VecDeque<io::Result<Response>>,
        sent: Vec<Request>,
        waited: u32,
    }

    impl Outside for Script {
        fn send(&mut self, request: Request) -> io::Result<Response> {
            self.sent.push(request);
            match self.answers.len() {
                // The last one stays.
                1 => match &self.answers[0] {
                    Ok(response) => Ok(response.clone()),
                    Err(error) => Err(error.kind().into()),
                },
                _ => self.answers.pop_front().unwrap(),
            }
        }
        fn wait(&mut self, _: Duration) {
            self.waited += 1;
        }
    }

    fn status(state: State) -> Status {
        let path = |name: &str, interface, health: Option<&str>| Path {
            name: name.to_owned(),
            backup: name == "Wi-Fi",
            interface,
            health: health.map(str::to_owned),
            rtt_us: 42_900,
            loss_ppm: 12_345,
            sent_bytes: 7,
        };
        Status {
            state,
            simulated: true,
            tunnel: Some(Tunnel {
                server: "203.0.113.10:51820".parse().unwrap(),
                address: [10, 77, 0, 2].into(),
                dns: [9, 9, 9, 9].into(),
                mtu: 1_400,
                sent_bytes: 1,
                received_bytes: 2,
                paths: vec![
                    path("Phone 1", Some(3), Some("ready")),
                    path("Phone 2", Some(4), None),
                    path("Wi-Fi", None, None),
                ],
                last_problem: None,
            }),
            last_error: None,
        }
    }

    fn plan() -> Response {
        Response::Plan(Plan {
            plan_id: "the-number".to_owned(),
            simulated: false,
            networks: vec!["Phone 1".to_owned()],
            changes: vec!["block IPv6".to_owned()],
            warnings: vec!["no IPv6".to_owned()],
        })
    }

    fn execute(
        command: Command,
        answers: Vec<io::Result<Response>>,
        input: &str,
    ) -> (Result<bool>, String, Script) {
        let mut script = Script {
            answers: answers.into(),
            ..Script::default()
        };
        let mut out = Vec::new();
        let result = run(command, &mut script, &mut input.as_bytes(), &mut out);
        (result, String::from_utf8(out).unwrap(), script)
    }

    const CONNECT: Command = Command::Connect { yes: false };

    #[test]
    fn connecting_shows_the_changes_and_waits_for_a_clear_yes() {
        for input in ["", "\n", "no\n", "y\n", "YES\n"] {
            let (result, out, script) = execute(CONNECT, vec![Ok(plan())], input);
            assert!(!result.unwrap());
            assert!(out.contains("block IPv6") && out.contains("Nothing was changed"));
            assert_eq!(script.sent, [Request::Plan {}]);
        }
        let answers = || {
            vec![
                Ok(plan()),
                Ok(Response::Status(status(State::Connecting))),
                Ok(Response::Status(status(State::Connected))),
            ]
        };
        for (yes, input) in [(false, "yes\r\n"), (true, "")] {
            let (result, out, script) = execute(Command::Connect { yes }, answers(), input);
            assert!(result.unwrap());
            assert!(out.contains("MultiLink is connected (simulation)."));
            let confirmed = Request::Connect {
                plan_id: "the-number".to_owned(),
                confirmed: true,
            };
            assert_eq!(
                script.sent,
                [Request::Plan {}, confirmed, Request::Status {}]
            );
        }
    }

    #[test]
    fn a_failed_connection_shows_the_reason() {
        let failed = Status {
            tunnel: None,
            last_error: Some(Refusal::new(ErrorCode::InternalError, "no adapter")),
            ..status(State::Disconnected)
        };
        let answers = vec![Ok(plan()), Ok(Response::Status(failed))];
        let (result, out, _) = execute(CONNECT, answers, "yes\n");
        assert!(!result.unwrap());
        assert!(out.contains("Last error: no adapter"));
    }

    #[test]
    fn a_server_that_does_not_answer_is_not_waited_for_forever() {
        let answers = vec![Ok(plan()), Ok(Response::Status(status(State::Connecting)))];
        let (result, out, script) = execute(CONNECT, answers, "yes\n");
        assert!(!result.unwrap());
        assert_eq!(script.waited, MAX_POLLS);
        assert!(out.contains("keeps trying"));
    }

    #[test]
    fn disconnecting_waits_until_everything_is_undone() {
        let gone = Status {
            tunnel: None,
            ..status(State::Disconnected)
        };
        let answers = vec![
            Ok(Response::Status(status(State::Disconnecting))),
            Ok(Response::Status(status(State::Disconnecting))),
            Ok(Response::Status(gone)),
        ];
        let (result, out, script) = execute(Command::Disconnect, answers, "");
        assert!(result.unwrap());
        assert_eq!(script.waited, 2);
        assert_eq!(out, "MultiLink is disconnected (simulation).\n");
    }

    #[test]
    fn the_status_lists_every_path() {
        let answers = || vec![Ok(Response::Status(status(State::Connected)))];
        let (_, out, _) = execute(Command::Status { json: false }, answers(), "");
        assert!(out.contains("- Phone 1: ready, 42 ms, 1.2% loss, 7 bytes sent\n"));
        assert!(out.contains("- Phone 2: no answer yet\n"));
        assert!(out.contains("- Wi-Fi (backup): not connected\n"));
        let (_, out, _) = execute(Command::Status { json: true }, answers(), "");
        let json: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(json["state"], "connected");
    }

    #[test]
    fn errors_say_what_to_do() {
        let error = |answer| {
            let (result, ..) = execute(Command::Disconnect, vec![answer, Ok(plan())], "");
            format!("{:#}", result.unwrap_err())
        };
        let refusal = Refusal::new(ErrorCode::ValidationError, "too many commands");
        assert!(error(Ok(Response::Refused(refusal))).ends_with("command: too many commands"));
        // File not found and access denied, with their numbers in Windows.
        #[cfg(windows)]
        {
            let missing = error(Err(io::Error::from_raw_os_error(2)));
            assert!(missing.starts_with("the MultiLink service is not running"));
            let denied = error(Err(io::Error::from_raw_os_error(5)));
            assert!(denied.starts_with("only administrators"));
        }
        let own = io::Error::new(ErrorKind::PermissionDenied, "another program poses");
        let own = error(Err(own));
        assert!(own.contains("poses") && !own.contains("only administrators"));
        assert!(error(Ok(plan())).contains("unexpected"));
    }
}
