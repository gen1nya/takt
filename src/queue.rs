//! Resolve one explicit selection, keeping the caller's order between entries.
#[cfg(not(windows))]
use gtk::glib::FilenameCollationKey;
use lofty::{config::ParseOptions, prelude::AudioFile, probe::Probe};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Play,
    Append,
}

#[cfg(windows)]
pub const AUDIO: &[&str] = &[
    "flac", "mp3", "mp2", "mp1", "ogg", "oga", "opus", "wav", "aac", "m4a", "m4b", "aif", "aiff",
    "aifc", "alac", "mka", "caf",
];
#[cfg(not(windows))]
pub const AUDIO: &[&str] = &[
    "flac", "mp3", "mp2", "ogg", "oga", "opus", "wav", "aac", "m4a", "m4b", "aif", "aiff", "aifc",
    "wma", "ape", "wv", "spx", "alac", "mpc", "mka",
];

fn audio(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| AUDIO.iter().any(|suffix| ext.eq_ignore_ascii_case(suffix)))
}

fn folder(dir: &Path) -> Vec<PathBuf> {
    let Ok(items) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut tracks: Vec<_> = items
        .flatten()
        .filter(|item| !item.file_name().as_encoded_bytes().starts_with(b"."))
        .filter(|item| audio(&item.path()))
        .filter(visible)
        .filter(|item| {
            item.file_type()
                .is_ok_and(|t| t.is_file() || (t.is_symlink() && item.path().is_file()))
        })
        .map(|item| item.path())
        .collect();
    #[cfg(windows)]
    tracks.sort_by(|a, b| {
        use std::os::windows::ffi::OsStrExt;
        // Match Explorer's ordering of numbered tracks.
        let name = |p: &Path| {
            p.file_name()
                .unwrap_or_default()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>()
        };
        let (a, b) = (name(a), name(b));
        // SAFETY: both UTF-16 names have a terminating NUL.
        unsafe { windows_sys::Win32::UI::Shell::StrCmpLogicalW(a.as_ptr(), b.as_ptr()) }.cmp(&0)
    });
    #[cfg(not(windows))]
    tracks.sort_by_cached_key(|path| {
        let name = path.file_name().unwrap_or_default();
        (
            FilenameCollationKey::from(name.to_string_lossy().to_lowercase()),
            name.to_owned(),
        )
    });
    tracks
}

fn visible(_entry: &fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        _entry
            .metadata()
            .is_ok_and(|m| m.file_attributes() & HIDDEN == 0)
    }
    #[cfg(not(windows))]
    true
}

pub fn expand(selection: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut tracks = Vec::new();
    for path in selection {
        if path.is_dir() {
            tracks.extend(folder(&path));
        } else if path.is_file() {
            tracks.push(path);
        }
    }
    tracks
}

pub fn remaining(current: &Path) -> Vec<PathBuf> {
    let Some(dir) = current.parent() else {
        return vec![];
    };
    folder(dir)
        .into_iter()
        .skip_while(|path| path != current)
        .skip(1)
        .collect()
}

// Invoked off the UI thread, only for the few visible rows.
pub fn duration(path: &Path) -> Option<u64> {
    let file = Probe::open(path)
        .ok()?
        .options(ParseOptions::new().read_cover_art(false).read_tags(false))
        .read()
        .ok()?;
    let ms = file.properties().duration().as_millis() as u64;
    (ms > 0).then_some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folders_are_shallow_natural_and_in_place() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("takt-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for name in [
            "10.flac",
            "2.FLAC",
            "1.wav",
            ".3.mp3",
            "cover.png",
            "mix.m3u",
        ] {
            fs::write(dir.join(name), []).unwrap();
        }
        fs::create_dir(dir.join("4.mp3")).unwrap();
        fs::write(dir.join("4.mp3/5.wav"), []).unwrap();
        let [a, b, c] = ["1.wav", "2.FLAC", "10.flac"].map(|s| dir.join(s));
        let input = vec![b.clone(), dir.clone(), a.clone()];
        assert_eq!(expand(input), [&b, &a, &b, &c, &a].map(|p| p.clone()));
        assert_eq!(remaining(&a), [b, c.clone()]);
        assert!(remaining(&c).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
