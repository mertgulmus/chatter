use std::{
    env,
    path::PathBuf,
    process::{Child, Command, Stdio},
};

pub struct ChatterSound {
    path: Option<PathBuf>,
    player: Option<Child>,
}

impl ChatterSound {
    pub fn new() -> Self {
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
        let path = config
            .map(|config| config.join("chatter/chatter.wav"))
            .filter(|path| path.is_file());
        Self { path, player: None }
    }

    pub fn update(&mut self, new_chatter: bool) {
        if let Some(player) = &mut self.player {
            match player.try_wait() {
                Ok(None) => return,
                Ok(Some(_)) => self.player = None,
                Err(error) => {
                    eprintln!("Could not check chatter sound playback: {error}");
                    return;
                }
            }
        }
        if let Some(path) = self.path.as_ref().filter(|_| new_chatter) {
            match Command::new("pw-play")
                .arg("--")
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
            {
                Ok(player) => self.player = Some(player),
                Err(error) => {
                    eprintln!("Could not play {}: {error}", path.display());
                    self.path = None;
                }
            }
        }
    }
}

impl Drop for ChatterSound {
    fn drop(&mut self) {
        if let Some(player) = &mut self.player {
            let _ = player.kill();
            let _ = player.wait();
        }
    }
}
