//! With real pipes, for the current user only.
use super::*;
use crate::messages::{State, Status};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

fn name() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    format!(r"\\.\pipe\MultiLink.Test.{}.{next}", std::process::id())
}

fn me() -> Sid {
    current_user().unwrap()
}

fn status() -> Response {
    Response::Status(Status {
        state: State::Disconnected,
        simulated: true,
        tunnel: None,
        last_error: None,
    })
}

/// Remembers what arrived.
#[derive(Default)]
struct Echo(Mutex<Vec<(Caller, Result<Request, Refusal>)>>);

impl Handler for Echo {
    fn handle(&self, caller: Caller, request: Result<Request, Refusal>) -> Response {
        self.0.lock().unwrap().push((caller, request.clone()));
        match request {
            Ok(Request::Plan {}) => panic!("a bug in the service"),
            Ok(_) => status(),
            Err(refusal) => Response::Refused(refusal),
        }
    }
}

fn serve(name: &str) -> (Server, Arc<Echo>) {
    let echo = Arc::new(Echo::default());
    let access = Access::OnlyMe(me());
    let limit = Duration::from_millis(300);
    let server = Server::start_with(name, &access, echo.clone(), limit).unwrap();
    (server, echo)
}

fn ask(name: &str, request: &Request) -> io::Result<Response> {
    request_from(name, &Owner::Me(me()), request, Duration::from_secs(5))
}

#[test]
fn a_command_gets_its_answer() {
    let name = name();
    let (_server, echo) = serve(&name);
    for _ in 0..3 * INSTANCES {
        assert_eq!(ask(&name, &Request::Status {}).unwrap(), status());
    }
    let seen = echo.0.lock().unwrap();
    assert_eq!(seen.len(), 3 * INSTANCES);
    assert_eq!(seen[0].1, Ok(Request::Status {}));
}

#[test]
fn many_programs_can_ask_at_the_same_time() {
    let name = name();
    let (_server, echo) = serve(&name);
    std::thread::scope(|scope| {
        for _ in 0..20 {
            scope.spawn(|| ask(&name, &Request::Status {}).unwrap());
        }
    });
    assert_eq!(echo.0.lock().unwrap().len(), 20);
}

#[test]
fn broken_messages_are_refused_and_the_service_goes_on() {
    let name = name();
    let (_server, echo) = serve(&name);
    let send = |bytes: &[u8]| {
        let pipe = connect(&name, &Owner::Me(me()), Instant::now() + WAIT).unwrap();
        let until = Instant::now() + WAIT;
        pipe.write_all(bytes, until, None).unwrap();
        read_message(&pipe, MAX_RESPONSE_BYTES, until, None)
    };
    // Lengths that nobody may reserve memory for. Nothing is answered.
    for length in [0u32, MAX_REQUEST_BYTES as u32 + 1, u32::MAX] {
        send(&length.to_le_bytes()).unwrap_err();
    }
    assert!(echo.0.lock().unwrap().is_empty());
    let answer = send(b"\x04\0\0\0null").unwrap();
    let answer: Response = messages::decode(&answer).unwrap();
    assert!(matches!(answer, Response::Refused(_)));
    ask(&name, &Request::Status {}).unwrap();
}

#[test]
fn a_silent_program_cannot_block_the_service() {
    let name = name();
    let (_server, _echo) = serve(&name);
    let silent: Vec<_> = (0..INSTANCES)
        .map(|_| connect(&name, &Owner::Me(me()), Instant::now() + WAIT).unwrap())
        .collect();
    // Half a length, and no more.
    silent[0]
        .write_all(&[1], Instant::now() + WAIT, None)
        .unwrap();
    let start = Instant::now();
    assert_eq!(ask(&name, &Request::Status {}).unwrap(), status());
    assert!(start.elapsed() < Duration::from_secs(4));
}

#[test]
fn a_bug_in_one_answer_does_not_end_the_service() {
    let name = name();
    let (_server, _echo) = serve(&name);
    for _ in 0..2 * INSTANCES {
        let Response::Refused(refusal) = ask(&name, &Request::Plan {}).unwrap() else {
            panic!();
        };
        assert_eq!(refusal.code, ErrorCode::InternalError);
    }
    ask(&name, &Request::Status {}).unwrap();
}

#[test]
fn stopping_ends_waiting_connections_at_once() {
    let name = name();
    let (server, _echo) = serve(&name);
    let _silent = connect(&name, &Owner::Me(me()), Instant::now() + WAIT).unwrap();
    let start = Instant::now();
    drop(server);
    assert!(start.elapsed() < Duration::from_millis(250));
    let error = ask(&name, &Request::Status {}).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

#[test]
fn nobody_can_take_the_name_twice() {
    let name = name();
    let (_server, _echo) = serve(&name);
    let access = Access::OnlyMe(me());
    let error = Server::start(&name, &access, Arc::new(Echo::default()));
    let error = error.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    ask(&name, &Request::Status {}).unwrap();
}

/// Another program has the name and leaves room for more. Joining it would
/// mix its answers with ours.
#[test]
fn a_name_that_is_already_used_is_never_shared() {
    let name = name();
    let access = Access::OnlyMe(me());
    let _other = Pipe::create(&name, &access.rules(), true).unwrap();
    let error = Server::start(&name, &access, Arc::new(Echo::default()));
    assert_eq!(error.err().unwrap().kind(), ErrorKind::AlreadyExists);
}

#[test]
fn a_pipe_of_another_account_is_not_the_service() {
    let name = name();
    let (_server, echo) = serve(&name);
    let error = request_from(&name, &Owner::Service, &Request::Status {}, WAIT).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    assert!(echo.0.lock().unwrap().is_empty());
}

/// Creates a pipe with these rules and tries to open it as the current user.
fn open_with_rules(rules: &str) -> io::Result<Pipe> {
    let name = name();
    let _pipe = Pipe::create(&name, rules, true).unwrap();
    connect(&name, &Owner::Me(me()), Instant::now() + WAIT)
}

#[test]
fn windows_enforces_the_rules_of_the_service() {
    let owned_by_me = |access: Access| {
        // Only SYSTEM can give a pipe to SYSTEM.
        let rules = access.rules();
        format!("O:{}{}", me(), &rules[rules.find("D:P").unwrap()..])
    };
    let user = Access::Service { user: Some(me()) };
    open_with_rules(&owned_by_me(user)).unwrap();

    let stranger = Sid::parse("S-1-5-21-1-2-3-1001").unwrap();
    for user in [None, Some(stranger)] {
        let result = open_with_rules(&owned_by_me(Access::Service { user }));
        // Tests on GitHub run as administrator.
        if !is_administrator().unwrap() {
            assert_eq!(result.err().unwrap().kind(), ErrorKind::PermissionDenied);
        }
    }
}

#[test]
fn the_user_cannot_offer_the_pipe_of_the_service() {
    let rules = Access::Service { user: Some(me()) }.rules();
    assert_eq!(
        rules,
        format!(
            "O:SYD:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12018b;;;{})",
            me()
        )
    );
    // The right to create another instance is the one to append to a file.
    assert_eq!(USER_ACCESS & FILE_APPEND_DATA, 0);
}

#[test]
fn the_caller_is_known_by_account() {
    let name = name();
    let (_server, echo) = serve(&name);
    ask(&name, &Request::Status {}).unwrap();
    let expected = match is_administrator().unwrap() {
        true => Caller::Administrator,
        false => Caller::User,
    };
    assert_eq!(echo.0.lock().unwrap()[0].0, expected);

    let user = Access::Service { user: Some(me()) };
    let nobody = Access::Service { user: None };
    let other = Sid::parse("S-1-5-21-1-2-3-1001").unwrap();
    assert_eq!(user.caller(me().as_str(), false), Some(Caller::User));
    assert_eq!(user.caller(other.as_str(), false), None);
    assert_eq!(
        user.caller(other.as_str(), true),
        Some(Caller::Administrator)
    );
    assert_eq!(user.caller(SYSTEM, false), Some(Caller::Administrator));
    assert_eq!(nobody.caller(me().as_str(), false), None);
}

#[test]
fn only_accounts_of_persons_are_users() {
    assert!(is_user(&me()).unwrap());
    // Exists on no computer.
    is_user(&Sid::parse("S-1-5-21-1-2-3-1001").unwrap()).unwrap_err();
}
