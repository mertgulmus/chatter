use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SOCKET_PATH: &str = "/run/chatter/agent.sock";

pub const MAX_SETTINGS: usize = 32 * 1024;
pub const MAX_MESSAGE: usize = 128 * 1024;
pub const TIMEOUT: Duration = Duration::from_secs(2);
pub const VERSION: u16 = 1;

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    Settings,
    Apply {
        toml: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<String>,
    },
    Diagnostics,
    SetBypass {
        reason: Option<BypassReason>,
    },
    Resume,
    ResumeAtStartup,
    Release,
    AgentQuit,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub version: u16,
    pub request: Request,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Reply {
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

pub fn encode(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(message)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_MESSAGE {
        return Err(io::Error::other("IPC message is too large"));
    }
    Ok(bytes)
}

pub fn decode_request(bytes: &[u8]) -> io::Result<Request> {
    let envelope: Envelope = serde_json::from_slice(bytes)?;
    if envelope.version != VERSION {
        return Err(io::Error::other("unsupported IPC protocol version"));
    }
    Ok(envelope.request)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Status {
    pub armed: bool,
    pub enrolled: usize,
    #[serde(default)]
    pub automatic: bool,
    #[serde(default)]
    pub mouse_selected: bool,
    pub forwarding: usize,
    pub filter_enabled: bool,
    pub release_reason: Option<String>,
    pub watchdog: bool,
    #[serde(default)]
    pub awaiting_permissions: bool,
    #[serde(default)]
    pub temporary_bypass: bool,
    #[serde(default)]
    pub holding_block: bool,
    #[serde(default)]
    pub window_toggles: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bypass_reason: Option<BypassReason>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BypassReason {
    Fullscreen,
    Focused { executable: String },
    Running { executable: String },
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Diagnostics {
    pub counts: BTreeMap<String, Counts>,
    pub recent: VecDeque<Blocked>,
    #[serde(default)]
    pub live_blocked: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persistence_error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Counts {
    pub forwarded: u64,
    pub blocked: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Blocked {
    pub input: String,
    pub elapsed_us: u64,
    pub unix_ms: u64,
}

pub fn status(path: &Path) -> io::Result<Status> {
    Ok(serde_json::from_value(request(path, Request::Status)?)?)
}

pub fn diagnostics(path: &Path) -> io::Result<Diagnostics> {
    Ok(serde_json::from_value(request(
        path,
        Request::Diagnostics,
    )?)?)
}

pub fn settings(path: &Path) -> io::Result<crate::settings::SettingsFile> {
    let value = request(path, Request::Settings)?;
    let toml = value
        .as_str()
        .ok_or_else(|| io::Error::other("service returned invalid settings"))?;
    crate::settings::SettingsFile::from_toml(toml)
}
