//! Single-instance handoff (REQ-WIN-4): the first process listens on a loopback port and records the
//! port and a secret token in a file in the runtime directory (never in a vault). A later launch reads
//! the file, connects and hands over its request. A stale file, whose port nobody answers, is replaced.
//!
//! Only a *refused* connection proves that nobody is listening. Any other failure to reach the port
//! (a timeout on a busy machine, an interrupted write) is retried a few times first, because treating
//! a live instance as stale would start a second one and take the lock file away from the first.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::contract::{Instance, InstanceOptions, LaunchRequest, PrimaryInstance, WorkspaceError};

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub(crate) fn endpoint_name(user: &str) -> String {
    format!("regolith-{:016x}", fnv(user.as_bytes()))
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<String> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect();
    String::from_utf8(bytes?).ok()
}

fn encode(request: &LaunchRequest) -> String {
    let vault = request
        .vault
        .as_ref()
        .map(|p| hex(&p.to_string_lossy()))
        .unwrap_or_default();
    format!("new_window={}\nvault={vault}\n", request.new_window)
}

fn decode(text: &str) -> Option<LaunchRequest> {
    let mut new_window = false;
    let mut vault = None;
    for line in text.lines() {
        let (k, v) = line.split_once('=')?;
        match k {
            "new_window" => new_window = v == "true",
            "vault" => {
                if !v.is_empty() {
                    vault = Some(PathBuf::from(unhex(v)?));
                }
            }
            _ => {}
        }
    }
    Some(LaunchRequest { vault, new_window })
}

struct Primary {
    endpoint: String,
    listener: TcpListener,
    token: String,
    file: PathBuf,
}

impl PrimaryInstance for Primary {
    fn endpoint(&self) -> &str {
        &self.endpoint
    }

    fn poll_requests(&mut self) -> Vec<LaunchRequest> {
        let mut out = Vec::new();
        while let Ok((mut stream, _)) = self.listener.accept() {
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        data.extend_from_slice(&buf[..n]);
                        if data.len() > 64 * 1024 {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let text = String::from_utf8_lossy(&data);
            let Some((token, rest)) = text.split_once('\n') else {
                continue;
            };
            if token == self.token
                && let Some(req) = decode(rest)
            {
                out.push(req);
            }
        }
        out
    }
}

impl Drop for Primary {
    fn drop(&mut self) {
        // Remove the file only if it is still ours.
        if let Ok(text) = std::fs::read_to_string(&self.file)
            && text.lines().nth(1) == Some(self.token.as_str())
        {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

fn read_lock(path: &Path) -> Option<(u16, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let port = lines.next()?.trim().parse().ok()?;
    let token = lines.next()?.trim().to_string();
    Some((port, token))
}

/// How long one attempt to reach the running instance may take. Five seconds: every network timeout in the
/// workspace allows this long, and the retries below wait between tries (D105).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const _: () = assert!(CONNECT_TIMEOUT.as_secs() >= 5);
/// How many times a launch tries to reach the running instance before it decides the lock file is stale: the first
/// try and four retries (D105).
const FORWARD_ATTEMPTS: u32 = 5;
const _: () = assert!(FORWARD_ATTEMPTS >= 5);
/// The pause between two attempts. Five seconds, so that a retry is never back to back with the attempt before it:
/// the approval of a per-connection firewall prompt, or a briefly busy network, can take longer than 40 ms (0.3.7,
/// D104). Worst case, a launch against a running instance that never answers gives up after
/// `FORWARD_ATTEMPTS * CONNECT_TIMEOUT + (FORWARD_ATTEMPTS - 1) * FORWARD_RETRY_DELAY`, which is 45 seconds (D105).
const FORWARD_RETRY_DELAY: Duration = Duration::from_secs(5);
// A retry must never be back to back with the attempt before it (D104). This fails the build if the delay is shortened.
const _: () = assert!(FORWARD_RETRY_DELAY.as_secs() >= 5);

/// What the handoff to a running instance found.
enum Handoff {
    /// The request was written to the running instance.
    Sent,
    /// No instance is there: no lock file. The reason is set when the lock file names a port that refused the
    /// connection (a stale file from a process that has gone).
    NoInstance(Option<String>),
    /// The lock file names a port, but no attempt reached it. The launch stops with an error and does not
    /// take over the lock file. The reason lists every attempt, in order, with how long it took.
    Unreachable(String),
}

/// Hand `request` to the instance named in the lock file at `file`.
///
/// The lock file is read again on every attempt. Only a refused connection (or a missing or unreadable lock
/// file) means no instance is running; any other failure is retried. If every attempt fails, what
/// each attempt found, and how long it took, is returned so that it can be reported.
fn forward(file: &Path, request: &LaunchRequest) -> Handoff {
    let mut attempts: Vec<String> = Vec::new();
    for attempt in 0..FORWARD_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(FORWARD_RETRY_DELAY);
        }
        let Some((port, token)) = read_lock(file) else {
            if attempts.is_empty() {
                return Handoff::NoInstance(None);
            }
            // The lock file was there before and is gone now, most likely because the running
            // instance exited. The earlier failures are kept: they are the only record of why the
            // retries began.
            return Handoff::NoInstance(Some(format!(
                "the lock file was removed after {} failed attempt(s): {}",
                attempts.len(),
                attempts.join("; ")
            )));
        };
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let started = Instant::now();
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(mut stream) => {
                let payload = format!("{token}\n{}", encode(request));
                match stream
                    .write_all(payload.as_bytes())
                    .and_then(|()| stream.flush())
                {
                    Ok(()) => return Handoff::Sent,
                    Err(e) => attempts.push(attempt_failure(attempt, port, "write", &e, started)),
                }
            }
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
                return Handoff::NoInstance(Some(format!(
                    "port {port} refused the connection: {e}"
                )));
            }
            Err(e) => attempts.push(attempt_failure(attempt, port, "connect", &e, started)),
        }
    }
    if attempts.is_empty() {
        return Handoff::Unreachable("no attempt was made".to_string());
    }
    Handoff::Unreachable(attempts.join("; "))
}

/// One line for the diagnostic: which attempt failed, at which step, how long it took, and why.
fn attempt_failure(
    attempt: u32,
    port: u16,
    step: &str,
    e: &std::io::Error,
    started: Instant,
) -> String {
    format!(
        "attempt {attempt}: {step} to port {port} failed after {} ms: {e} ({:?})",
        started.elapsed().as_millis(),
        e.kind()
    )
}

pub(crate) fn acquire(
    options: &InstanceOptions,
    request: &LaunchRequest,
) -> Result<Instance, WorkspaceError> {
    let io = |e: std::io::Error| WorkspaceError::Ipc(e.to_string());
    std::fs::create_dir_all(&options.runtime_dir).map_err(io)?;
    let endpoint = endpoint_name(&options.user);
    let file = options.runtime_dir.join(format!("{endpoint}.lock"));
    match forward(&file, request) {
        Handoff::Sent => return Ok(Instance::Forwarded),
        Handoff::NoInstance(None) => {}
        Handoff::NoInstance(Some(why)) => eprintln!(
            "regolith: pid {} found a stale lock file at {} ({why}); starting a new instance",
            std::process::id(),
            file.display()
        ),
        Handoff::Unreachable(why) => {
            return Err(WorkspaceError::Ipc(format!(
                "another instance is running but did not answer, so no second instance was started and the \
                 lock file {} was left alone ({why})",
                file.display()
            )));
        }
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(io)?;
    listener.set_nonblocking(true).map_err(io)?;
    let port = listener.local_addr().map_err(io)?.port();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let token = format!(
        "{:016x}",
        fnv(format!("{nanos}-{}-{port}", std::process::id()).as_bytes())
    );
    let tmp = options.runtime_dir.join(format!("{endpoint}.lock.tmp"));
    std::fs::write(&tmp, format!("{port}\n{token}\n")).map_err(io)?;
    std::fs::rename(&tmp, &file).map_err(io)?;
    Ok(Instance::Primary(Box::new(Primary {
        endpoint,
        listener,
        token,
        file,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_survive_the_wire_format() {
        let r = LaunchRequest {
            vault: Some(PathBuf::from("/tmp/my vault\u{e9}")),
            new_window: true,
        };
        assert_eq!(decode(&encode(&r)), Some(r));
        let none = LaunchRequest {
            vault: None,
            new_window: false,
        };
        assert_eq!(decode(&encode(&none)), Some(none));
    }

    #[test]
    fn an_unreadable_lock_file_is_replaced_by_a_new_instance() {
        let dir =
            std::env::temp_dir().join(format!("regolith-instance-garbage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let options = InstanceOptions {
            runtime_dir: dir.clone(),
            user: "garbage".to_string(),
        };
        std::fs::write(
            dir.join(format!("{}.lock", endpoint_name("garbage"))),
            "not a port\n",
        )
        .expect("lock");
        let request = LaunchRequest {
            vault: None,
            new_window: false,
        };
        match acquire(&options, &request).expect("acquire") {
            Instance::Primary(_) => {}
            Instance::Forwarded => panic!("a lock file nobody can read names no instance"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_failed_attempt_is_reported_with_its_step_and_time() {
        let e = std::io::Error::new(ErrorKind::TimedOut, "timed out");
        let line = attempt_failure(4, 43543, "connect", &e, Instant::now());
        assert!(
            line.starts_with("attempt 4: connect to port 43543 failed after "),
            "{line}"
        );
        assert!(line.ends_with(" ms: timed out (TimedOut)"), "{line}");
    }

    #[test]
    fn endpoint_names_are_per_user_and_short() {
        assert_ne!(endpoint_name("a"), endpoint_name("b"));
        assert!(endpoint_name("a").len() <= 80);
    }
}
