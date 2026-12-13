use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

use chatter_client::{
    protocol::{Blocked, Counts, Diagnostics},
    settings::{invalid, SettingsFile},
};
use chatter_filter::{Button, Decision, Input};
use evdev::KeyCode;

const MAX_RECENT: usize = 500;
const MAX_CSV_ROWS: usize = 5_000;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const CSV_HEADER: &str = "unix_ms,elapsed_us,input";

type Totals = BTreeMap<String, Counts>;
type Log = VecDeque<Blocked>;

#[derive(Default)]
pub struct History {
    session: Diagnostics,
    directory: Option<PathBuf>,
    stats: Option<io::Result<Saved<Totals>>>,
    log: Option<io::Result<Saved<Log>>>,
    save_stats: bool,
    save_log: bool,
    writer: Option<JoinHandle<io::Result<()>>>,
    flush_error: Option<String>,
}

#[derive(Clone)]
struct Saved<T> {
    path: PathBuf,
    data: T,
    dirty: bool,
}

impl<T: Default> Saved<T> {
    fn open(path: PathBuf, parse: impl FnOnce(&str) -> io::Result<T>) -> io::Result<Self> {
        let data = match File::open(&path) {
            Ok(file) => {
                let mut text = String::new();
                file.take((MAX_FILE_BYTES + 1) as u64)
                    .read_to_string(&mut text)?;
                if text.len() > MAX_FILE_BYTES {
                    return Err(invalid("diagnostics file is too large"));
                }
                parse(&text)?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => T::default(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            path,
            data,
            dirty: false,
        })
    }

    fn flush(&mut self, serialize: impl FnOnce(&T) -> io::Result<Vec<u8>>) -> io::Result<()> {
        if self.dirty {
            let parent = self
                .path
                .parent()
                .expect("diagnostics have a state directory");
            fs::create_dir_all(parent)?;
            write_atomic(&self.path, &serialize(&self.data)?)?;
            self.dirty = false;
        }
        Ok(())
    }
}

impl History {
    pub fn switch_session(&mut self, state: &Path, uid: Option<u32>, settings: &SettingsFile) {
        // The service releases all devices before changing seats.
        let _ = self.flush();
        self.session = Diagnostics::default();
        self.stats = None;
        self.log = None;
        self.flush_error = None;
        self.directory = uid.map(|uid| state.join("diagnostics").join(uid.to_string()));
        self.configure(settings);
    }

    pub fn configure(&mut self, settings: &SettingsFile) {
        let Some(directory) = &self.directory else {
            return;
        };
        // Keep loaded data until seat change. Re-enabling during a checkpoint
        // must not reload an older file or collect events from the disabled span.
        self.save_stats = settings.save_stats;
        self.save_log = settings.save_chatter_log;
        if settings.save_stats {
            self.stats.get_or_insert_with(|| {
                Saved::open(directory.join("stats.json"), |text| {
                    Ok(serde_json::from_str(text)?)
                })
            });
        }
        if settings.save_chatter_log {
            self.log
                .get_or_insert_with(|| Saved::open(directory.join("chatter_log.csv"), parse_csv));
        }
    }

    pub fn observe(&mut self, input: Input, decision: Decision) {
        if decision == Decision::Suppress {
            return;
        }
        let name = match input {
            Input::Button(Button::Key(code) | Button::Mouse(code)) => {
                format!("{:?}", KeyCode(code))
            }
            Input::VerticalWheel => String::from("wheel_change"),
        };
        increment(&mut self.session.counts, &name, decision);
        if let (true, Some(Ok(stats))) = (self.save_stats, &mut self.stats) {
            increment(&mut stats.data, &name, decision);
            stats.dirty = true;
        }

        if let Decision::Chatter { elapsed } = decision {
            self.session.live_blocked = self.session.live_blocked.saturating_add(1);
            let event = Blocked {
                input: name,
                elapsed_us: elapsed.as_micros().try_into().unwrap_or(u64::MAX),
                unix_ms: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis()
                    .try_into()
                    .unwrap_or(u64::MAX),
            };
            push_bounded(&mut self.session.recent, event.clone(), MAX_RECENT);
            if let (true, Some(Ok(log))) = (self.save_log, &mut self.log) {
                push_bounded(&mut log.data, event, MAX_CSV_ROWS);
                log.dirty = true;
            }
        }
    }

    pub fn snapshot(&self) -> Diagnostics {
        let stats = self
            .stats
            .as_ref()
            .filter(|_| self.save_stats)
            .and_then(|saved| saved.as_ref().ok());
        let log = self
            .log
            .as_ref()
            .filter(|_| self.save_log)
            .and_then(|saved| saved.as_ref().ok());
        let mut errors = Vec::new();
        if let (true, Some(Err(error))) = (self.save_stats, &self.stats) {
            errors.push(format!("Could not load saved stats: {error}"));
        }
        if let (true, Some(Err(error))) = (self.save_log, &self.log) {
            errors.push(format!("Could not load saved chatter log: {error}"));
        }
        if let Some(error) = &self.flush_error {
            errors.push(error.clone());
        }
        Diagnostics {
            counts: stats
                .map_or(&self.session.counts, |stats| &stats.data)
                .clone(),
            recent: match log {
                Some(log) => log
                    .data
                    .iter()
                    .skip(log.data.len().saturating_sub(MAX_RECENT))
                    .cloned()
                    .collect(),
                None => self.session.recent.clone(),
            },
            live_blocked: self.session.live_blocked,
            persistence_error: (!errors.is_empty()).then(|| errors.join(". ")),
        }
    }

    // At most one immutable snapshot is being written. New observations
    // accumulate in the live history and are included in the next checkpoint.
    pub fn checkpoint(&mut self) {
        if self
            .writer
            .as_ref()
            .is_some_and(|writer| !writer.is_finished())
        {
            return;
        }
        let _ = self.finish_write();
        let stats = self
            .stats
            .as_mut()
            .and_then(|s| s.as_mut().ok())
            .filter(|s| s.dirty);
        let log = self
            .log
            .as_mut()
            .and_then(|s| s.as_mut().ok())
            .filter(|s| s.dirty);
        if stats.is_none() && log.is_none() {
            return;
        }
        let mut totals = stats.as_deref().cloned();
        let mut events = log.as_deref().cloned();
        let writer = thread::Builder::new()
            .name("diagnostics".into())
            .spawn(move || {
                let counts = totals
                    .as_mut()
                    .map_or(Ok(()), |s| s.flush(|data| Ok(serde_json::to_vec(data)?)));
                let csv = events.as_mut().map_or(Ok(()), |s| s.flush(serialize_csv));
                counts.and(csv)
            });
        match writer {
            Ok(handle) => {
                self.writer = Some(handle);
                if let Some(stats) = stats {
                    stats.dirty = false;
                }
                if let Some(log) = log {
                    log.dirty = false;
                }
            }
            Err(error) => self.flush_error = Some(error.to_string()),
        }
    }

    // Only wait synchronously after releasing the input devices.
    pub fn flush(&mut self) -> io::Result<()> {
        let _ = self.finish_write();
        self.checkpoint();
        self.finish_write()?;
        match &self.flush_error {
            Some(error) => Err(io::Error::other(error.clone())),
            None => Ok(()),
        }
    }

    fn finish_write(&mut self) -> io::Result<()> {
        let Some(writer) = self.writer.take() else {
            return Ok(());
        };
        let result = writer
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("diagnostics writer panicked")));
        if result.is_err() {
            if let Some(Ok(stats)) = &mut self.stats {
                stats.dirty = true;
            }
            if let Some(Ok(log)) = &mut self.log {
                log.dirty = true;
            }
        }
        let error = result
            .as_ref()
            .err()
            .map(|error| format!("Could not save diagnostics: {error}"));
        if error != self.flush_error {
            if let Some(error) = &error {
                eprintln!("{error}");
            }
            self.flush_error = error;
        }
        result
    }
}

fn increment(counts: &mut Totals, name: &str, decision: Decision) {
    let count = counts.entry(name.to_owned()).or_default();
    match decision {
        Decision::Forward => count.forwarded = count.forwarded.saturating_add(1),
        Decision::Chatter { .. } => count.blocked = count.blocked.saturating_add(1),
        Decision::Suppress => {}
    }
}

fn push_bounded(log: &mut Log, event: Blocked, max: usize) {
    if log.len() == max {
        log.pop_front();
    }
    log.push_back(event);
}

fn parse_csv(text: &str) -> io::Result<Log> {
    let mut lines = text.lines();
    if lines.next() != Some(CSV_HEADER) {
        return Err(invalid("invalid chatter CSV header"));
    }
    let mut log = Log::new();
    for line in lines {
        let mut fields = line.split(',');
        let mut number = || {
            fields
                .next()
                .and_then(|field| field.parse().ok())
                .ok_or_else(|| invalid("invalid chatter CSV timing"))
        };
        let unix_ms = number()?;
        let elapsed_us = number()?;
        let input = fields
            .next()
            .filter(|input| !input.is_empty())
            .ok_or_else(|| invalid("missing chatter CSV input"))?;
        if fields.next().is_some() {
            return Err(invalid("invalid chatter CSV row"));
        }
        push_bounded(
            &mut log,
            Blocked {
                input: input.to_owned(),
                elapsed_us,
                unix_ms,
            },
            MAX_CSV_ROWS,
        );
    }
    Ok(log)
}

fn serialize_csv(log: &Log) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    writeln!(data, "{CSV_HEADER}")?;
    for event in log {
        writeln!(
            data,
            "{},{},{}",
            event.unix_ms, event.elapsed_us, event.input
        )?;
    }
    Ok(data)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("file needs a parent directory"))?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    if let Err(error) = File::open(parent).and_then(|directory| directory.sync_all()) {
        eprintln!("Could not sync {}: {error}", parent.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, time::Duration};

    #[test]
    fn checkpoints_preserve_changes_while_writer_is_busy() {
        let state = tempfile::tempdir().unwrap();
        let mut history = History::default();
        let mut settings = SettingsFile::default();
        settings.save_stats = true;
        history.switch_session(state.path(), Some(1000), &settings);
        let input = Input::VerticalWheel;
        history.observe(input, Decision::Forward);
        history.checkpoint();
        settings.save_stats = false;
        history.configure(&settings);
        history.observe(input, Decision::Forward);
        settings.save_stats = true;
        history.configure(&settings);
        history.observe(input, Decision::Forward);
        history.flush().unwrap();
        history.switch_session(state.path(), Some(1000), &settings);
        assert_eq!(history.snapshot().counts["wheel_change"].forwarded, 2);
    }

    #[test]
    fn saves_only_opted_in_activity_and_restores_it_for_the_same_user() {
        let state = tempfile::tempdir().unwrap();
        let mut settings = SettingsFile::default();
        let mut history = History::default();
        let input = Input::Button(Button::Key(KeyCode::KEY_H.0));
        let blocked = Decision::Chatter {
            elapsed: Duration::from_micros(1234),
        };
        history.switch_session(state.path(), Some(1000), &settings);
        history.observe(input, blocked);
        history.flush().unwrap();
        assert_eq!(history.snapshot().counts["KEY_H"].blocked, 1);
        assert!(!state.path().join("diagnostics").exists());

        settings.save_stats = true;
        settings.save_chatter_log = true;
        history.configure(&settings);
        history.observe(input, Decision::Forward);
        history.observe(input, blocked);
        history.observe(input, Decision::Suppress);
        history.flush().unwrap();
        history.flush().unwrap();
        let csv = state.path().join("diagnostics/1000/chatter_log.csv");
        let log = fs::read_to_string(&csv).unwrap();
        assert_eq!(log.lines().count(), 2);
        assert!(log.lines().nth(1).unwrap().ends_with(",1234,KEY_H"));
        assert_eq!(
            fs::metadata(csv).unwrap().permissions().mode() & 0o777,
            0o600
        );
        drop(history);

        let mut history = History::default();
        history.switch_session(state.path(), Some(1001), &settings);
        assert!(history.snapshot().counts.is_empty());
        assert!(history.snapshot().recent.is_empty());
        history.switch_session(state.path(), Some(1000), &settings);
        let snapshot = history.snapshot();
        assert_eq!(snapshot.counts["KEY_H"].forwarded, 1);
        assert_eq!(snapshot.counts["KEY_H"].blocked, 1);
        assert_eq!(snapshot.recent.len(), 1);
        assert_eq!(snapshot.live_blocked, 0);

        settings.save_chatter_log = false;
        history.configure(&settings);
        history.observe(input, blocked);
        history.flush().unwrap();
        assert_eq!(history.snapshot().counts["KEY_H"].blocked, 2);
        assert_eq!(
            fs::read_to_string(state.path().join("diagnostics/1000/chatter_log.csv")).unwrap(),
            log
        );
    }

    #[test]
    fn retains_the_newest_csv_rows_and_bounds_the_ipc_history() {
        let state = tempfile::tempdir().unwrap();
        let mut settings = SettingsFile::default();
        settings.save_chatter_log = true;
        let mut history = History::default();
        history.switch_session(state.path(), Some(1000), &settings);
        for elapsed in 0..=MAX_CSV_ROWS {
            history.observe(
                Input::VerticalWheel,
                Decision::Chatter {
                    elapsed: Duration::from_micros(elapsed as u64),
                },
            );
        }
        history.flush().unwrap();
        let text =
            fs::read_to_string(state.path().join("diagnostics/1000/chatter_log.csv")).unwrap();
        let rows = parse_csv(&text).unwrap();
        assert_eq!(rows.len(), MAX_CSV_ROWS);
        assert_eq!(rows.front().unwrap().elapsed_us, 1);
        assert_eq!(history.snapshot().recent.len(), MAX_RECENT);
        assert_eq!(
            history.snapshot().recent.back().unwrap().elapsed_us,
            MAX_CSV_ROWS as u64
        );
    }
}
