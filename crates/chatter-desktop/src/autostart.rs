use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const ENTRY: &str = include_str!("../../../deploy/chatter-autostart.desktop");

pub fn path() -> Option<PathBuf> {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .map(|config| config.join("autostart/chatter-autostart.desktop"))
}

fn read(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(ENTRY.to_owned()),
        result => result,
    }
}

fn hidden_line(text: &str) -> io::Result<(usize, Option<usize>)> {
    let mut lines = text.lines().enumerate();
    let (header, _) = lines
        .find(|(_, line)| line.trim() == "[Desktop Entry]")
        .ok_or_else(|| io::Error::other("Invalid desktop autostart entry"))?;
    let hidden = lines
        .take_while(|(_, line)| !line.trim_start().starts_with('['))
        .find(|(_, line)| {
            line.split_once('=')
                .is_some_and(|(key, _)| key.trim() == "Hidden")
        });
    Ok((header, hidden.map(|(i, _)| i)))
}

pub fn enabled(path: &Path) -> io::Result<bool> {
    let text = read(path)?;
    let (_, hidden) = hidden_line(&text)?;
    Ok(!hidden
        .and_then(|i| text.lines().nth(i))
        .is_some_and(|line| line.split_once('=').unwrap().1.trim() == "true"))
}

pub fn set(path: &Path, enabled: bool) -> io::Result<()> {
    let text = read(path)?;
    let (header, hidden) = hidden_line(&text)?;
    let mut lines: Vec<_> = text.lines().collect();
    if let Some(i) = hidden {
        lines.remove(i);
    }
    lines.insert(
        header + 1,
        if enabled {
            "Hidden=false"
        } else {
            "Hidden=true"
        },
    );
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid autostart path"))?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    writeln!(tmp, "{}", lines.join("\n"))?;
    tmp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_toggle_preserves_custom_entry() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("autostart/test.desktop");
        assert!(enabled(&file).unwrap());
        set(&file, false).unwrap();
        assert!(!enabled(&file).unwrap());
        fs::write(&file, format!("{}X-Custom=1\n", read(&file).unwrap())).unwrap();
        set(&file, true).unwrap();
        assert!(enabled(&file).unwrap());
        assert!(read(&file).unwrap().contains("X-Custom=1"));
    }
}
