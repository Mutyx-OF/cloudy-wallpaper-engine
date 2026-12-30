//! Library commands: import, query, favourite, delete, reveal, previews.

use std::path::PathBuf;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use wallpaper_core::WallpaperKind;
use wallpaper_library::{LibraryQuery, SortKey, SUPPORTED_EXTENSIONS};

use crate::commands::CommandError;
use crate::state::AppState;

/// Query parameters sent by the library views.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WallpapersQuery {
    pub search: Option<String>,
    pub kind: Option<WallpaperKind>,
    pub favorites_only: Option<bool>,
    pub sort: Option<SortKey>,
    pub limit: Option<usize>,
}

/// One failed import with a human-readable reason.
#[derive(Debug, Clone, Serialize)]
pub struct ImportFailure {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportResult {
    pub imported: Vec<wallpaper_library::WallpaperEntry>,
    pub failed: Vec<ImportFailure>,
    /// Entries already present in the library before this call.
    pub already_present: usize,
}

/// Event name used to tell the frontend that library data changed.
pub const LIBRARY_CHANGED: &str = "library-changed";

fn emit_library_changed(app: &AppHandle) {
    if let Err(err) = app.emit(LIBRARY_CHANGED, ()) {
        tracing::debug!(%err, "failed to emit library-changed");
    }
}

#[tauri::command]
pub fn list_wallpapers(
    state: State<'_, AppState>,
    query: Option<WallpapersQuery>,
) -> Result<Vec<wallpaper_library::WallpaperEntry>, CommandError> {
    let q = query.unwrap_or_default();
    let library = state.library.lock().expect("library lock poisoned");
    let mut results = library.query(&LibraryQuery {
        search: q.search,
        kind: q.kind,
        favorites_only: q.favorites_only.unwrap_or(false),
        sort: q.sort.unwrap_or_default(),
    });
    if let Some(limit) = q.limit {
        results.truncate(limit);
    }
    Ok(results)
}

/// Import explicit file paths (used by drag-and-drop and the frontend).
#[tauri::command]
pub fn import_wallpapers(
    app: AppHandle,
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Result<ImportResult, CommandError> {
    if paths.len() > 500 {
        return Err(CommandError::new(
            "too many files in one import (limit: 500)",
        ));
    }

    let mut result = ImportResult {
        imported: Vec::new(),
        failed: Vec::new(),
        already_present: 0,
    };

    {
        let mut library = state.library.lock().expect("library lock poisoned");
        for raw in paths {
            let path = PathBuf::from(&raw);
            let existed = library.entries().iter().any(|e| e.path == path);
            match library.import(&path) {
                Ok(entry) => {
                    if existed {
                        result.already_present += 1;
                    } else {
                        result.imported.push(entry);
                    }
                }
                Err(err) => {
                    tracing::warn!(path = %raw, %err, "import failed");
                    result.failed.push(ImportFailure {
                        path: raw,
                        error: err.to_string(),
                    });
                }
            }
        }
        if let Err(err) = library.save() {
            return Err(err.into());
        }
    }

    if !result.imported.is_empty() || !result.failed.is_empty() {
        emit_library_changed(&app);
    }
    tracing::info!(
        imported = result.imported.len(),
        failed = result.failed.len(),
        "import finished"
    );
    Ok(result)
}

/// Open the native Windows file picker and import the selection.
#[tauri::command]
pub async fn pick_wallpapers(app: AppHandle) -> Result<ImportResult, CommandError> {
    let dialog = rfd::FileDialog::new()
        .set_title("Import wallpapers")
        .add_filter(
            "Wallpapers",
            &SUPPORTED_EXTENSIONS
                .iter()
                .map(|(e, _)| *e)
                .collect::<Vec<_>>(),
        );

    // Native dialogs block; keep them off the async runtime's worker threads.
    let picked: Option<Vec<PathBuf>> =
        tauri::async_runtime::spawn_blocking(move || dialog.pick_files())
            .await
            .map_err(|err| CommandError::new(format!("file picker failed: {err}")))?;

    let Some(paths) = picked.filter(|p| !p.is_empty()) else {
        // User cancelled: not an error.
        return Ok(ImportResult {
            imported: vec![],
            failed: vec![],
            already_present: 0,
        });
    };

    let paths = paths
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    import_wallpapers(app.clone(), app.state::<AppState>(), paths)
}

/// Remove a library entry. The source file is only deleted when
/// `delete_file` is true, which the UI asks the user about explicitly.
#[tauri::command]
pub fn delete_wallpaper(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    delete_file: bool,
) -> Result<(), CommandError> {
    let removed = {
        let mut library = state.library.lock().expect("library lock poisoned");
        library.remove(&id, delete_file)?
    };

    // If the engine was showing this wallpaper, stop that monitor's renderer.
    let affected: Vec<String> = state
        .engine
        .active_wallpapers()
        .into_iter()
        .filter(|(_, w)| w.wallpaper_id == id)
        .map(|(m, _)| m)
        .collect();
    for monitor in affected {
        state.engine.clear_active(&monitor);
        let _ = state
            .host
            .lock()
            .expect("host lock poisoned")
            .stop_monitor(&Some(monitor));
    }

    state.save_library()?;
    emit_library_changed(&app);
    tracing::info!(title = %removed.title, delete_file, "wallpaper removed from library");
    Ok(())
}

#[tauri::command]
pub fn toggle_favorite(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, CommandError> {
    let favorite = {
        let mut library = state.library.lock().expect("library lock poisoned");
        let favorite = library.toggle_favorite(&id)?;
        library.save()?;
        favorite
    };
    emit_library_changed(&app);
    Ok(favorite)
}

#[tauri::command]
pub fn rename_wallpaper(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    title: String,
) -> Result<(), CommandError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(CommandError::new("title cannot be empty"));
    }
    {
        let mut library = state.library.lock().expect("library lock poisoned");
        library.rename(&id, title)?;
        library.save()?;
    }
    emit_library_changed(&app);
    Ok(())
}

/// JPEG data URL for a wallpaper preview (card/hero imagery). Thumbnails are
/// served from the cache; still images without one are generated on demand.
#[tauri::command]
pub async fn get_wallpaper_preview(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<String>, CommandError> {
    let entry = {
        let library = state.library.lock().expect("library lock poisoned");
        library.get(&id).cloned()
    };
    let Some(entry) = entry else {
        return Ok(None);
    };

    // Fast path: cached thumbnail.
    if let Some(thumb) = &entry.thumbnail {
        if let Ok(bytes) = std::fs::read(thumb) {
            return Ok(Some(data_url(&bytes)));
        }
    }

    // Generate on demand for static images (best effort).
    if entry.kind == WallpaperKind::Static && entry.path.exists() {
        let path = entry.path.clone();
        let cache_dir = state.paths.thumbnail_dir.clone();
        let generated = tauri::async_runtime::spawn_blocking(move || {
            let img = image::open(&path).ok()?;
            let preview = img.thumbnail(1600, 1600);
            let mut out = std::io::Cursor::new(Vec::new());
            preview
                .to_rgb8()
                .write_to(&mut out, image::ImageFormat::Jpeg)
                .ok()?;
            Some(out.into_inner())
        })
        .await
        .unwrap_or(None);

        if let Some(bytes) = generated {
            let _ = std::fs::create_dir_all(&cache_dir);
            return Ok(Some(data_url(&bytes)));
        }
    }

    // Videos: extract a frame with Media Foundation and cache it.
    if entry.kind == WallpaperKind::Video && entry.path.exists() {
        let thumb = {
            let mut library = state.library.lock().expect("library lock poisoned");
            match library.ensure_thumbnail(&id) {
                Ok(path) => {
                    if path.is_some() {
                        let _ = library.save();
                    }
                    path
                }
                Err(err) => {
                    tracing::warn!(%err, id = %id, "video thumbnail generation failed");
                    None
                }
            }
        };
        if let Some(thumb) = thumb {
            if let Ok(bytes) = std::fs::read(&thumb) {
                return Ok(Some(data_url(&bytes)));
            }
        }
    }

    Ok(None)
}

fn data_url(bytes: &[u8]) -> String {
    format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// Reveal the wallpaper's source file in Windows Explorer (selected).
#[tauri::command]
pub fn reveal_in_explorer(state: State<'_, AppState>, id: String) -> Result<(), CommandError> {
    let entry = {
        let library = state.library.lock().expect("library lock poisoned");
        library.get(&id).cloned()
    };
    let Some(entry) = entry else {
        return Err(CommandError::new("wallpaper not found"));
    };
    if !entry.path.exists() {
        return Err(CommandError::new(format!(
            "file is missing: {}",
            entry.path.display()
        )));
    }

    // `explorer /select,` takes the path as a single argument; no shell
    // interpolation is involved and the path comes from our own library.
    std::process::Command::new("explorer")
        .arg(format!("/select,{}", entry.path.display()))
        .spawn()
        .map_err(|err| CommandError::new(format!("could not open Explorer: {err}")))?;
    Ok(())
}

/// Drop library entries whose source files disappeared.
#[tauri::command]
pub fn prune_missing(app: AppHandle, state: State<'_, AppState>) -> Result<usize, CommandError> {
    let pruned = {
        let mut library = state.library.lock().expect("library lock poisoned");
        let pruned = library.prune_missing();
        if pruned > 0 {
            library.save()?;
        }
        pruned
    };
    if pruned > 0 {
        emit_library_changed(&app);
    }
    Ok(pruned)
}

/// Regenerate missing thumbnails.
#[tauri::command]
pub fn refresh_thumbnails(state: State<'_, AppState>) -> Result<usize, CommandError> {
    let mut library = state.library.lock().expect("library lock poisoned");
    let refreshed = library.refresh_thumbnails();
    if refreshed > 0 {
        library.save()?;
    }
    Ok(refreshed)
}

/// Storage report for the Settings page: library store size, thumbnail cache
/// size/count and the data directory in use.
#[derive(Debug, Clone, Serialize)]
pub struct StorageUsage {
    pub library_bytes: u64,
    pub thumbnail_bytes: u64,
    pub thumbnail_count: u64,
    pub data_dir: String,
}

#[tauri::command]
pub fn get_storage_usage(state: State<'_, AppState>) -> Result<StorageUsage, CommandError> {
    let library_bytes = std::fs::metadata(&state.paths.library_file)
        .map(|m| m.len())
        .unwrap_or(0);

    let (mut thumbnail_bytes, mut thumbnail_count) = (0u64, 0u64);
    if let Ok(entries) = std::fs::read_dir(&state.paths.thumbnail_dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    thumbnail_bytes += meta.len();
                    thumbnail_count += 1;
                }
            }
        }
    }

    Ok(StorageUsage {
        library_bytes,
        thumbnail_bytes,
        thumbnail_count,
        data_dir: state.paths.data_dir.display().to_string(),
    })
}

/// Remove every cached thumbnail (the library entries are untouched; missing
/// thumbs are regenerated on demand).
#[tauri::command]
pub fn clear_thumbnail_cache(state: State<'_, AppState>) -> Result<u64, CommandError> {
    let mut freed = 0u64;
    if let Ok(entries) = std::fs::read_dir(&state.paths.thumbnail_dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() && std::fs::remove_file(entry.path()).is_ok() {
                    freed += meta.len();
                }
            }
        }
    }
    tracing::info!(freed, "thumbnail cache cleared");
    Ok(freed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_urls_are_jpeg() {
        let url = data_url(&[1, 2, 3]);
        const PREFIX: &str = "data:image/jpeg;base64,";
        assert!(url.starts_with(PREFIX));
        // base64 of [1, 2, 3] is "AQID" (3 bytes → 4 chars, no padding)
        assert_eq!(&url[PREFIX.len()..], "AQID");
        assert_eq!(url.len(), PREFIX.len() + 4);
    }

    #[test]
    fn query_defaults_are_sane() {
        let q = WallpapersQuery::default();
        assert!(q.search.is_none());
        assert!(!q.favorites_only.unwrap_or(false));
        assert_eq!(q.sort.unwrap_or_default(), SortKey::DateAddedDesc);
    }

    #[test]
    fn supported_extensions_cover_the_spec() {
        let exts: Vec<&str> = SUPPORTED_EXTENSIONS.iter().map(|(e, _)| *e).collect();
        for expected in ["jpg", "jpeg", "png", "webp", "bmp", "mp4", "webm", "gif"] {
            assert!(exts.contains(&expected), "missing extension {expected}");
        }
    }
}
