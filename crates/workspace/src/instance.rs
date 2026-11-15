//! Single-instance handoff (REQ-WIN-4): the first process listens on a loopback port and records the
//! port and a secret token in a file in the runtime directory (never in a vault). A later launch reads
//! the file, connects and hands over its request. A stale file, whose port nobody answers, is replaced.
//!
//! The file holds the secret that lets a program send this instance a request, so it is private to the user: it lives
//! in a directory no other user can open (`default_runtime_dir`), is written with mode 0600 on Unix, and the secret is
//! 128 random bits from the operating system, compared in constant time. Before 0.3.34 the secret was a hash of the time,
//! the process id and the port, and the directory could be the shared `/tmp`.
//!
//! Only a *refused* connection proves that nobody is listening. Any other failure to reach the port
//! (a timeout on a busy machine, an interrupted write) is retried a few times first, because treating
//! a live instance as stale would start a second one and take the lock file away from the first.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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

/// The directory for the lock file of `user`: one that other users cannot open.
///
/// - Linux: `$XDG_RUNTIME_DIR`, which the system makes private (mode 0700); without it, a directory of our own named
///   for the user, in the temporary directory, made private when it is created and refused if it is not.
/// - Windows: `%LOCALAPPDATA%\Regolith\run`, under the user's profile, whose access list excludes other users; without
///   it, the same directory of our own in `%TEMP%`, which is per user as well.
///
/// `windows` and `env` are parameters so that both branches are tested on every system.
pub(crate) fn runtime_dir_for(
    windows: bool,
    env: &dyn Fn(&str) -> Option<PathBuf>,
    temp: PathBuf,
    user: &str,
) -> PathBuf {
    let set = |name: &str| env(name).filter(|p| !p.as_os_str().is_empty());
    if windows {
        if let Some(local) = set("LOCALAPPDATA") {
            return local.join("Regolith").join("run");
        }
    } else if let Some(runtime) = set("XDG_RUNTIME_DIR") {
        return runtime;
    }
    temp.join(endpoint_name(user))
}

/// [`runtime_dir_for`] for this system and this process's environment.
pub(crate) fn default_runtime_dir(user: &str) -> PathBuf {
    runtime_dir_for(
        cfg!(windows),
        &|name| std::env::var_os(name).map(PathBuf::from),
        std::env::temp_dir(),
        user,
    )
}

/// Make `dir`, and what leads to it, private to this user. On Unix what is created has mode 0700; elsewhere the
/// directory takes the access list of its parent (see [`runtime_dir_for`]).
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

/// Refuse a directory other users can open. It is never changed: the caller may have given a directory that is not
/// ours (a root user handed `/tmp`), and changing that would break the system.
#[cfg(unix)]
fn ensure_private_dir(dir: &Path) -> Result<(), WorkspaceError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(dir)
        .map_err(|e| WorkspaceError::Ipc(e.to_string()))?
        .permissions()
        .mode();
    if mode & 0o077 == 0 {
        return Ok(());
    }
    Err(WorkspaceError::Ipc(format!(
        "{} is open to other users (mode {:o}), so no lock file is written there: it holds the secret that lets a \
         program send this instance a request",
        dir.display(),
        mode & 0o777
    )))
}

/// Windows keeps a directory under the user's profile private by its access list; there is no mode to check.
#[cfg(not(unix))]
fn ensure_private_dir(_dir: &Path) -> Result<(), WorkspaceError> {
    Ok(())
}

/// Write a new file that only this user can read: mode 0600 on Unix, the access list of its directory elsewhere. Fails if
/// the file exists.
fn create_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(bytes)
}

/// Fill `bytes` from the system's random generator. `false` where there is none to read this way.
#[cfg(unix)]
fn os_random(bytes: &mut [u8]) -> bool {
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(bytes))
        .is_ok()
}

#[cfg(not(unix))]
fn os_random(_bytes: &mut [u8]) -> bool {
    false
}

/// Fill `bytes` from `std`'s `RandomState`, whose keys the standard library takes from the operating system
/// (`getrandom` on Linux, `BCryptGenRandom` on Windows). The way for Windows, and the way when `/dev/urandom` cannot be
/// read.
fn std_random(bytes: &mut [u8]) {
    use std::hash::{BuildHasher, Hasher};
    for chunk in bytes.chunks_mut(8) {
        let mut hasher = std::hash::RandomState::new().build_hasher();
        hasher.write_usize(chunk.len());
        let word = hasher.finish().to_le_bytes();
        chunk.copy_from_slice(&word[..chunk.len()]);
    }
}

/// The secret of the lock file: 128 random bits as 32 hex digits.
pub(crate) fn random_token() -> String {
    let mut bytes = [0u8; 16];
    if !os_random(&mut bytes) {
        std_random(&mut bytes);
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether two secrets are equal, in the same time wherever they differ, so that how long a rejection takes tells a
/// program that guesses nothing about how much of its guess was right.
fn tokens_equal(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |diff, (x, y)| diff | (x ^ y))
            == 0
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
            "vault" if !v.is_empty() => {
                vault = Some(PathBuf::from(unhex(v)?));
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
            if tokens_equal(token, &self.token)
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
    create_private_dir(&options.runtime_dir).map_err(io)?;
    ensure_private_dir(&options.runtime_dir)?;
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
    let token = random_token();
    let tmp = options.runtime_dir.join(format!("{endpoint}.lock.tmp"));
    // A leftover of a launch that died. The file is created new, with its final mode, so the secret is never readable by
    // anyone else, even for a moment.
    let _ = std::fs::remove_file(&tmp);
    create_private_file(&tmp, format!("{port}\n{token}\n").as_bytes()).map_err(io)?;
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
        create_private_dir(&dir).expect("scratch dir");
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

    #[test]
    fn the_secret_is_32_hex_digits_and_new_every_time() {
        let (a, b) = (random_token(), random_token());
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()), "{a}");
        assert_ne!(a, b, "128 random bits do not repeat");
        let mut bytes = [0u8; 16];
        std_random(&mut bytes);
        let mut more = [0u8; 16];
        std_random(&mut more);
        assert_ne!(bytes, more, "the fallback is random too");
    }

    #[test]
    fn secrets_are_compared_whole() {
        assert!(tokens_equal("abcd", "abcd"));
        assert!(!tokens_equal("abcd", "abce"));
        assert!(!tokens_equal("abcd", "abc"));
        assert!(!tokens_equal("", "a"));
        assert!(tokens_equal("", ""));
    }

    #[test]
    fn the_runtime_directory_is_the_one_the_system_makes_private_or_one_of_our_own() {
        let none = |_: &str| None;
        let temp = PathBuf::from("/tmp");
        let own = temp.join(endpoint_name("ann"));
        // Linux: the runtime directory if there is one, else a directory of our own, never the shared temp itself.
        let xdg = |name: &str| (name == "XDG_RUNTIME_DIR").then(|| PathBuf::from("/run/user/1000"));
        assert_eq!(
            runtime_dir_for(false, &xdg, temp.clone(), "ann"),
            PathBuf::from("/run/user/1000")
        );
        assert_eq!(runtime_dir_for(false, &none, temp.clone(), "ann"), own);
        let empty = |name: &str| (name == "XDG_RUNTIME_DIR").then(PathBuf::new);
        assert_eq!(
            runtime_dir_for(false, &empty, temp.clone(), "ann"),
            own,
            "an empty value is not a directory"
        );
        // Windows: under the profile, else a directory of our own in %TEMP%.
        let local = |name: &str| {
            (name == "LOCALAPPDATA").then(|| PathBuf::from("C:/Users/ann/AppData/Local"))
        };
        assert_eq!(
            runtime_dir_for(true, &local, temp.clone(), "ann"),
            PathBuf::from("C:/Users/ann/AppData/Local")
                .join("Regolith")
                .join("run")
        );
        assert_eq!(runtime_dir_for(true, &none, temp.clone(), "ann"), own);
        // XDG_RUNTIME_DIR means nothing on Windows.
        assert_eq!(runtime_dir_for(true, &xdg, temp, "ann"), own);
        assert_ne!(own, PathBuf::from("/tmp"));
    }

    #[cfg(unix)]
    mod private_to_the_user {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn scratch(name: &str) -> PathBuf {
            let dir = std::env::temp_dir()
                .join(format!("regolith-instance-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            dir
        }

        fn launch(dir: &Path) -> Result<Instance, WorkspaceError> {
            let options = InstanceOptions {
                runtime_dir: dir.to_path_buf(),
                user: "private".to_string(),
            };
            let request = LaunchRequest {
                vault: None,
                new_window: false,
            };
            acquire(&options, &request)
        }

        #[test]
        fn a_directory_we_create_is_private_and_the_lock_file_in_it_is_readable_by_us_alone() {
            let dir = scratch("mode");
            let primary = launch(&dir).expect("acquire in a new directory");
            let dir_mode = std::fs::metadata(&dir).expect("dir").permissions().mode();
            assert_eq!(dir_mode & 0o077, 0, "the directory is {dir_mode:o}");
            let file = dir.join(format!("{}.lock", endpoint_name("private")));
            let file_mode = std::fs::metadata(&file)
                .expect("lock file")
                .permissions()
                .mode();
            assert_eq!(file_mode & 0o077, 0, "the lock file is {file_mode:o}");
            let text = std::fs::read_to_string(&file).expect("read");
            assert_eq!(text.lines().nth(1).map(str::len), Some(32), "{text:?}");
            drop(primary);
            assert!(!file.exists(), "the primary removes its file");
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_directory_open_to_other_users_is_refused_and_left_as_it_was() {
            let dir = scratch("open");
            std::fs::create_dir_all(&dir).expect("scratch");
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
            match launch(&dir) {
                Err(WorkspaceError::Ipc(why)) => {
                    assert!(why.contains("open to other users"), "{why}")
                }
                Err(other) => panic!("a different error: {other:?}"),
                Ok(_) => panic!("a lock file was written into a directory other users can open"),
            }
            let mode = std::fs::metadata(&dir).expect("dir").permissions().mode();
            assert_eq!(mode & 0o777, 0o755, "the directory is not ours to change");
            assert!(
                std::fs::read_dir(&dir).expect("dir").next().is_none(),
                "nothing was written"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_leftover_temporary_file_does_not_stop_a_launch() {
            let dir = scratch("leftover");
            create_private_dir(&dir).expect("scratch");
            std::fs::write(
                dir.join(format!("{}.lock.tmp", endpoint_name("private"))),
                "junk",
            )
            .expect("junk");
            assert!(matches!(launch(&dir), Ok(Instance::Primary(_))));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
