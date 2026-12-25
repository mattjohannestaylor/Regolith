//! Single-instance handoff (REQ-WIN-4, D184): the first process listens on a local Unix-domain socket
//! and records a transport marker and secret token in a file in the runtime directory (never in a vault).
//! The socket path is derived from the lock path. A later launch reads the file, connects and hands over its
//! request. A stale file, whose socket nobody answers, is replaced. No TCP/IP socket is created, so an offline
//! app never asks the firewall for network access.
//!
//! The file holds the secret that lets a program send this instance a request, so it is private to the user: it lives
//! in a directory no other user can open (`default_runtime_dir`), is written with mode 0600 on Unix, and the secret is
//! 128 random bits from the operating system, compared in constant time. The socket file also lives in that runtime
//! directory; on Linux, when a long portable install path would exceed the 107-byte AF_UNIX pathname limit, the
//! bind/connect calls use the short `/proc/self/fd/<dirfd>/<endpoint>.sock` alias to the same directory.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[cfg(unix)]
use std::os::unix::net::{UnixListener as LocalListener, UnixStream as LocalStream};
#[cfg(windows)]
use uds_windows::{UnixListener as LocalListener, UnixStream as LocalStream};

use socket2::{Domain, SockAddr, Socket, Type};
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

/// The pathname passed to `bind`/`connect`, which may be a short alias for the real socket path.
///
/// A portable install can live under a long folder (the owner's host path is over 100 bytes before
/// `Data/State/run`), while Linux AF_UNIX `sun_path` holds at most 107 bytes. `/proc/self/fd/<fd>`
/// is a magic link to the open runtime directory, so binding or connecting through
/// `/proc/self/fd/<fd>/regolith-<hash>.sock` keeps the socket file inside `Data/State/run` without
/// depending on the install folder's length. `dir` keeps the directory descriptor open for the
/// duration of the call and is unused on other platforms, where an overlong path is refused.
struct EndpointPath {
    real: PathBuf,
    path: PathBuf,
    dir: Option<File>,
}

impl EndpointPath {
    fn new(runtime_dir: &Path, user: &str) -> Result<Self, String> {
        let real = socket_path(runtime_dir, user);
        if socket_path_fits(runtime_dir, user) {
            return Ok(Self {
                path: real.clone(),
                real,
                dir: None,
            });
        }
        #[cfg(target_os = "linux")]
        {
            if Path::new("/proc/self/fd").is_dir() {
                let dir = File::open(runtime_dir).map_err(|error| {
                    format!(
                        "local socket directory {} could not be opened for a long path: {error}",
                        runtime_dir.display()
                    )
                })?;
                let alias = PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
                    .join(format!("{}.sock", endpoint_name(user)));
                if alias.as_os_str().len() <= MAX_SOCKET_PATH_BYTES {
                    return Ok(Self {
                        real,
                        path: alias,
                        dir: Some(dir),
                    });
                }
            }
        }
        Err(format!(
            "local socket path {} is {} bytes; AF_UNIX pathname sockets allow at most {MAX_SOCKET_PATH_BYTES}",
            real.display(),
            real.as_os_str().len()
        ))
    }

    /// The short pathname passed to the socket calls; `self.dir` must stay alive while it is used.
    fn path(&self) -> &Path {
        let _keep_open = &self.dir;
        &self.path
    }

    /// The real socket pathname inside the runtime directory, used for diagnostics and cleanup.
    fn real(&self) -> &Path {
        &self.real
    }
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

/// Make `dir`, and what leads to it, private to this user. On Unix what is created has mode 0700; on Windows the
/// final directory is created with an explicit inheritable Owner Rights DACL.
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(windows)]
    {
        regolith_markdown_platform::create_private_directory(dir)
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

/// Replace an existing Windows directory's DACL and verify the stored owner, protection and ACEs. Nothing in
/// the directory is opened for writing until this succeeds.
#[cfg(windows)]
fn ensure_private_dir(dir: &Path) -> Result<(), WorkspaceError> {
    regolith_markdown_platform::reapply_and_verify_private_directory(dir).map_err(|e| {
        WorkspaceError::Ipc(format!(
            "{} could not be verified as a private IPC directory: {e}",
            dir.display()
        ))
    })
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
    let file = open_acquisition_file(path)?;
    file.lock()?;
    Ok(file)
}

/// The non-blocking twin (F9/F12, D349): `Primary::drop` must never hang process exit
/// behind a wedged concurrent starter holding the blocking lock, so teardown takes the
/// try-lock and fails closed (skips cleanup) when it is contended — stale endpoint files
/// are what startup already recovers from. The blocking lock stays on the startup path,
/// where mutual exclusion is the point.
fn acquisition_lock_try(path: &Path) -> std::io::Result<File> {
    let file = open_acquisition_file(path)?;
    file.try_lock()?;
    Ok(file)
}

fn open_acquisition_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

fn encode_path(path: Option<&PathBuf>) -> String {
    path.map_or_else(String::new, |p| {
        #[cfg(unix)]
        {
            hex(p.as_os_str().as_bytes())
        }
        #[cfg(windows)]
        {
            hex(p.to_string_lossy().as_bytes())
        }
    })
}

fn decode_path(value: &str) -> Option<Option<PathBuf>> {
    if value.is_empty() {
        return Some(None);
    }
    let bytes = unhex(value)?;
    #[cfg(unix)]
    {
        Some(Some(PathBuf::from(std::ffi::OsString::from_vec(bytes))))
    }
    #[cfg(windows)]
    {
        Some(Some(PathBuf::from(String::from_utf8(bytes).ok()?)))
    }
}

/// Six lines: `new_window`, `vault`, `note`, `loose`, `files` and `test_vault` (D250, D279;
/// `test_vault` added for the built-in fixture vault, owner bug fix 2026-12-24). The newer lines
/// are optional; see [`decode`] for what older peers send.
fn encode(request: &LaunchRequest) -> String {
    let files = request
        .files
        .iter()
        .map(|path| encode_path(Some(path)))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "new_window={}\nvault={}\nnote={}\nloose={}\nfiles={files}\ntest_vault={}\n",
        request.new_window,
        encode_path(request.vault.as_ref()),
        encode_path(request.note.as_ref()),
        request.loose,
        request.test_vault,
    )
}

/// Two lines (an older client: no note), three (no loose flag), four (no files), five (no
/// test-vault flag) or six. Anything else is refused. An absent `loose` line means `false`, absent
/// `files` means empty and absent `test_vault` means `false`, which is exactly what an older
/// launcher meant, so an old sender never looks like a loose or test-vault launch.
fn decode(text: &str) -> Option<LaunchRequest> {
    let mut lines = text.split_inclusive('\n');
    let new_window_line = lines.next()?.strip_suffix('\n')?;
    let vault_line = lines.next()?.strip_suffix('\n')?;
    let note_line = match lines.next() {
        Some(line) => Some(line.strip_suffix('\n')?),
        None => None,
    };
    let loose_line = match lines.next() {
        Some(line) => Some(line.strip_suffix('\n')?),
        None => None,
    };
    let files_line = match lines.next() {
        Some(line) => Some(line.strip_suffix('\n')?),
        None => None,
    };
    let test_vault_line = match lines.next() {
        Some(line) => Some(line.strip_suffix('\n')?),
        None => None,
    };
    if lines.next().is_some() {
        return None;
    }
    let (key, value) = new_window_line.split_once('=')?;
    if key != "new_window" || !matches!(value, "true" | "false") {
        return None;
    }
    let new_window = value == "true";
    let (key, value) = vault_line.split_once('=')?;
    if key != "vault" {
        return None;
    }
    let vault = decode_path(value)?;
    let note = match note_line {
        Some(line) => {
            let (key, value) = line.split_once('=')?;
            if key != "note" {
                return None;
            }
            decode_path(value)?
        }
        None => None,
    };
    let loose = match loose_line {
        Some(line) => {
            let (key, value) = line.split_once('=')?;
            if key != "loose" || !matches!(value, "true" | "false") {
                return None;
            }
            value == "true"
        }
        None => false,
    };
    let files = match files_line {
        Some(line) => {
            let (key, value) = line.split_once('=')?;
            if key != "files" {
                return None;
            }
            if value.is_empty() {
                Vec::new()
            } else {
                value
                    .split(',')
                    .map(|part| decode_path(part).flatten())
                    .collect::<Option<Vec<_>>>()?
            }
        }
        None => Vec::new(),
    };
    let test_vault = match test_vault_line {
        Some(line) => {
            let (key, value) = line.split_once('=')?;
            if key != "test_vault" || !matches!(value, "true" | "false") {
                return None;
            }
            value == "true"
        }
        None => false,
    };
    Some(LaunchRequest {
        vault,
        new_window,
        note,
        loose,
        files,
        test_vault,
    })
}

/// The number of newline-terminated lines [`encode`] writes. The read loop and the encoder share it
/// so one cannot drift from the other (D279).
const REQUEST_LINES: usize = 6;
/// How long the reader waits for more of a request after the first line arrived. A completed older
/// request has no sixth line, and the sender waits for the acknowledgement, so the loop must stop on
/// a short silence rather than on EOF (D279 compatibility).
const REQUEST_IDLE: Duration = Duration::from_millis(50);

/// One poll services every ready handoff within this fixed budget (REQ-WIN-4 / D186). A client may not
/// extend a frame by trickling bytes, and many stalled clients may not multiply the window's latency.
const POLL_BUDGET: Duration = Duration::from_millis(300);
const MAX_REQUEST_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ack {
    Ok,
    Reject,
}

fn remaining(deadline: Instant) -> std::io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| std::io::Error::new(ErrorKind::TimedOut, "local IPC deadline expired"))
}

fn write_ack(stream: &mut LocalStream, ack: Ack, deadline: Instant) -> std::io::Result<()> {
    stream.set_write_timeout(Some(remaining(deadline)?))?;
    stream.write_all(match ack {
        Ack::Ok => b"ok\n",
        Ack::Reject => b"reject\n",
    })?;
    stream.flush()
}

fn read_ack(stream: &mut Socket, deadline: Instant) -> std::io::Result<Ack> {
    let mut bytes = Vec::with_capacity(7);
    let mut one = [0u8; 1];
    while bytes.len() < 7 {
        stream.set_read_timeout(Some(remaining(deadline)?))?;
        stream.read_exact(&mut one)?;
        bytes.push(one[0]);
        if one[0] == b'\n' {
            break;
        }
    }
    match bytes.as_slice() {
        b"ok\n" => Ok(Ack::Ok),
        b"reject\n" => Ok(Ack::Reject),
        _ => Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "malformed local IPC acknowledgement",
        )),
    }
}

/// Connect only to an AF_UNIX pathname endpoint, with a real deadline for a full accept queue.
fn connect_with_timeout(path: &Path, timeout: Duration) -> std::io::Result<Socket> {
    let socket = Socket::new(Domain::UNIX, Type::STREAM, None)?;
    let address = SockAddr::unix(path)?;
    socket.connect_timeout(&address, timeout)?;
    Ok(socket)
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
        let deadline = Instant::now() + POLL_BUDGET;
        while Instant::now() < deadline {
            let accepted = self
                .listener
                .as_ref()
                .expect("the primary listener is open while polling")
                .accept();
            let Ok((mut stream, _)) = accepted else {
                break;
            };
            let _ = stream.set_nonblocking(false);
            match self.read_request(&mut stream, deadline) {
                Some(request) => {
                    out.push(request);
                    if write_ack(&mut stream, Ack::Ok, deadline).is_err() {
                        // The sender cannot know this request was queued, so let it retry.
                        out.pop();
                    }
                }
                None => {
                    let _ = write_ack(&mut stream, Ack::Reject, deadline);
                }
            }
        }
        out
    }
}

impl Primary {
    fn read_request(&self, stream: &mut LocalStream, deadline: Instant) -> Option<LaunchRequest> {
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            if Instant::now() >= deadline || data.len() > MAX_REQUEST_BYTES {
                return None;
            }
            // The first read may wait for the client; after any bytes have arrived a short silence
            // means the request is complete. A newer sender writes five lines; an older one writes
            // two or three and then waits for our acknowledgement, so waiting for EOF would deadlock.
            let timeout = if data.is_empty() {
                remaining(deadline).ok()?
            } else {
                remaining(deadline).ok()?.min(REQUEST_IDLE)
            };
            stream.set_read_timeout(Some(timeout)).ok()?;
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    data.extend_from_slice(&buf[..n]);
                    if data.len() > MAX_REQUEST_BYTES {
                        return None;
                    }
                    // Count the token line too: the payload is `<token>\n` then the request lines.
                    if data.iter().filter(|&&b| b == b'\n').count() > REQUEST_LINES {
                        break;
                    }
                }
                // A short silence after the first bytes ends a complete older request.
                Err(e)
                    if data.contains(&b'\n')
                        && matches!(
                            e.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                        ) =>
                {
                    break;
                }
                Err(_) => return None,
            }
        }
        let text = String::from_utf8(data).ok()?;
        let (token, rest) = text.split_once('\n')?;
        tokens_equal(token, &self.token)
            .then(|| decode(rest))
            .flatten()
    }
}

impl Drop for Primary {
    fn drop(&mut self) {
        // Close the listener first so socket cleanup does not depend on platform handle-sharing rules.
        drop(self.listener.take());
        // Replacement uses the same inter-process lock. Without it, a new primary could publish between
        // the token check and the unlinks, and this old primary would delete the replacement's endpoint.
        // The try-lock, not the blocking one (F9/F12): a wedged holder must not hang process
        // exit (any thread, including panic unwinding) behind it.
        let Ok(_acquisition) = acquisition_lock_try(&self.acquire_file) else {
            // Fail closed: stale files are recoverable, deleting a live replacement is not.
            return;
        };
        if let LockState::Valid(token) = read_lock(&self.file)
            && tokens_equal(&token, &self.token)
        {
            let _ = std::fs::remove_file(&self.file);
            let _ = std::fs::remove_file(&self.socket);
        }
    }
}

enum LockState {
    Missing,
    Valid(String),
    Invalid(String),
}

fn read_lock(path: &Path) -> LockState {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return LockState::Missing,
        Err(error) => {
            return LockState::Invalid(format!("{} could not be read: {error}", path.display()));
        }
    };
    let mut lines = text.lines();
    if lines.next() != Some("local") {
        return LockState::Invalid(format!("{} is not a local endpoint", path.display()));
    }
    let Some(token) = lines.next() else {
        return LockState::Invalid(format!("{} has no token", path.display()));
    };
    if lines.next().is_some() {
        return LockState::Invalid(format!("{} has extra records", path.display()));
    }
    if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return LockState::Invalid(format!("{} has an invalid token", path.display()));
    }
    LockState::Valid(token.to_string())
}

/// How long one complete local connect/write/acknowledgement attempt may take. This is not a network
/// timeout: Unix-domain sockets never enter the TCP/IP stack. Five seconds retains D105's patient policy.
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
    /// The running instance acknowledged that it queued the request.
    Sent,
    /// No instance is there: the socket is missing or refused, with no readable live lock.
    NoInstance(Option<String>),
    /// A lock or endpoint may still belong to a live instance. The launch stops rather than taking it over.
    Unreachable(String),
}

/// Hand `request` to the instance named in the lock file at `file` over an AF_UNIX socket.
///
/// The lock file is read again on every attempt. Only a missing/refused endpoint proves staleness. An
/// invalid lock, a live socket without a readable lock, a rejected token, or a missing acknowledgement
/// fails closed. Every connect/write/acknowledgement attempt shares one five-second deadline.
fn forward(file: &Path, address: &EndpointPath, request: &LaunchRequest) -> Handoff {
    let socket = address.real();
    let mut attempts: Vec<String> = Vec::new();
    for attempt in 0..FORWARD_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(FORWARD_RETRY_DELAY);
        }
        match read_lock(file) {
            LockState::Invalid(why) => {
                return Handoff::Unreachable(format!("the lock file is unsafe to replace: {why}"));
            }
            LockState::Missing => {
                let started = Instant::now();
                match connect_with_timeout(address.path(), LOCAL_IO_TIMEOUT) {
                    Ok(_stream) => attempts.push(format!(
                        "attempt {attempt}: local socket {} accepts connections but its lock is missing \
                         after {} ms",
                        socket.display(),
                        started.elapsed().as_millis()
                    )),
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::NotFound | ErrorKind::ConnectionRefused
                        ) =>
                    {
                        return Handoff::NoInstance(if attempts.is_empty() {
                            None
                        } else {
                            Some(format!(
                                "the lock disappeared and its socket is gone after {} failed attempt(s): {}",
                                attempts.len(),
                                attempts.join("; ")
                            ))
                        });
                    }
                    Err(e) => attempts.push(attempt_failure(attempt, "connect", &e, started)),
                }
            }
            LockState::Valid(token) => {
                let started = Instant::now();
                let deadline = started + LOCAL_IO_TIMEOUT;
                let mut stream = match connect_with_timeout(address.path(), LOCAL_IO_TIMEOUT) {
                    Ok(stream) => stream,
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::NotFound | ErrorKind::ConnectionRefused
                        ) =>
                    {
                        return Handoff::NoInstance(Some(format!(
                            "local socket {} is gone: {e}",
                            socket.display()
                        )));
                    }
                    Err(e) => {
                        attempts.push(attempt_failure(attempt, "connect", &e, started));
                        continue;
                    }
                };
                let payload = format!("{token}\n{}", encode(request));
                let outcome = (|| -> std::io::Result<Ack> {
                    stream.set_write_timeout(Some(remaining(deadline)?))?;
                    stream.write_all(payload.as_bytes())?;
                    stream.flush()?;
                    read_ack(&mut stream, deadline)
                })();
                match outcome {
                    Ok(Ack::Ok) => return Handoff::Sent,
                    Ok(Ack::Reject) => {
                        return Handoff::Unreachable(
                            "the local instance rejected the lock token".to_string(),
                        );
                    }
                    Err(e) => {
                        attempts.push(attempt_failure(attempt, "acknowledgement", &e, started))
                    }
                }
            }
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
    let address =
        EndpointPath::new(&options.runtime_dir, &options.user).map_err(WorkspaceError::Ipc)?;
    let socket = address.real().to_path_buf();
    let acquire_file = options.runtime_dir.join(format!("{endpoint}.acquire"));
    match forward(&file, &address, request) {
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
    match forward(&file, &address, request) {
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
    let listener = LocalListener::bind(address.path()).map_err(io)?;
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
    use regolith_markdown_testkit::tempdir::scratch_root;

    /// F9/F12 (D349): the try-lock refuses at once while the blocking acquisition lock is
    /// held — that refusal is what `Primary::drop` acts on, so process exit cannot hang
    /// behind a wedged starter — and takes the lock once it is free.
    #[test]
    fn try_acquisition_lock_refuses_while_held_and_takes_it_once_free() {
        let dir = scratch_root().join(format!("regolith-instance-trylock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let path = dir.join("acquire.lock");
        let held = acquisition_lock(&path).expect("the blocking lock takes");
        let refused = acquisition_lock_try(&path);
        assert!(
            refused.is_err(),
            "a contended try-lock refuses instead of blocking: {refused:?}"
        );
        drop(held);
        let taken = acquisition_lock_try(&path).expect("a free try-lock takes");
        drop(taken);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requests_survive_the_wire_format() {
        let r = LaunchRequest {
            vault: Some(PathBuf::from("/tmp/my vault\u{e9}")),
            new_window: true,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        };
        assert_eq!(decode(&encode(&r)), Some(r));
        let none = LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        };
        assert_eq!(decode(&encode(&none)), Some(none));
    }

    #[test]
    fn an_older_two_line_request_still_decodes() {
        let r = decode("new_window=false\nvault=2f61\n").expect("two lines");
        assert_eq!(r.vault, Some(PathBuf::from("/a")));
        assert_eq!(r.note, None);
    }

    #[test]
    fn a_three_line_request_carries_its_note() {
        let r = LaunchRequest {
            vault: Some(PathBuf::from("/v")),
            new_window: false,
            note: Some(PathBuf::from("/v/notes/x.md")),
            loose: false,
            files: Vec::new(),
            test_vault: false,
        };
        let text = encode(&r);
        assert_eq!(decode(&text), Some(r));
        let empty = decode("new_window=true\nvault=2f76\nnote=\n").expect("empty note");
        assert_eq!(empty.note, None);
        assert!(empty.new_window);
    }

    #[test]
    fn req_win_4_a_six_line_request_carries_loose_files_and_the_test_vault_flag() {
        let r = LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: true,
            files: vec![
                PathBuf::from("/tmp/one-off/First file.md"),
                PathBuf::from("/tmp/one-off/Second.md"),
            ],
            test_vault: false,
        };
        let text = encode(&r);
        assert_eq!(text.lines().count(), 6);
        assert_eq!(decode(&text), Some(r));
        // A five-line request (no test_vault line) still decodes: it is the format from before the
        // built-in fixture vault fix and means an ordinary launch.
        let five =
            decode("new_window=false\nvault=\nnote=\nloose=true\nfiles=\n").expect("five lines");
        assert!(five.loose);
        assert!(five.files.is_empty());
        assert!(!five.test_vault);
        // A four-line request (no files line) still decodes: it is the format from before D279.
        let four = decode("new_window=false\nvault=\nnote=\nloose=true\n").expect("four lines");
        assert!(four.loose);
        assert!(four.files.is_empty());
        // An old three-line request is never mistaken for a loose one.
        let three = decode("new_window=false\nvault=\nnote=\n").expect("three lines");
        assert!(!three.loose);
    }

    #[test]
    fn a_test_vault_request_round_trips_over_the_wire() {
        let r = LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: true,
        };
        let text = encode(&r);
        assert!(text.ends_with("test_vault=true\n"), "{text}");
        assert_eq!(decode(&text), Some(r));
    }

    #[test]
    fn an_extra_or_malformed_line_is_refused() {
        assert_eq!(
            decode(
                "new_window=false\nvault=\nnote=\nloose=false\nfiles=\ntest_vault=false\nextra=1\n"
            ),
            None
        );
        assert_eq!(
            decode("new_window=false\nvault=\nnote=\nloose=false\nfiles=\nextra=1\n"),
            None
        );
        assert_eq!(
            decode("new_window=false\nvault=\nnote=\nloose=false\nfiles=\ntest_vault=yes\n"),
            None
        );
        assert_eq!(
            decode("new_window=false\nvault=\nnote=\nbogus=false\nfiles=\n"),
            None
        );
        assert_eq!(
            decode("new_window=false\nvault=\nnote=\nloose=false\nbogus=\n"),
            None
        );
    }

    /// D279: a payload can arrive over two reads (a socket read is not guaranteed to return the
    /// whole write). The old loop stopped after three newlines and dropped the note or the loose
    /// flag; the shared count and the short-silence ending keep every line.
    #[cfg(unix)]
    #[test]
    fn req_win_4_a_request_split_across_reads_keeps_every_line() {
        use std::os::unix::net::UnixStream;
        let (mut sender, mut receiver) = UnixStream::pair().expect("socket pair");
        let token = random_token();
        let primary = Primary {
            endpoint: "test".to_string(),
            listener: None,
            token: token.clone(),
            file: PathBuf::from("/nonexistent/lock"),
            socket: PathBuf::from("/nonexistent/sock"),
            acquire_file: PathBuf::from("/nonexistent/acquire"),
        };
        let request = LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: true,
            files: vec![PathBuf::from("/tmp/one-off/First.md")],
            test_vault: false,
        };
        let payload = format!("{token}\n{}", encode(&request));
        let split = payload.find("note=").expect("a note line");
        let (first, second) = payload.split_at(split);
        let (first, second) = (first.to_string(), second.to_string());
        let writer = std::thread::spawn(move || {
            use std::io::Write;
            sender.write_all(first.as_bytes()).expect("first part");
            std::thread::sleep(Duration::from_millis(10));
            sender.write_all(second.as_bytes()).expect("second part");
            sender.flush().expect("flush");
            // Keep the write side open briefly; the reader must stop on the count, not on EOF.
            std::thread::sleep(Duration::from_millis(200));
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        let read = primary.read_request(&mut receiver, deadline);
        writer.join().expect("writer");
        assert_eq!(read, Some(request));
    }

    #[test]
    fn req_win_4_malformed_lock_is_not_replaced() {
        let dir = scratch_root().join(format!("regolith-instance-garbage-{}", std::process::id()));
        create_private_dir(&dir).expect("scratch dir");
        let options = InstanceOptions {
            runtime_dir: dir.clone(),
            user: "garbage".to_string(),
        };
        let lock = dir.join(format!("{}.lock", endpoint_name("garbage")));
        std::fs::write(&lock, "not a local endpoint\n").expect("lock");
        let request = LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        };
        match acquire(&options, &request) {
            Err(WorkspaceError::Ipc(_)) => {}
            Err(other) => panic!("a different error: {other:?}"),
            Ok(_) => panic!("a malformed lock must fail closed"),
        }
        assert_eq!(
            std::fs::read_to_string(&lock).expect("lock is left alone"),
            "not a local endpoint\n"
        );
        assert!(!lock.with_extension("sock").exists());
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
            use regolith_markdown_testkit::tempdir::scratch_root;

            let dir =
                scratch_root().join(format!("regolith-instance-{name}-{}", std::process::id()));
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
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            };
            acquire(&options, &request)
        }

        #[test]
        fn req_win_4_connect_timeout_bounds_a_full_accept_queue() {
            let dir = scratch("connect-timeout");
            create_private_dir(&dir).expect("scratch dir");
            let socket = dir.join(format!("{}.sock", endpoint_name("private")));
            let address = SockAddr::unix(&socket).expect("socket address");
            let listener = Socket::new(Domain::UNIX, Type::STREAM, None).expect("listener socket");
            listener.bind(&address).expect("bind local listener");
            listener.listen(1).expect("tiny accept queue");
            let mut clients = Vec::new();
            let mut queue_full = None;
            for _ in 0..128 {
                let client = Socket::new(Domain::UNIX, Type::STREAM, None).expect("client socket");
                match client.connect_timeout(&address, Duration::from_millis(20)) {
                    Ok(()) => clients.push(client),
                    Err(error) => {
                        // Linux may report POLLHUP without SO_ERROR for a full AF_UNIX queue rather
                        // than ErrorKind::TimedOut. Either result proves the queue is saturated.
                        queue_full = Some(error);
                        break;
                    }
                }
            }
            assert!(
                !clients.is_empty() && queue_full.is_some(),
                "the listener's tiny accept queue was filled"
            );
            let start = Instant::now();
            let error = connect_with_timeout(&socket, Duration::from_millis(100))
                .expect_err("a full accept queue must not connect");
            assert!(
                !matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ),
                "a full queue is transient, not proof of a stale endpoint: {error}"
            );
            assert!(
                start.elapsed() < Duration::from_secs(1),
                "{:?}",
                start.elapsed()
            );
            drop(clients);
            drop(listener);
            let _ = std::fs::remove_dir_all(&dir);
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
