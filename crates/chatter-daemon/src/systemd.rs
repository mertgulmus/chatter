use std::{
    ffi::{c_char, c_int, CStr, CString},
    io, ptr,
    time::{Duration, Instant},
};

#[link(name = "systemd")]
extern "C" {
    fn sd_seat_get_active(
        seat: *const c_char,
        session: *mut *mut c_char,
        uid: *mut libc::uid_t,
    ) -> c_int;
    fn sd_notify(unset_environment: c_int, state: *const c_char) -> c_int;
    fn sd_watchdog_enabled(unset_environment: c_int, usec: *mut u64) -> c_int;
}

#[derive(Eq, PartialEq)]
pub struct Session {
    pub uid: libc::uid_t,
    id: Vec<u8>,
}

pub fn active_session() -> Option<Session> {
    let mut uid = 0;
    let mut id = ptr::null_mut();
    // SAFETY: the seat is NUL terminated and both output pointers are writable.
    let result = unsafe { sd_seat_get_active(c"seat0".as_ptr(), &mut id, &mut uid) };
    if result < 0 || id.is_null() {
        return None;
    }
    // SAFETY: on success libsystemd returns an allocated C string owned by us.
    let id = unsafe {
        let bytes = CStr::from_ptr(id).to_bytes().to_vec();
        libc::free(id.cast());
        bytes
    };
    Some(Session { uid, id })
}

pub struct Watchdog {
    timeout: Option<Duration>,
    interval: Option<Duration>,
    last_ping: Instant,
}

impl Watchdog {
    pub fn ready() -> io::Result<Self> {
        let mut micros = 0;
        // SAFETY: micros is writable, and the environment is left untouched.
        let enabled = checked(unsafe { sd_watchdog_enabled(0, &mut micros) })? > 0;
        let notified = notify(c"READY=1")? > 0;
        let timeout = (enabled && notified).then(|| Duration::from_micros(micros));
        Ok(Self {
            timeout,
            interval: timeout.map(|timeout| timeout / 2),
            last_ping: Instant::now(),
        })
    }

    /// Pings now and changes the timeout systemd enforces, or restores the
    /// configured one with `None`.
    pub fn set_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        let Some(configured) = self.timeout else {
            return Ok(());
        };
        let timeout = timeout.unwrap_or(configured);
        let state = CString::new(format!("WATCHDOG=1\nWATCHDOG_USEC={}", timeout.as_micros()))
            .expect("formatted state has no NUL");
        if notify(&state)? == 0 {
            return Err(io::Error::other("systemd watchdog socket is unavailable"));
        }
        self.interval = Some(timeout / 2);
        self.last_ping = Instant::now();
        Ok(())
    }

    pub fn is_active(&self) -> bool {
        self.interval.is_some()
    }

    pub fn tick(&mut self) -> io::Result<()> {
        if self
            .interval
            .is_some_and(|interval| self.last_ping.elapsed() >= interval)
        {
            if notify(c"WATCHDOG=1")? == 0 {
                return Err(io::Error::other("systemd watchdog socket is unavailable"));
            }
            self.last_ping = Instant::now();
        }
        Ok(())
    }
}

fn notify(state: &CStr) -> io::Result<c_int> {
    // SAFETY: state is NUL terminated and valid for the duration of the call.
    checked(unsafe { sd_notify(0, state.as_ptr()) })
}

fn checked(result: c_int) -> io::Result<c_int> {
    if result < 0 {
        Err(io::Error::from_raw_os_error(-result))
    } else {
        Ok(result)
    }
}
