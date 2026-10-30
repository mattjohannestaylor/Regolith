//! Single-instance handoff (REQ-WIN-4): the first process listens on a loopback port and records the
//! port and a secret token in a file in the runtime directory (never in a vault). A later launch reads
//! the file, connects and hands over its request. A stale file, whose port nobody answers, is replaced.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    if s.len() % 2 != 0 || !s.is_ascii() {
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
            if token == self.token {
                if let Some(req) = decode(rest) {
                    out.push(req);
                }
            }
        }
        out
    }
}

impl Drop for Primary {
    fn drop(&mut self) {
        // Remove the file only if it is still ours.
        if let Ok(text) = std::fs::read_to_string(&self.file) {
            if text.lines().nth(1) == Some(self.token.as_str()) {
                let _ = std::fs::remove_file(&self.file);
            }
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

pub(crate) fn acquire(options: &InstanceOptions, request: &LaunchRequest) -> Result<Instance, WorkspaceError> {
    let io = |e: std::io::Error| WorkspaceError::Ipc(e.to_string());
    std::fs::create_dir_all(&options.runtime_dir).map_err(io)?;
    let endpoint = endpoint_name(&options.user);
    let file = options.runtime_dir.join(format!("{endpoint}.lock"));
    if let Some((port, token)) = read_lock(&file) {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
            let payload = format!("{token}\n{}", encode(request));
            if stream.write_all(payload.as_bytes()).is_ok() && stream.flush().is_ok() {
                return Ok(Instance::Forwarded);
            }
        }
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(io)?;
    listener.set_nonblocking(true).map_err(io)?;
    let port = listener.local_addr().map_err(io)?.port();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let token = format!("{:016x}", fnv(format!("{nanos}-{}-{port}", std::process::id()).as_bytes()));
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
    fn endpoint_names_are_per_user_and_short() {
        assert_ne!(endpoint_name("a"), endpoint_name("b"));
        assert!(endpoint_name("a").len() <= 80);
    }
}
