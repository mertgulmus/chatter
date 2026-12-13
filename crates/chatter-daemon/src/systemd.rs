use std::{
    ffi::{c_char, c_int, CStr, CString},
    io, ptr,
    time::{Duration, Instant},
};

#[link(name = "systemd")]
extern "C" {
    fn sd_device_new_from_syspath(device: *mut *mut libc::c_void, path: *const c_char) -> c_int;
    fn sd_device_get_property_value(
        device: *mut libc::c_void,
        key: *const c_char,
        value: *mut *const c_char,
    ) -> c_int;
    fn sd_device_unref(device: *mut libc::c_void) -> *mut libc::c_void;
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

// Match the seat used for IPC authorization. During a udev RUN action
// the current event properties can precede the database update.
pub fn on_local_seat(path: &std::path::Path) -> bool {
    if std::env::var_os("DEVNAME").is_some() && std::env::var_os("ACTION").is_some() {
        return std::env::var_os("ID_SEAT").is_none_or(|seat| seat == "seat0");
    }
    let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    let mut device = ptr::null_mut();
    let mut seat = ptr::null();
    // SAFETY: both strings are NUL terminated. The property is borrowed
    // from the device and compared before its sole reference is released.
    unsafe {
        if sd_device_new_from_syspath(&mut device, path.as_ptr()) < 0 {
            return false;
        }
        let result = sd_device_get_property_value(device, c"ID_SEAT".as_ptr(), &mut seat);
        let local = result == -libc::ENOENT
            || (result >= 0 && !seat.is_null() && CStr::from_ptr(seat) == c"seat0");
        sd_device_unref(device);
        local
    }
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
