//! Wallpaper playlists: creation, reordering, scheduling, shuffle and repeat.
//!
//! Playlists persist as JSON (`playlists.json`) next to the library store.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use rand::prelude::IndexedRandom;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use wallpaper_core::WallpaperId;

/// Errors produced by playlist operations.
#[derive(Debug, Error)]
pub enum PlaylistError {
    #[error("playlist not found: {0}")]
    NotFound(String),
    #[error("wallpaper {0} is not part of the playlist")]
    NotInPlaylist(WallpaperId),
    #[error("playlist would be empty")]
    EmptyPlaylist,
    #[error("failed to read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("playlist file {path} is corrupted: {source}")]
    Corrupted {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

/// What happens after the last wallpaper in the playlist has played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    /// Restart from the beginning when the end is reached.
    All,
    /// Keep playing the same wallpaper.
    One,
}

/// Minimum automatic switching interval (seconds).
pub const MIN_INTERVAL_SECS: u64 = 10;
/// Default automatic switching interval (seconds).
pub const DEFAULT_INTERVAL_SECS: u64 = 300;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    /// Ordered wallpaper ids.
    pub wallpapers: Vec<WallpaperId>,
    /// Automatic switching interval in seconds (0 = never switch automatically).
    pub interval_secs: u64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl Playlist {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            wallpapers: Vec::new(),
            interval_secs: DEFAULT_INTERVAL_SECS,
            shuffle: false,
            repeat: RepeatMode::Off,
            created_at: chrono::Utc::now(),
        }
    }

    /// Insert a wallpaper at `index` (clamped), avoiding duplicates.
    pub fn add(&mut self, wallpaper: WallpaperId, index: Option<usize>) -> bool {
        if self.wallpapers.contains(&wallpaper) {
            return false;
        }
        match index {
            Some(i) if i <= self.wallpapers.len() => self.wallpapers.insert(i, wallpaper),
            _ => self.wallpapers.push(wallpaper),
        }
        true
    }

    /// Remove a wallpaper; errors if it is not present.
    pub fn remove(&mut self, wallpaper: &str) -> Result<(), PlaylistError> {
        let before = self.wallpapers.len();
        self.wallpapers.retain(|w| w != wallpaper);
        if self.wallpapers.len() == before {
            return Err(PlaylistError::NotInPlaylist(wallpaper.to_string()));
        }
        Ok(())
    }

    /// Move the entry at `from` to `to`.
    pub fn reorder(&mut self, from: usize, to: usize) -> Result<(), PlaylistError> {
        if from >= self.wallpapers.len() {
            return Err(PlaylistError::NotInPlaylist(format!("index {from}")));
        }
        let to = to.min(self.wallpapers.len() - 1);
        let item = self.wallpapers.remove(from);
        self.wallpapers.insert(to, item);
        Ok(())
    }

    /// Interval clamped to the supported range; 0 stays 0 (manual only).
    pub fn set_interval(&mut self, secs: u64) {
        self.interval_secs = if secs == 0 {
            0
        } else {
            secs.max(MIN_INTERVAL_SECS)
        };
    }

    /// The wallpaper that should play after `current`.
    ///
    /// * `current` — the id currently playing, or `None` to start the playlist.
    /// * `rand` — randomness source, injected so tests can be deterministic.
    pub fn next_after<R: rand::Rng>(
        &self,
        current: Option<&str>,
        rand: &mut R,
    ) -> Option<WallpaperId> {
        if self.wallpapers.is_empty() {
            return None;
        }

        if self.repeat == RepeatMode::One {
            return current
                .map(str::to_string)
                .or_else(|| self.wallpapers.first().cloned());
        }

        let current_index = current.and_then(|c| self.wallpapers.iter().position(|w| w == c));

        match current_index {
            None => Some(self.pick_random_or_first(rand)),
            Some(i) if i + 1 < self.wallpapers.len() => {
                if self.shuffle {
                    Some(self.pick_random_or_first(rand))
                } else {
                    Some(self.wallpapers[i + 1].clone())
                }
            }
            Some(_) => match self.repeat {
                RepeatMode::Off => None,
                _ => {
                    if self.shuffle {
                        Some(self.pick_random_or_first(rand))
                    } else {
                        Some(self.wallpapers[0].clone())
                    }
                }
            },
        }
    }

    fn pick_random_or_first<R: rand::Rng>(&self, rand: &mut R) -> WallpaperId {
        if self.shuffle && self.wallpapers.len() > 1 {
            self.wallpapers
                .choose(rand)
                .cloned()
                .unwrap_or_else(|| self.wallpapers[0].clone())
        } else {
            self.wallpapers[0].clone()
        }
    }

    /// Remove ids that are no longer in the library.
    pub fn prune_missing(&mut self, known: &HashSet<String>) -> usize {
        let before = self.wallpapers.len();
        self.wallpapers.retain(|w| known.contains(w));
        before - self.wallpapers.len()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PlaylistsFile {
    playlists: Vec<Playlist>,
}

/// The playlist collection with JSON persistence.
pub struct PlaylistStore {
    file: PlaylistsFile,
    path: PathBuf,
}

impl PlaylistStore {
    /// Open (or create) the store at `path`.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, PlaylistError> {
        let path = path.into();
        let file = if path.exists() {
            let raw = fs::read_to_string(&path).map_err(|source| PlaylistError::Read {
                path: path.clone(),
                source,
            })?;
            match serde_json::from_str::<PlaylistsFile>(&raw) {
                Ok(file) => file,
                Err(source) => {
                    let backup = path.with_extension("json.corrupt");
                    tracing::error!(
                        %source,
                        backup = %backup.display(),
                        "playlists corrupted; backing up and starting empty"
                    );
                    let _ = fs::rename(&path, &backup);
                    return Err(PlaylistError::Corrupted { path, source });
                }
            }
        } else {
            PlaylistsFile::default()
        };
        Ok(Self { file, path })
    }

    /// Open, falling back to an empty store on error.
    pub fn open_or_empty(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        match Self::open(path.clone()) {
            Ok(store) => store,
            Err(err) => {
                tracing::error!(%err, "starting with no playlists");
                Self {
                    file: PlaylistsFile::default(),
                    path,
                }
            }
        }
    }

    pub fn save(&self) -> Result<(), PlaylistError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|source| PlaylistError::Write {
                path: self.path.clone(),
                source,
            })?;
        }
        let raw = serde_json::to_string_pretty(&self.file).map_err(|err| PlaylistError::Write {
            path: self.path.clone(),
            source: std::io::Error::other(err.to_string()),
        })?;
        fs::write(&self.path, raw).map_err(|source| PlaylistError::Write {
            path: self.path.clone(),
            source,
        })
    }

    pub fn all(&self) -> &[Playlist] {
        &self.file.playlists
    }

    pub fn get(&self, id: &str) -> Option<&Playlist> {
        self.file.playlists.iter().find(|p| p.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Result<&mut Playlist, PlaylistError> {
        self.file
            .playlists
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| PlaylistError::NotFound(id.to_string()))
    }

    pub fn create(&mut self, name: impl Into<String>) -> &Playlist {
        let playlist = Playlist::new(name);
        tracing::info!(id = %playlist.id, name = %playlist.name, "playlist created");
        self.file.playlists.push(playlist);
        self.file.playlists.last().expect("just pushed")
    }

    pub fn delete(&mut self, id: &str) -> Result<Playlist, PlaylistError> {
        let idx = self
            .file
            .playlists
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| PlaylistError::NotFound(id.to_string()))?;
        Ok(self.file.playlists.remove(idx))
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), PlaylistError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(PlaylistError::EmptyPlaylist);
        }
        self.get_mut(id)?.name = name.to_string();
        Ok(())
    }

    /// Drop playlist entries whose wallpaper is no longer in the library.
    pub fn prune_missing(&mut self, known: &HashSet<String>) -> usize {
        self.file
            .playlists
            .iter_mut()
            .map(|p| p.prune_missing(known))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudy-playlists-test-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn create_rename_delete_round_trip() {
        let dir = temp_dir("crud");
        let path = dir.join("playlists.json");

        let mut store = PlaylistStore::open_or_empty(&path);
        let id = store.create("Morning").id.clone();
        store.rename(&id, "Evening").unwrap();
        store.save().unwrap();

        let mut reopened = PlaylistStore::open(&path).unwrap();
        assert_eq!(reopened.all().len(), 1);
        assert_eq!(reopened.get(&id).unwrap().name, "Evening");

        let deleted = reopened.delete(&id);
        assert!(deleted.is_ok());
    }

    #[test]
    fn add_is_deduplicated_and_ordered() {
        let mut p = Playlist::new("p");
        assert!(p.add("a".into(), None));
        assert!(!p.add("a".into(), None), "duplicate add is a no-op");
        p.add("b".into(), None);
        p.add("c".into(), Some(0));
        assert_eq!(p.wallpapers, vec!["c", "a", "b"]);
    }

    #[test]
    fn reorder_moves_entries() {
        let mut p = Playlist::new("p");
        for id in ["a", "b", "c"] {
            p.add(id.into(), None);
        }
        p.reorder(0, 2).unwrap();
        assert_eq!(p.wallpapers, vec!["b", "c", "a"]);
        assert!(p.reorder(9, 0).is_err());
    }

    #[test]
    fn interval_is_clamped() {
        let mut p = Playlist::new("p");
        p.set_interval(1);
        assert_eq!(p.interval_secs, MIN_INTERVAL_SECS);
        p.set_interval(0);
        assert_eq!(p.interval_secs, 0, "0 means manual switching");
        p.set_interval(900);
        assert_eq!(p.interval_secs, 900);
    }

    #[test]
    fn sequence_advances_and_stops_without_repeat() {
        let mut p = Playlist::new("p");
        for id in ["a", "b"] {
            p.add(id.into(), None);
        }
        let mut rng = StdRng::seed_from_u64(1);

        assert_eq!(p.next_after(None, &mut rng), Some("a".into()));
        assert_eq!(p.next_after(Some("a"), &mut rng), Some("b".into()));
        assert_eq!(p.next_after(Some("b"), &mut rng), None, "repeat off stops");
    }

    #[test]
    fn repeat_all_wraps_around() {
        let mut p = Playlist::new("p");
        for id in ["a", "b"] {
            p.add(id.into(), None);
        }
        p.repeat = RepeatMode::All;
        let mut rng = StdRng::seed_from_u64(1);
        assert_eq!(p.next_after(Some("b"), &mut rng), Some("a".into()));
    }

    #[test]
    fn repeat_one_stays_on_current() {
        let mut p = Playlist::new("p");
        for id in ["a", "b"] {
            p.add(id.into(), None);
        }
        p.repeat = RepeatMode::One;
        let mut rng = StdRng::seed_from_u64(1);
        assert_eq!(p.next_after(Some("b"), &mut rng), Some("b".into()));
        assert_eq!(p.next_after(None, &mut rng), Some("a".into()));
    }

    #[test]
    fn shuffle_returns_valid_entries() {
        let mut p = Playlist::new("p");
        for id in ["a", "b", "c"] {
            p.add(id.into(), None);
        }
        p.shuffle = true;
        let mut rng = StdRng::seed_from_u64(42);
        for _ in 0..20 {
            let next = p.next_after(Some("a"), &mut rng).unwrap();
            assert!(p.wallpapers.contains(&next));
        }
    }

    #[test]
    fn prune_missing_removes_unknown_ids() {
        let mut p = Playlist::new("p");
        for id in ["a", "b", "c"] {
            p.add(id.into(), None);
        }
        let known: HashSet<String> = ["a".to_string(), "c".to_string()].into_iter().collect();
        assert_eq!(p.prune_missing(&known), 1);
        assert_eq!(p.wallpapers, vec!["a", "c"]);
    }

    #[test]
    fn corrupted_store_backs_up() {
        let dir = temp_dir("corrupt");
        let path = dir.join("playlists.json");
        fs::write(&path, "nope").unwrap();
        assert!(PlaylistStore::open(&path).is_err());
        assert!(dir.join("playlists.json.corrupt").exists());
    }

    #[test]
    fn missing_wallpapers_rejected_on_remove() {
        let mut p = Playlist::new("p");
        assert!(p.remove("zz").is_err());
    }
}
