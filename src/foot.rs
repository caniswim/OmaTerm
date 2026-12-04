//! Optional appearance and input settings shared with foot. OmaTerm opts in
//! through its own foot.ini, which may be a symlink to the user's foot.ini.
use crate::theme::Palette;
use std::{
    collections::HashMap,
    env, fs, io,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Profile {
    // Section-qualified keys preserve include order and local overrides.
    values: HashMap<(String, String), String>,
}

pub fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config"))
        .join("omaterm")
}

impl Profile {
    pub fn load(path: &Path) -> io::Result<Option<Self>> {
        if !path.try_exists()? {
            return Ok(None);
        }
        let mut profile = Self::default();
        profile.read(path, &mut Vec::new())?;
        Ok(Some(profile))
    }

    fn read(&mut self, path: &Path, active: &mut Vec<PathBuf>) -> io::Result<()> {
        let path = path.canonicalize()?;
        if active.contains(&path) || active.len() >= 16 {
            return Err(io::Error::other("foot.ini include cycle or nesting limit"));
        }
        active.push(path.clone());
        let mut section = String::from("main");
        for line in fs::read_to_string(&path)?.lines().map(str::trim) {
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            if let Some(s) = line.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                section = s.trim().to_lowercase();
                continue;
            }
            let Some((name, raw)) = line.split_once('=') else {
                continue;
            };
            let value = raw.trim();
            let key = name.trim();
            if section == "main" && key == "include" {
                let include = if let Some(subpath) = value.strip_prefix("~/") {
                    PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(subpath)
                } else {
                    path.parent().unwrap().join(value)
                };
                self.read(&include, active)?;
            } else {
                self.values
                    .insert((section.clone(), key.to_owned()), value.to_owned());
            }
        }
        active.pop();
        Ok(())
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.values
            .get(&(section.into(), key.into()))
            .map(String::as_str)
    }
    fn color_value(&self, key: &str) -> Option<&str> {
        self.get("colors-dark", key)
            .or_else(|| self.get("colors", key))
    }
    pub fn font(&self) -> (&str, f32) {
        let pattern = self.get("main", "font").unwrap_or("monospace:size=8");
        let primary = pattern.split(',').next().unwrap_or(pattern);
        let mut parts = primary.split(':');
        let family = parts.next().unwrap_or("monospace").trim();
        let size = parts
            .find_map(|p| p.strip_prefix("size=")?.parse::<f32>().ok())
            .filter(|s| s.is_finite() && *s > 0.)
            .unwrap_or(8.);
        (family, size)
    }
    pub fn padding(&self) -> [u32; 2] {
        self.get("main", "pad")
            .and_then(|p| p.split_whitespace().next()?.split_once('x'))
            .and_then(|(x, y)| Some([x.parse().ok()?, y.parse().ok()?]))
            .unwrap_or([2, 2])
    }
    pub fn opacity(&self) -> f32 {
        self.color_value("alpha")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|x| x.is_finite())
            .unwrap_or(1.)
            .clamp(0., 1.)
    }
    pub fn blur(&self) -> bool {
        matches!(self.color_value("blur"), Some("yes" | "true" | "on"))
    }
    pub fn return_bytes(&self, binding: &str) -> Option<Vec<u8>> {
        self.values.iter().find_map(|((s, bytes), keys)| {
            if s != "text-bindings" || !keys.split_whitespace().any(|key| key == binding) {
                return None;
            }
            let csi = bytes.strip_prefix(r"\x1b[")?;
            if !csi.is_ascii() {
                return None;
            }
            let mut out = b"\x1b[".to_vec();
            out.extend_from_slice(csi.as_bytes());
            Some(out)
        })
    }
    pub fn apply_colors(&self, palette: &mut Palette) {
        let color = |v: &str| -> Option<[u8; 3]> {
            let v = v.strip_prefix('#').unwrap_or(v);
            if v.len() != 6 {
                return None;
            }
            let [_, r, g, b] = u32::from_str_radix(v, 16).ok()?.to_be_bytes();
            Some([r, g, b])
        };
        for (name, slot) in [
            ("foreground", &mut palette.fg),
            ("background", &mut palette.bg),
            ("selection-foreground", &mut palette.selection_fg),
            ("selection-background", &mut palette.selection_bg),
        ] {
            if let Some(c) = self.color_value(name).and_then(color) {
                *slot = c;
            }
        }
        if let Some(c) = self
            .color_value("cursor")
            .and_then(|v| v.split_whitespace().nth(1))
            .and_then(color)
        {
            palette.cursor = c;
        }
        for (index, slot) in palette.ansi.iter_mut().enumerate() {
            let key = format!(
                "{}{}",
                if index < 8 { "regular" } else { "bright" },
                index % 8
            );
            if let Some(c) = self.color_value(&key).and_then(color) {
                *slot = c;
            }
        }
    }
}
