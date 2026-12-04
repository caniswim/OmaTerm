use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub fg: [u8; 3],
    pub bg: [u8; 3],
    pub cursor: [u8; 3],
    pub selection_fg: [u8; 3],
    pub selection_bg: [u8; 3],
    pub accent: [u8; 3],
    pub ansi: [[u8; 3]; 16],
}

fn rgb(value: &str) -> Option<[u8; 3]> {
    let value = value.trim().trim_matches('"').strip_prefix('#')?;
    if value.len() != 6 || !value.is_ascii() {
        return None;
    }
    let n = u32::from_str_radix(value, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

impl Palette {
    pub fn parse(config: &str, colors: &str) -> Option<Self> {
        let mut entries = [None; 16];
        let (mut fg, mut bg, mut cursor) = (None, None, None);
        let (mut select_fg, mut select_bg) = (None, None);
        for (key, value) in config.lines().filter_map(|line| line.split_once('=')) {
            match key.trim() {
                "background" => bg = rgb(value),
                "foreground" => fg = rgb(value),
                "cursor-color" => cursor = rgb(value),
                "selection-foreground" => select_fg = rgb(value),
                "selection-background" => select_bg = rgb(value),
                "palette" => {
                    if let Some((i, color)) = value.split_once('=') {
                        if let Some(slot) = i
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| entries.get_mut(i))
                        {
                            *slot = rgb(color);
                        }
                    }
                }
                _ => {}
            }
        }
        let mut ansi = [[0; 3]; 16];
        for (slot, entry) in ansi.iter_mut().zip(entries) {
            *slot = entry?;
        }
        let accent = colors
            .lines()
            .filter_map(|l| l.split_once('='))
            .find_map(|(k, v)| (k.trim() == "accent").then(|| rgb(v)).flatten())
            .unwrap_or(ansi[4]);
        Some(Self {
            selection_fg: select_fg.or(bg)?,
            selection_bg: select_bg.or(fg)?,
            fg: fg?,
            bg: bg?,
            cursor: cursor.or(fg)?,
            accent,
            ansi,
        })
    }
}

pub fn active_path() -> Result<PathBuf, String> {
    let home = env::var_os("HOME").ok_or("HOME ausente")?;
    let xdg = |var: &str, default: &str| {
        env::var_os(var)
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(&home).join(default))
    };
    [
        xdg("XDG_STATE_HOME", ".local/state"),
        xdg("XDG_CONFIG_HOME", ".config"),
    ]
    .into_iter()
    .map(|base| base.join("omarchy/current/theme"))
    .find(|dir| dir.join("ghostty.conf").is_file())
    .ok_or_else(|| "Tema ativo do Omarchy não encontrado (ghostty.conf).".into())
}

pub fn read(dir: &Path) -> Result<Palette, String> {
    let config = fs::read_to_string(dir.join("ghostty.conf")).map_err(|e| e.to_string())?;
    let colors = fs::read_to_string(dir.join("colors.toml")).unwrap_or_default();
    Palette::parse(&config, &colors)
        .ok_or_else(|| format!("Paleta incompleta em {}", dir.display()))
}

// Omarchy publishes themes by replacing files or the whole current/theme directory.
// Watch its parent as well, so a theme swap can re-arm the watch on the new inode.
pub struct Watch {
    stop: std::os::unix::net::UnixStream,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Watch {
    pub fn start(dir: &Path, wake: fn()) -> std::io::Result<Self> {
        Self::start_levels(dir, wake, 3)
    }
    pub fn start_levels(dir: &Path, wake: fn(), levels: usize) -> std::io::Result<Self> {
        use std::{
            ffi::CString,
            io,
            os::fd::{AsRawFd, FromRawFd, OwnedFd},
            os::unix::{ffi::OsStrExt, net::UnixStream},
        };
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let inotify = unsafe { OwnedFd::from_raw_fd(fd) };
        let paths: Vec<CString> = dir
            .ancestors()
            .take(levels)
            .map(|p| CString::new(p.as_os_str().as_bytes()))
            .collect::<Result<_, _>>()?;
        let arm = move |fd| {
            let mask = libc::IN_CLOSE_WRITE
                | libc::IN_MOVED_TO
                | libc::IN_DELETE_SELF
                | libc::IN_MOVE_SELF
                | libc::IN_CREATE;
            paths
                .iter()
                .filter(|p| unsafe { libc::inotify_add_watch(fd, p.as_ptr(), mask) >= 0 })
                .count()
        };
        if arm(fd) == 0 {
            return Err(io::Error::last_os_error());
        }
        let (stop, reader) = UnixStream::pair()?;
        let thread = std::thread::Builder::new()
            .name("theme-watch".into())
            .spawn(move || {
                let mut fds = [inotify.as_raw_fd(), reader.as_raw_fd()].map(|fd| libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                });
                let mut buf = [0u8; 8192];
                loop {
                    if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
                        if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                    if fds[1].revents != 0 {
                        break;
                    }
                    if fds[0].revents & libc::POLLIN == 0 {
                        break;
                    }
                    while unsafe { libc::read(fds[0].fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {
                    }
                    arm(fds[0].fd);
                    wake();
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stop.shutdown(std::net::Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
