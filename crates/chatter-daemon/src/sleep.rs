//! Coordination with logind around system sleep.
//!
//! The daemon holds a delay inhibitor so that logind waits until it has
//! released the enrolled devices and lengthened the systemd watchdog before
//! the system sleeps. The kernel keeps advancing the monotonic clock while it
//! suspends and resumes devices with user space frozen, which can otherwise
//! expire the short watchdog. [logind inhibitor locks](https://systemd.io/INHIBITOR_LOCKS/)

use std::{
    os::fd::OwnedFd,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use zbus::blocking::{Connection, Proxy};

pub enum SleepEvent {
    /// The system is about to sleep. Drop the lock once ready.
    Preparing(Option<OwnedFd>),
    /// The system woke up, or the sleep attempt was cancelled.
    Resumed,
}

pub fn monitor() -> Receiver<SleepEvent> {
    let (sender, receiver) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("sleep-monitor".into())
        .spawn(move || {
            if let Err(error) = run(&sender) {
                eprintln!("Sleep coordination unavailable: {error}");
            }
        });
    if let Err(error) = spawned {
        eprintln!("Sleep coordination unavailable: {error}");
    }
    receiver
}

fn run(sender: &Sender<SleepEvent>) -> zbus::Result<()> {
    let connection = Connection::system()?;
    let manager = Proxy::new(
        &connection,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )?;
    // Subscribe before taking the lock so no PrepareForSleep can be missed.
    let signals = manager.receive_signal("PrepareForSleep")?;
    let mut lock = inhibit(&manager);
    for message in signals {
        let event = if message.body().deserialize::<bool>()? {
            SleepEvent::Preparing(lock.take())
        } else {
            lock = lock.or_else(|| inhibit(&manager));
            SleepEvent::Resumed
        };
        if sender.send(event).is_err() {
            break;
        }
    }
    Ok(())
}

fn inhibit(manager: &Proxy) -> Option<OwnedFd> {
    let what = (
        "sleep",
        "Keyboard Chatter Blocker",
        "Release input devices before sleep",
        "delay",
    );
    match manager.call::<_, _, zbus::zvariant::OwnedFd>("Inhibit", &what) {
        Ok(fd) => Some(fd.into()),
        Err(error) => {
            eprintln!("Could not take a sleep delay lock: {error}");
            None
        }
    }
}
