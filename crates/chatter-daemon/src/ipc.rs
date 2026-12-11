use std::{
    fs,
    io::{self, Read, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_SETTINGS: usize = 32 * 1024;
const MAX_MESSAGE: usize = 128 * 1024;
const MAX_CLIENTS: usize = 8;
const TIMEOUT: Duration = Duration::from_secs(2);
const VERSION: u16 = 1;

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    Settings,
    Apply { toml: String },
    Diagnostics,
    Resume,
    Release,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u16,
    request: Request,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
enum Reply {
    Ok { data: Value },
    Error { message: String },
}

pub fn request(path: &Path, request: Request) -> io::Result<Value> {
    let mut socket = UnixStream::connect(path)?;
    socket.set_read_timeout(Some(TIMEOUT))?;
    socket.set_write_timeout(Some(TIMEOUT))?;
    socket.write_all(&encode(&Envelope {
        version: VERSION,
        request,
    })?)?;
    let mut bytes = Vec::new();
    socket
        .take((MAX_MESSAGE + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_MESSAGE || bytes.last() != Some(&b'\n') {
        return Err(io::Error::other("invalid service response"));
    }
    match serde_json::from_slice(&bytes)? {
        Reply::Ok { data } => Ok(data),
        Reply::Error { message } => Err(io::Error::other(message)),
    }
}

fn encode(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(message)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_MESSAGE {
        return Err(io::Error::other("IPC message is too large"));
    }
    Ok(bytes)
}

pub struct Server {
    listener: UnixListener,
    path: PathBuf,
    clients: Vec<Client>,
}

impl Server {
    pub fn bind(path: &Path) -> io::Result<Self> {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("socket needs a parent directory"))?;
        let dir = fs::symlink_metadata(parent)?;
        // SAFETY: geteuid has no pointer arguments or preconditions.
        let uid = unsafe { libc::geteuid() };
        if !dir.is_dir() || dir.uid() != uid || dir.mode() & 0o022 != 0 {
            return Err(io::Error::other(
                "socket directory must be owned by the daemon and writable only by its owner",
            ));
        }
        let listener = UnixListener::bind(path)?;
        let server = Self {
            listener,
            path: path.to_owned(),
            clients: Vec::new(),
        };
        fs::set_permissions(path, fs::Permissions::from_mode(0o666))?;
        server.listener.set_nonblocking(true)?;
        Ok(server)
    }

    pub fn clear(&mut self) {
        self.clients.clear();
    }

    pub fn step(
        &mut self,
        active_uid: Option<libc::uid_t>,
        mut handle: impl FnMut(Request) -> io::Result<Value>,
    ) -> io::Result<()> {
        for _ in 0..MAX_CLIENTS {
            let socket = match self.listener.accept() {
                Ok((socket, _)) => socket,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            };
            let peer = getsockopt(&socket, PeerCredentials)?;
            if Some(peer.uid()) == active_uid && self.clients.len() < MAX_CLIENTS {
                socket.set_nonblocking(true)?;
                self.clients.push(Client {
                    socket,
                    deadline: Instant::now() + TIMEOUT,
                    input: Vec::new(),
                    output: None,
                });
            }
        }
        self.clients.retain_mut(|client| {
            Instant::now() < client.deadline && client.step(&mut handle).unwrap_or(false)
        });
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path).is_ok_and(|entry| entry.file_type().is_socket()) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

struct Client {
    socket: UnixStream,
    deadline: Instant,
    input: Vec<u8>,
    output: Option<(Vec<u8>, usize)>,
}

impl Client {
    fn step(&mut self, handle: &mut impl FnMut(Request) -> io::Result<Value>) -> io::Result<bool> {
        if let Some((bytes, written)) = &mut self.output {
            return match self.socket.write(&bytes[*written..]) {
                Ok(0) => Ok(false),
                Ok(count) => {
                    *written += count;
                    Ok(*written < bytes.len())
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(true),
                Err(error) => Err(error),
            };
        }
        let mut buffer = [0; 8192];
        let count = match self.socket.read(&mut buffer) {
            Ok(0) => return Ok(false),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(true),
            Err(error) => return Err(error),
        };
        self.input.extend_from_slice(&buffer[..count]);
        let result = if self.input.len() > MAX_MESSAGE {
            Err(io::Error::other("IPC message is too large"))
        } else if let Some(end) = self.input.iter().position(|&byte| byte == b'\n') {
            if end + 1 != self.input.len() {
                Err(io::Error::other("expected exactly one IPC request"))
            } else {
                decode_request(&self.input).and_then(handle)
            }
        } else {
            return Ok(true);
        };
        let reply = match result {
            Ok(data) => Reply::Ok { data },
            Err(error) => Reply::Error {
                message: error.to_string(),
            },
        };
        self.output = Some((encode(&reply)?, 0));
        Ok(true)
    }
}

fn decode_request(bytes: &[u8]) -> io::Result<Request> {
    let envelope: Envelope = serde_json::from_slice(bytes)?;
    if envelope.version != VERSION {
        return Err(io::Error::other("unsupported IPC protocol version"));
    }
    Ok(envelope.request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_other_uids_and_drops_clients_on_seat_change() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("agent.sock");
        let mut server = Server::bind(&path).unwrap();
        let mut client = UnixStream::connect(&path).unwrap();
        // SAFETY: geteuid has no pointer arguments or preconditions.
        let uid = unsafe { libc::geteuid() };

        server
            .step(Some(uid ^ 1), |_| panic!("unauthorized request"))
            .unwrap();
        assert_eq!(client.read(&mut [0]).unwrap(), 0);

        let mut client = UnixStream::connect(&path).unwrap();
        server
            .step(Some(uid), |_| panic!("no request sent yet"))
            .unwrap();
        assert_eq!(server.clients.len(), 1);
        server.clear();
        assert_eq!(client.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn validates_version_before_dispatching() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("agent.sock");
        let mut server = Server::bind(&path).unwrap();
        // SAFETY: geteuid has no pointer arguments or preconditions.
        let uid = unsafe { libc::geteuid() };
        for version in [VERSION + 1, VERSION] {
            let mut client = UnixStream::connect(&path).unwrap();
            client.set_read_timeout(Some(TIMEOUT)).unwrap();
            client
                .write_all(
                    &encode(&Envelope {
                        version,
                        request: Request::Status,
                    })
                    .unwrap(),
                )
                .unwrap();
            for _ in 0..2 {
                server
                    .step(Some(uid), |request| {
                        assert_eq!(version, VERSION);
                        assert!(matches!(request, Request::Status));
                        Ok(json!({"armed": false}))
                    })
                    .unwrap();
            }
            let mut response = Vec::new();
            client.read_to_end(&mut response).unwrap();
            let response = serde_json::from_slice::<Reply>(&response).unwrap();
            if version == VERSION {
                assert!(matches!(response, Reply::Ok { data } if data == json!({"armed": false})));
            } else {
                assert!(
                    matches!(response, Reply::Error { message } if message.contains("version"))
                );
            }
        }
        drop(server);
        assert!(!path.exists());
    }
}
