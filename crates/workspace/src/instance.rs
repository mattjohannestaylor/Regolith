//! Single-instance handoff (REQ-WIN-4, D184): the first process listens on a local Unix-domain socket
//! and records a transport marker and secret token in a file in the runtime directory (never in a vault).
//! The socket path is derived from the lock path. A later launch reads the file, connects and hands over its
//! request. A stale file, whose socket nobody answers, is replaced. No TCP/IP socket is created, so an offline
//! app never asks the firewall for network access.
//!
//! The file holds the secret that lets a program send this instance a request, so it is private to the user: it lives
//! in a directory no other user can open (`default_runtime_dir`), is written with mode 0600 on Unix, and the secret is
//! 128 random bits from the operating system, compared in constant time.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::net::{UnixListener as LocalListener, UnixStream as LocalStream};
#[cfg(windows)]
use uds_windows::{UnixListener as LocalListener, UnixStream as LocalStream};
#[cfg(not(any(unix, windows)))]
compile_error!("Regolith single-instance handoff requires Unix-domain sockets on Unix or Windows");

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

/// AF_UNIX pathname sockets have a 108-byte `sun_path` on Linux and Windows, including the terminator.
const MAX_SOCKET_PATH_BYTES: usize = 107;

fn socket_path(runtime_dir: &Path, user: &str) -> PathBuf {
    runtime_dir.join(format!("{}.sock", endpoint_name(user)))
}

fn socket_path_fits(runtime_dir: &Path, user: &str) -> bool {
    socket_path(runtime_dir, user).as_os_str().len() <= MAX_SOCKET_PATH_BYTES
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
            let candidate = local.join("Regolith").join("run");
            if socket_path_fits(&candidate, user) {
                return candidate;
            }
        }
    } else if let Some(runtime) = set("XDG_RUNTIME_DIR")
        && socket_path_fits(&runtime, user)
    {
        return runtime;
    }
    // A long profile/runtime path cannot hold a pathname AF_UNIX endpoint. The private per-user
    // temporary directory is shorter; acquire still validates it in case TEMP/TMP itself is long.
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

/// Serialize endpoint replacement across processes. The file stays in place so every opener locks the
/// same inode; the operating system releases the lock if a launch exits or crashes. It contains no secret.
fn acquisition_lock(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    file.lock()?;
    Ok(file)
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
    // Taken and closed first so cleanup never depends on unlinking an open listener.
    listener: Option<LocalListener>,
    token: String,
    file: PathBuf,
    socket: PathBuf,
    acquire_file: PathBuf,
}

impl PrimaryInstance for Primary {
    fn endpoint(&self) -> &str {
        &self.endpoint
    }

    fn poll_requests(&mut self) -> Vec<LaunchRequest> {
        let mut out = Vec::new();
        while let Ok((mut stream, _)) = self
            .listener
            .as_ref()
            .expect("the primary listener is open while polling")
            .accept()
        {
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
        // Close the listener first so socket cleanup does not depend on platform handle-sharing rules.
        drop(self.listener.take());
        // Replacement uses the same inter-process lock. Without it, a new primary could publish between
        // the token check and the unlinks, and this old primary would delete the replacement's endpoint.
        let Ok(_acquisition) = acquisition_lock(&self.acquire_file) else {
            // Fail closed: stale files are recoverable, deleting a live replacement is not.
            return;
        };
        if let Ok(text) = std::fs::read_to_string(&self.file)
            && text.lines().nth(1) == Some(self.token.as_str())
        {
            let _ = std::fs::remove_file(&self.file);
            let _ = std::fs::remove_file(&self.socket);
        }
    }
}

fn read_lock(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    if lines.next()?.trim() != "local" {
        return None;
    }
    let token = lines.next()?.trim().to_string();
    (token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())).then_some(token)
}

/// How long a local write may take. This is not a network timeout: Unix-domain sockets never enter the
/// TCP/IP stack. Five seconds retains the patient local-handoff policy from D105.
const LOCAL_IO_TIMEOUT: Duration = Duration::from_secs(5);
const _: () = assert!(LOCAL_IO_TIMEOUT.as_secs() >= 5);
/// How many times a launch tries to reach the running instance before it decides the lock file is stale: the first
/// try and four retries (D105).
const FORWARD_ATTEMPTS: u32 = 5;
const _: () = assert!(FORWARD_ATTEMPTS >= 5);
/// The pause between two attempts. Five seconds, so a retry is never back to back with the attempt before it
/// (D104). A busy local process gets time to finish before the next try.
const FORWARD_RETRY_DELAY: Duration = Duration::from_secs(5);
const _: () = assert!(FORWARD_RETRY_DELAY.as_secs() >= 5);

/// What the local handoff to a running instance found.
enum Handoff {
    /// The request was written to the running instance.
    Sent,
    /// No instance is there: no readable local lock, or its socket is gone (a stale file).
    NoInstance(Option<String>),
    /// The lock exists but its socket could not be reached. The launch stops rather than taking over
    /// a lock that may still belong to a live instance.
    Unreachable(String),
}

/// Hand `request` to the instance named in the lock file at `file` over a Unix-domain socket.
///
/// The lock file is read again on every attempt. A missing socket or a refused local connection means no
/// instance is running; any other failure is retried. If every attempt fails, what each attempt found,
/// and how long it took, is returned so that it can be reported.
fn forward(file: &Path, request: &LaunchRequest) -> Handoff {
    let mut attempts: Vec<String> = Vec::new();
    for attempt in 0..FORWARD_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(FORWARD_RETRY_DELAY);
        }
        let Some(token) = read_lock(file) else {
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
        let socket = file.with_extension("sock");
        let started = Instant::now();
        match LocalStream::connect(&socket) {
            Ok(mut stream) => {
                let payload = format!("{token}\n{}", encode(request));
                let written = stream
                    .set_write_timeout(Some(LOCAL_IO_TIMEOUT))
                    .and_then(|()| stream.write_all(payload.as_bytes()))
                    .and_then(|()| stream.flush());
                match written {
                    Ok(()) => return Handoff::Sent,
                    Err(e) => attempts.push(attempt_failure(attempt, "write", &e, started)),
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                return Handoff::NoInstance(Some(format!(
                    "local socket {} is gone: {e}",
                    socket.display()
                )));
            }
            Err(e) => attempts.push(attempt_failure(attempt, "connect", &e, started)),
        }
    }
    if attempts.is_empty() {
        return Handoff::Unreachable("no attempt was made".to_string());
    }
    Handoff::Unreachable(attempts.join("; "))
}

/// One line for the diagnostic: which attempt failed, at which local step, how long it took, and why.
fn attempt_failure(attempt: u32, step: &str, e: &std::io::Error, started: Instant) -> String {
    format!(
        "attempt {attempt}: {step} to the local socket failed after {} ms: {e} ({:?})",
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
    let socket = socket_path(&options.runtime_dir, &options.user);
    if !socket_path_fits(&options.runtime_dir, &options.user) {
        return Err(WorkspaceError::Ipc(format!(
            "local socket path {} is {} bytes; AF_UNIX pathname sockets allow at most {MAX_SOCKET_PATH_BYTES}",
            socket.display(),
            socket.as_os_str().len()
        )));
    }
    let acquire_file = options.runtime_dir.join(format!("{endpoint}.acquire"));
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
    // The first check is lock-free so ordinary forwarding never waits behind another launch. A launch that
    // found no instance takes this lock and checks again: simultaneous first launches can no longer unlink or
    // publish over each other. Cleanup takes the same lock before its token check and unlinks.
    let _acquisition = acquisition_lock(&acquire_file).map_err(io)?;
    match forward(&file, request) {
        Handoff::Sent => return Ok(Instance::Forwarded),
        Handoff::NoInstance(_) => {}
        Handoff::Unreachable(why) => {
            return Err(WorkspaceError::Ipc(format!(
                "another instance is running but did not answer, so no second instance was started and the \
                 lock file {} was left alone ({why})",
                file.display()
            )));
        }
    }
    // A stale socket can survive a crashed process. Only a missing or stale endpoint reaches this bind.
    let _ = std::fs::remove_file(&socket);
    let listener = LocalListener::bind(&socket).map_err(io)?;
    let token = random_token();
    let tmp = options.runtime_dir.join(format!("{endpoint}.lock.tmp"));
    let published = (|| -> std::io::Result<()> {
        listener.set_nonblocking(true)?;
        // A leftover of a launch that died. The file is created new, with its final mode, so the secret is
        // never readable by anyone else, even for a moment.
        let _ = std::fs::remove_file(&tmp);
        create_private_file(&tmp, format!("local\n{token}\n").as_bytes())?;
        // Unlike Unix, Windows' std::fs::rename does not replace an existing destination.
        #[cfg(windows)]
        if file.exists() {
            std::fs::remove_file(&file)?;
        }
        std::fs::rename(&tmp, &file)
    })();
    if let Err(e) = published {
        drop(listener);
        let _ = std::fs::remove_file(&socket);
        let _ = std::fs::remove_file(&tmp);
        return Err(io(e));
    }
    Ok(Instance::Primary(Box::new(Primary {
        endpoint,
        listener: Some(listener),
        token,
        file,
        socket,
        acquire_file,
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
            "not a local endpoint\n",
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
        let line = attempt_failure(4, "connect", &e, Instant::now());
        assert!(
            line.starts_with("attempt 4: connect to the local socket failed after "),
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

    #[test]
    fn an_overlong_system_runtime_directory_uses_the_short_private_fallback() {
        let long = PathBuf::from(format!("/runtime/{}", "x".repeat(MAX_SOCKET_PATH_BYTES)));
        let temp = PathBuf::from("/tmp");
        for windows in [false, true] {
            let env = |name: &str| {
                (windows && name == "LOCALAPPDATA" || !windows && name == "XDG_RUNTIME_DIR")
                    .then(|| long.clone())
            };
            let chosen = runtime_dir_for(windows, &env, temp.clone(), "ann");
            assert_eq!(chosen, temp.join(endpoint_name("ann")));
            assert!(socket_path_fits(&chosen, "ann"), "{}", chosen.display());
        }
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
        fn unix_handoff_uses_a_private_socket_instead_of_tcp() {
            let dir = scratch("socket");
            let primary = launch(&dir).expect("acquire in a new directory");
            let file = dir.join(format!("{}.lock", endpoint_name("private")));
            let socket = file.with_extension("sock");
            let text = std::fs::read_to_string(&file).expect("read");
            assert_eq!(text.lines().next(), Some("local"), "{text:?}");
            assert!(socket.exists(), "the Unix socket is present");
            drop(primary);
            assert!(!socket.exists(), "the primary removes its socket");
            let _ = std::fs::remove_dir_all(&dir);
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
