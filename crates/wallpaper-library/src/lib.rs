//! The user's wallpaper library.
//!
//! The library stores *metadata only*: entries reference wallpapers at their
//! original location on disk and never move or delete them implicitly.
//! Thumbnails are generated into a separate cache directory.
//!
//! Persistence is a single JSON document (`library.json`) so the data stays
//! human-readable and easy to back up; SQLite is deliberately avoided until a
//! real query workload demands it.

use std::collections::HashSet;
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use wallpaper_core::{WallpaperId, WallpaperKind};

/// Maximum width of generated thumbnails (height scales proportionally).
const THUMBNAIL_WIDTH: u32 = 480;

/// Errors produced by library operations.
#[derive(Debug, Error)]
pub enum LibraryError {
    #[error("unsupported file format: {0}")]
    UnsupportedFormat(String),
    #[error("file not found: {0}")]
    FileNotFound(PathBuf),
    #[error("wallpaper not found in library: {0}")]
    NotFound(WallpaperId),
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
    #[error("library file {path} is corrupted: {source}")]
    Corrupted {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("failed to generate thumbnail: {0}")]
    Thumbnail(String),
}

/// Sort order for library listings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortKey {
    #[default]
    DateAddedDesc,
    DateAddedAsc,
    NameAsc,
    NameDesc,
    TypeAsc,
}

/// A single library entry. This mirrors what the UI shows as a card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallpaperEntry {
    pub id: WallpaperId,
    pub title: String,
    /// Original file location; the library never moves this file.
    pub path: PathBuf,
    pub kind: WallpaperKind,
    pub category: String,
    pub added_at: DateTime<Utc>,
    pub favorite: bool,
    /// Pixel dimensions when known (still images).
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub file_size: u64,
    /// Cached thumbnail path, if one has been generated.
    pub thumbnail: Option<PathBuf>,
    /// True when the source file no longer exists on disk. Computed when the
    /// entry is returned from a query; not persisted as authoritative state.
    #[serde(default)]
    pub missing: bool,
}

impl WallpaperEntry {
    /// Resolution string used by the UI, e.g. `3840 × 2160`.
    pub fn resolution_label(&self) -> Option<String> {
        Some(format!(
            "{} × {}",
            self.width?,
            self.height.expect("width set implies height set")
        ))
    }
}

/// Aggregated counts for the dashboard.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryStats {
    pub total: usize,
    pub favorites: usize,
    pub static_count: usize,
    pub video_count: usize,
    pub animated_count: usize,
    /// Entries whose source file no longer exists on disk.
    pub missing: usize,
}

/// Sort/filter helpers shared by commands and the UI.
#[derive(Debug, Clone, Default)]
pub struct LibraryQuery {
    pub search: Option<String>,
    pub kind: Option<WallpaperKind>,
    pub favorites_only: bool,
    pub sort: SortKey,
}

/// Supported wallpaper file extensions per kind.
pub const SUPPORTED_EXTENSIONS: &[(&str, WallpaperKind)] = &[
    ("jpg", WallpaperKind::Static),
    ("jpeg", WallpaperKind::Static),
    ("png", WallpaperKind::Static),
    ("webp", WallpaperKind::Static),
    ("bmp", WallpaperKind::Static),
    ("gif", WallpaperKind::Animated),
    ("mp4", WallpaperKind::Video),
    ("webm", WallpaperKind::Video),
];

/// Classify a path by extension, returning `None` when unsupported.
pub fn kind_for_path(path: &Path) -> Option<WallpaperKind> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    SUPPORTED_EXTENSIONS
        .iter()
        .find(|(e, _)| *e == ext)
        .map(|(_, kind)| *kind)
}

/// The in-memory library plus its on-disk representation.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct LibraryFile {
    entries: Vec<WallpaperEntry>,
}

pub struct Library {
    file: LibraryFile,
    store_path: PathBuf,
    thumbnail_dir: PathBuf,
}

impl Library {
    /// Open (or create) the library stored at `store_path`.
    ///
    /// A corrupted store is backed up to `library.json.corrupt` and the
    /// library starts empty rather than failing hard.
    pub fn open(
        store_path: impl Into<PathBuf>,
        thumbnail_dir: impl Into<PathBuf>,
    ) -> Result<Self, LibraryError> {
        let store_path = store_path.into();
        let thumbnail_dir = thumbnail_dir.into();
        let file = if store_path.exists() {
            let raw = fs::read_to_string(&store_path).map_err(|source| LibraryError::Read {
                path: store_path.clone(),
                source,
            })?;
            match serde_json::from_str::<LibraryFile>(&raw) {
                Ok(file) => file,
                Err(source) => {
                    let backup = store_path.with_extension("json.corrupt");
                    tracing::error!(
                        %source,
                        backup = %backup.display(),
                        "library store corrupted; backing it up and starting empty"
                    );
                    let _ = fs::rename(&store_path, &backup);
                    return Err(LibraryError::Corrupted {
                        path: store_path,
                        source,
                    });
                }
            }
        } else {
            LibraryFile::default()
        };
        Ok(Self {
            file,
            store_path,
            thumbnail_dir,
        })
    }

    /// Open the library, falling back to an empty one on error.
    pub fn open_or_empty(
        store_path: impl Into<PathBuf>,
        thumbnail_dir: impl Into<PathBuf>,
    ) -> Self {
        let store_path = store_path.into();
        let thumbnail_dir = thumbnail_dir.into();
        match Self::open(store_path.clone(), thumbnail_dir.clone()) {
            Ok(lib) => lib,
            Err(err) => {
                tracing::error!(%err, "starting with an empty library");
                Self {
                    file: LibraryFile::default(),
                    store_path,
                    thumbnail_dir,
                }
            }
        }
    }

    pub fn store_path(&self) -> &Path {
        &self.store_path
    }

    pub fn thumbnail_dir(&self) -> &Path {
        &self.thumbnail_dir
    }

    /// Persist the library to disk.
    pub fn save(&self) -> Result<(), LibraryError> {
        if let Some(parent) = self.store_path.parent() {
            fs::create_dir_all(parent).map_err(|source| LibraryError::Write {
                path: self.store_path.clone(),
                source,
            })?;
        }
        let raw = serde_json::to_string_pretty(&self.file).map_err(|err| LibraryError::Write {
            path: self.store_path.clone(),
            source: std::io::Error::other(err.to_string()),
        })?;
        fs::write(&self.store_path, raw).map_err(|source| LibraryError::Write {
            path: self.store_path.clone(),
            source,
        })
    }

    pub fn entries(&self) -> &[WallpaperEntry] {
        &self.file.entries
    }

    pub fn len(&self) -> usize {
        self.file.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.file.entries.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&WallpaperEntry> {
        self.file.entries.iter().find(|e| e.id == id)
    }

    /// Import a file into the library. The file itself is left untouched.
    pub fn import(&mut self, source: &Path) -> Result<WallpaperEntry, LibraryError> {
        if !source.exists() {
            return Err(LibraryError::FileNotFound(source.to_path_buf()));
        }
        let kind = kind_for_path(source)
            .ok_or_else(|| LibraryError::UnsupportedFormat(extension_label(source)))?;

        // Ignore duplicates: re-importing the same path updates nothing.
        let canonical = source.to_path_buf();
        if let Some(existing) = self.file.entries.iter().find(|e| e.path == canonical) {
            tracing::debug!(id = %existing.id, path = %source.display(), "already imported");
            return Ok(existing.clone());
        }

        let meta = fs::metadata(source).map_err(|source_err| LibraryError::Read {
            path: source.to_path_buf(),
            source: source_err,
        })?;

        let (width, height) = match kind {
            WallpaperKind::Static => image_size(source).ok(),
            _ => None,
        }
        .map(|(w, h)| (Some(w), Some(h)))
        .unwrap_or((None, None));

        let title = source
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".to_string());

        let id = uuid::Uuid::new_v4().to_string();
        let mut entry = WallpaperEntry {
            id: id.clone(),
            title,
            path: canonical,
            kind,
            category: default_category(kind),
            added_at: Utc::now(),
            favorite: false,
            width,
            height,
            file_size: meta.len(),
            thumbnail: None,
            missing: false,
        };

        // Thumbnails are best-effort: a failure must not block the import.
        match self.generate_thumbnail(&entry) {
            Ok(Some(path)) => entry.thumbnail = Some(path),
            Ok(None) => {}
            Err(err) => tracing::warn!(%err, id = %id, "thumbnail generation failed"),
        }

        self.file.entries.push(entry.clone());
        tracing::info!(id = %id, path = %entry.path.display(), "wallpaper imported");
        Ok(entry)
    }

    /// Remove a library entry. The source file is only deleted when
    /// `delete_file` is explicitly set by the user.
    pub fn remove(&mut self, id: &str, delete_file: bool) -> Result<WallpaperEntry, LibraryError> {
        let idx = self
            .file
            .entries
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| LibraryError::NotFound(id.to_string()))?;
        let entry = self.file.entries.remove(idx);

        if let Some(thumb) = &entry.thumbnail {
            let _ = fs::remove_file(thumb);
        }
        if delete_file {
            if let Err(err) = fs::remove_file(&entry.path) {
                tracing::error!(%err, path = %entry.path.display(), "failed to delete source file");
                return Err(LibraryError::Read {
                    path: entry.path.clone(),
                    source: err,
                });
            }
            tracing::info!(path = %entry.path.display(), "source file deleted by user request");
        }
        Ok(entry)
    }

    /// Toggle the favourite flag; returns the new value.
    pub fn toggle_favorite(&mut self, id: &str) -> Result<bool, LibraryError> {
        let entry = self
            .file
            .entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| LibraryError::NotFound(id.to_string()))?;
        entry.favorite = !entry.favorite;
        let favorite = entry.favorite;
        Ok(favorite)
    }

    /// Rename a wallpaper's display title.
    pub fn rename(&mut self, id: &str, title: &str) -> Result<(), LibraryError> {
        let entry = self
            .file
            .entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| LibraryError::NotFound(id.to_string()))?;
        entry.title = title.trim().to_string();
        Ok(())
    }

    /// Entries whose source file disappeared from disk.
    pub fn find_missing(&self) -> Vec<WallpaperId> {
        self.file
            .entries
            .iter()
            .filter(|e| !e.path.exists())
            .map(|e| e.id.clone())
            .collect()
    }

    /// Drop entries whose source file no longer exists.
    pub fn prune_missing(&mut self) -> usize {
        let before = self.file.entries.len();
        self.file.entries.retain(|e| e.path.exists());
        before - self.file.entries.len()
    }

    /// Apply search, filtering and sorting.
    pub fn query(&self, q: &LibraryQuery) -> Vec<WallpaperEntry> {
        let mut out: Vec<WallpaperEntry> = self
            .file
            .entries
            .iter()
            .filter(|e| {
                if q.favorites_only && !e.favorite {
                    return false;
                }
                if let Some(kind) = q.kind {
                    if e.kind != kind {
                        return false;
                    }
                }
                if let Some(term) = q.search.as_ref().filter(|t| !t.trim().is_empty()) {
                    let term = term.to_lowercase();
                    if !e.title.to_lowercase().contains(&term)
                        && !e.path.to_string_lossy().to_lowercase().contains(&term)
                    {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .map(|mut entry| {
                // Fresh on every query so deleted/moved files are obvious.
                entry.missing = !entry.path.exists();
                entry
            })
            .collect();

        out.sort_by(|a, b| match q.sort {
            SortKey::DateAddedDesc => b.added_at.cmp(&a.added_at),
            SortKey::DateAddedAsc => a.added_at.cmp(&b.added_at),
            SortKey::NameAsc => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            SortKey::NameDesc => b.title.to_lowercase().cmp(&a.title.to_lowercase()),
            SortKey::TypeAsc => a.kind.label().cmp(b.kind.label()),
        });
        out
    }

    /// The most recently added entries.
    pub fn recent(&self, limit: usize) -> Vec<WallpaperEntry> {
        let mut q = LibraryQuery {
            sort: SortKey::DateAddedDesc,
            ..Default::default()
        };
        q.search = None;
        let mut all = self.query(&q);
        all.truncate(limit);
        all
    }

    /// Dashboard statistics.
    pub fn stats(&self) -> LibraryStats {
        let mut stats = LibraryStats {
            total: self.file.entries.len(),
            ..Default::default()
        };
        for entry in &self.file.entries {
            if entry.favorite {
                stats.favorites += 1;
            }
            match entry.kind {
                WallpaperKind::Static => stats.static_count += 1,
                WallpaperKind::Video => stats.video_count += 1,
                WallpaperKind::Animated => stats.animated_count += 1,
            }
            if !entry.path.exists() {
                stats.missing += 1;
            }
        }
        stats
    }

    /// Generate (or refresh) the thumbnail for an entry.
    fn generate_thumbnail(
        &mut self,
        entry: &WallpaperEntry,
    ) -> Result<Option<PathBuf>, LibraryError> {
        // Animated files have no thumbnail yet; images and videos do.
        if entry.kind == WallpaperKind::Animated {
            return Ok(None);
        }
        fs::create_dir_all(&self.thumbnail_dir).map_err(|source| LibraryError::Write {
            path: self.thumbnail_dir.clone(),
            source,
        })?;

        let out = self.thumbnail_dir.join(format!("{}.jpg", entry.id));
        match entry.kind {
            WallpaperKind::Video => {
                // Grab one frame near the start with Media Foundation.
                let frame = windows_platform::capture_video_frame(&entry.path, 500)
                    .map_err(|err| LibraryError::Thumbnail(err.to_string()))?;
                let img = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba)
                    .ok_or_else(|| {
                        LibraryError::Thumbnail("decoded frame size mismatch".into())
                    })?;
                let thumb = image::DynamicImage::ImageRgba8(img)
                    .thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_WIDTH);
                thumb
                    .to_rgb8()
                    .save_with_format(&out, image::ImageFormat::Jpeg)
                    .map_err(|err| LibraryError::Thumbnail(err.to_string()))?;
            }
            _ => {
                let img = image::open(&entry.path)
                    .map_err(|err| LibraryError::Thumbnail(err.to_string()))?;
                let thumb = img.thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_WIDTH);
                thumb
                    .to_rgb8()
                    .save_with_format(&out, image::ImageFormat::Jpeg)
                    .map_err(|err| LibraryError::Thumbnail(err.to_string()))?;
            }
        }
        Ok(Some(out))
    }

    /// Make sure an entry has a thumbnail on disk; generates it when missing.
    pub fn ensure_thumbnail(&mut self, id: &str) -> Result<Option<PathBuf>, LibraryError> {
        let idx = self
            .file
            .entries
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| LibraryError::NotFound(id.to_string()))?;
        if let Some(thumb) = &self.file.entries[idx].thumbnail {
            if thumb.exists() {
                return Ok(Some(thumb.clone()));
            }
        }
        let candidate = self.file.entries[idx].clone();
        match self.generate_thumbnail(&candidate)? {
            Some(path) => {
                self.file.entries[idx].thumbnail = Some(path.clone());
                Ok(Some(path))
            }
            None => Ok(None),
        }
    }

    /// Regenerate thumbnails for every image/video wallpaper missing one.
    pub fn refresh_thumbnails(&mut self) -> usize {
        let mut refreshed = 0;
        for idx in 0..self.file.entries.len() {
            let entry = &self.file.entries[idx];
            if entry.kind == WallpaperKind::Animated || entry.thumbnail.is_some() {
                continue;
            }
            let mut candidate = entry.clone();
            match self.generate_thumbnail(&candidate) {
                Ok(Some(path)) => {
                    candidate.thumbnail = Some(path);
                    self.file.entries[idx] = candidate;
                    refreshed += 1;
                }
                Ok(None) => {}
                Err(err) => tracing::warn!(%err, "thumbnail refresh failed"),
            }
        }
        refreshed
    }
}

fn extension_label(path: &Path) -> String {
    path.extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_else(|| "(no extension)".to_string())
}

fn default_category(kind: WallpaperKind) -> String {
    match kind {
        WallpaperKind::Static => "Image".to_string(),
        WallpaperKind::Video => "Video".to_string(),
        WallpaperKind::Animated => "Animated".to_string(),
    }
}

/// Read image dimensions without decoding the whole image.
fn image_size(path: &Path) -> Result<(u32, u32), image::ImageError> {
    let file = std::fs::File::open(path)?;
    let reader = BufReader::new(file);
    image::ImageReader::new(reader)
        .with_guessed_format()?
        .into_dimensions()
}

/// Milliseconds since UNIX epoch (helper for UI-facing timestamps).
pub fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Check whether two id lists overlap (used by playlist validation).
pub fn ids_exist<'a>(ids: impl IntoIterator<Item = &'a str>, library: &Library) -> bool {
    let known: HashSet<&str> = library.entries().iter().map(|e| e.id.as_str()).collect();
    ids.into_iter().all(|id| known.contains(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudy-lib-test-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Write a tiny valid PNG (1x1) to `path`.
    fn write_png(path: &Path) {
        let img = image::RgbImage::from_pixel(4, 2, image::Rgb([10, 20, 30]));
        img.save(path).unwrap();
    }

    fn write_text(path: &Path, content: &str) {
        let mut f = File::create(path).unwrap();
        f.write_all(content.as_bytes()).unwrap();
    }

    #[test]
    fn import_validates_extension() {
        let dir = temp_dir("ext");
        let bad = dir.join("notes.txt");
        write_text(&bad, "hello");
        let mut lib = Library::open_or_empty(dir.join("lib.json"), dir.join("thumbs"));
        assert!(matches!(
            lib.import(&bad),
            Err(LibraryError::UnsupportedFormat(_))
        ));
    }

    #[test]
    fn import_missing_file_fails() {
        let dir = temp_dir("missing");
        let mut lib = Library::open_or_empty(dir.join("lib.json"), dir.join("thumbs"));
        assert!(matches!(
            lib.import(&dir.join("nope.png")),
            Err(LibraryError::FileNotFound(_))
        ));
    }

    #[test]
    fn import_and_persist_round_trip() {
        let dir = temp_dir("roundtrip");
        let png = dir.join("Sunset.png");
        write_png(&png);

        let store = dir.join("lib.json");
        let mut lib = Library::open_or_empty(&store, dir.join("thumbs"));
        let entry = lib.import(&png).unwrap();
        assert_eq!(entry.title, "Sunset");
        assert_eq!(entry.kind, WallpaperKind::Static);
        assert_eq!(entry.width, Some(4));
        assert_eq!(entry.height, Some(2));
        assert!(entry.thumbnail.is_some(), "thumbnail should be generated");
        lib.save().unwrap();

        let reopened = Library::open(&store, dir.join("thumbs")).unwrap();
        assert_eq!(reopened.len(), 1);
        assert_eq!(reopened.entries()[0].id, entry.id);
    }

    #[test]
    fn duplicate_paths_are_ignored() {
        let dir = temp_dir("dup");
        let png = dir.join("a.png");
        write_png(&png);
        let mut lib = Library::open_or_empty(dir.join("lib.json"), dir.join("thumbs"));
        lib.import(&png).unwrap();
        lib.import(&png).unwrap();
        assert_eq!(lib.len(), 1);
    }

    #[test]
    fn remove_keeps_source_file_by_default() {
        let dir = temp_dir("remove");
        let png = dir.join("keep.png");
        write_png(&png);
        let mut lib = Library::open_or_empty(dir.join("lib.json"), dir.join("thumbs"));
        let entry = lib.import(&png).unwrap();

        lib.remove(&entry.id, false).unwrap();
        assert!(png.exists(), "source file must survive entry removal");
        assert_eq!(lib.len(), 0);
    }

    #[test]
    fn remove_deletes_source_file_only_on_explicit_request() {
        let dir = temp_dir("remove-delete");
        let png = dir.join("gone.png");
        write_png(&png);
        let mut lib = Library::open_or_empty(dir.join("lib.json"), dir.join("thumbs"));
        let entry = lib.import(&png).unwrap();

        lib.remove(&entry.id, true).unwrap();
        assert!(!png.exists());
    }

    #[test]
    fn search_filter_and_sort() {
        let dir = temp_dir("query");
        let a = dir.join("Alpha.png");
        let b = dir.join("Beta.mp4");
        write_png(&a);
        write_text(&b, "fake video"); // mp4 metadata only; no decoding involved
        let mut lib = Library::open_or_empty(dir.join("lib.json"), dir.join("thumbs"));
        lib.import(&a).unwrap();
        let beta = lib.import(&b).unwrap();
        lib.toggle_favorite(&beta.id).unwrap();

        let all = lib.query(&LibraryQuery::default());
        assert_eq!(all.len(), 2);

        let only_video = lib.query(&LibraryQuery {
            kind: Some(WallpaperKind::Video),
            ..Default::default()
        });
        assert_eq!(only_video.len(), 1);
        assert_eq!(only_video[0].title, "Beta");

        let favs = lib.query(&LibraryQuery {
            favorites_only: true,
            ..Default::default()
        });
        assert_eq!(favs.len(), 1);

        let search = lib.query(&LibraryQuery {
            search: Some("alp".into()),
            ..Default::default()
        });
        assert_eq!(search.len(), 1);

        let sorted = lib.query(&LibraryQuery {
            sort: SortKey::NameAsc,
            ..Default::default()
        });
        assert_eq!(sorted[0].title, "Alpha");
    }

    #[test]
    fn stats_count_kinds_and_missing_files() {
        let dir = temp_dir("stats");
        let png = dir.join("x.png");
        write_png(&png);
        let mut lib = Library::open_or_empty(dir.join("lib.json"), dir.join("thumbs"));
        lib.import(&png).unwrap();

        let stats = lib.stats();
        assert_eq!(stats.total, 1);
        assert_eq!(stats.static_count, 1);
        assert_eq!(stats.missing, 0);

        fs::remove_file(&png).unwrap();
        let stats = lib.stats();
        assert_eq!(stats.missing, 1);
        assert_eq!(lib.find_missing().len(), 1);
        assert_eq!(lib.prune_missing(), 1);
    }

    #[test]
    fn corrupted_store_starts_empty_with_backup() {
        let dir = temp_dir("corrupt");
        let store = dir.join("library.json");
        write_text(&store, "{ not json");
        let lib = Library::open(&store, dir.join("thumbs"));
        assert!(lib.is_err());
        assert!(dir.join("library.json.corrupt").exists());
    }

    #[test]
    fn extension_classification() {
        assert_eq!(
            kind_for_path(Path::new("a.JPG")),
            Some(WallpaperKind::Static)
        );
        assert_eq!(
            kind_for_path(Path::new("b.webm")),
            Some(WallpaperKind::Video)
        );
        assert_eq!(
            kind_for_path(Path::new("c.gif")),
            Some(WallpaperKind::Animated)
        );
        assert_eq!(kind_for_path(Path::new("d.txt")), None);
    }
}
