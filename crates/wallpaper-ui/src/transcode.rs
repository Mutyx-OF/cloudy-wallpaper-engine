//! Automatic conversion of videos that Windows cannot decode (HEVC/H.265).
//!
//! Windows has no built-in HEVC decoder; it comes from a Microsoft Store
//! extension that some PCs cannot install. For such videos the app converts
//! the file once to H.264 (MP4) with the bundled ffmpeg and plays the copy.
//! Copies are cached under `<data dir>/converted` and reused on later runs.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Name of the bundled converter binary.
#[cfg(windows)]
const FFMPEG_FILE: &str = "ffmpeg.exe";
#[cfg(not(windows))]
const FFMPEG_FILE: &str = "ffmpeg";

/// Video codecs that Windows cannot decode without an extra Microsoft Store
/// extension. Videos with these codecs are converted before playback.
const NEEDS_CONVERSION: &[&str] = &["HEVC (H.265)"];

/// Size limit for the converted-video cache. Oldest files are removed first.
const CACHE_LIMIT_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// True when the file uses a codec that needs conversion on a PC without the
/// Microsoft Store codec extension.
pub fn needs_conversion(path: &Path) -> bool {
    matches!(
        windows_platform::detect_video_codec(path),
        Some(codec) if NEEDS_CONVERSION.contains(&codec)
    )
}

/// Find the bundled ffmpeg binary: in the app's resource directory, next to
/// the executable, or in the source tree during development.
pub fn find_ffmpeg(resource_dir: Option<&Path>) -> Option<PathBuf> {
    let exe_side = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("binaries").join(FFMPEG_FILE)));
    let dev = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join(FFMPEG_FILE);
    [
        resource_dir.map(|dir| dir.join("binaries").join(FFMPEG_FILE)),
        exe_side,
        Some(dev),
    ]
    .into_iter()
    .flatten()
    .find(|path| path.is_file())
}

/// Return a playable path for `path`. Videos that need conversion get an
/// H.264 copy in `cache_dir`; all other files are returned unchanged.
pub fn prepare(path: &Path, cache_dir: &Path, ffmpeg: &Path) -> Result<PathBuf, String> {
    if !needs_conversion(path) {
        return Ok(path.to_path_buf());
    }
    let key = cache_key(path);
    let converted = cache_dir.join(format!("{key}.mp4"));
    if is_converted(&converted) {
        tracing::debug!(path = %converted.display(), "using cached H.264 copy");
        return Ok(converted);
    }

    std::fs::create_dir_all(cache_dir).map_err(|err| {
        format!(
            "could not create the converted-video folder {}: {err}",
            cache_dir.display()
        )
    })?;
    let temp = cache_dir.join(format!("{key}-{}.part.mp4", std::process::id()));
    if let Err(err) = convert(ffmpeg, path, &temp) {
        let _ = std::fs::remove_file(&temp);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&temp, &converted) {
        // Another instance may have finished the same file first.
        if is_converted(&converted) {
            let _ = std::fs::remove_file(&temp);
        } else {
            let _ = std::fs::remove_file(&temp);
            return Err(format!("could not store the converted video: {err}"));
        }
    }
    prune_cache(cache_dir, &converted);
    Ok(converted)
}

/// Stable cache name for one source file: path, size and modification time.
fn cache_key(path: &Path) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
        if let Ok(modified) = meta.modified() {
            let nanos = modified
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            nanos.hash(&mut hasher);
        }
    }
    format!("{:016x}", hasher.finish())
}

/// A converted copy is usable when it is a complete H.264 MP4 file.
fn is_converted(path: &Path) -> bool {
    path.is_file() && windows_platform::detect_video_codec(path) == Some("H.264")
}

/// Run ffmpeg to decode the file and encode it as H.264/AAC MP4.
fn convert(ffmpeg: &Path, input: &Path, output: &Path) -> Result<(), String> {
    let mut command = Command::new(ffmpeg);
    command
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-nostdin")
        .arg("-y")
        .arg("-i")
        .arg(input)
        .arg("-map")
        .arg("0:v:0")
        .arg("-map")
        .arg("0:a:0?")
        .arg("-sn")
        .arg("-dn")
        .arg("-c:v")
        .arg("libx264")
        .arg("-preset")
        .arg("veryfast")
        .arg("-crf")
        .arg("20")
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-c:a")
        .arg("aac")
        .arg("-b:a")
        .arg("192k")
        .arg("-movflags")
        .arg("+faststart")
        .arg("-f")
        .arg("mp4")
        .arg(output);
    // The app is a GUI: never open a console window for the converter.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let result = command.output().map_err(|err| {
        format!(
            "could not start the video converter ({}): {err}",
            ffmpeg.display()
        )
    })?;
    if result.status.success() && is_converted(output) {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&result.stderr);
    let detail = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .last()
        .unwrap_or("the converter stopped with an error")
        .to_string();
    Err(format!(
        "could not convert this HEVC video to H.264: {detail}"
    ))
}

/// Keep the cache under its size limit: delete the least recently written
/// copies first. The copy that was just made is never deleted.
fn prune_cache(cache_dir: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("mp4") {
                return None;
            }
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some((meta.modified().unwrap_or(UNIX_EPOCH), meta.len(), path))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if total <= CACHE_LIMIT_BYTES {
        return;
    }
    files.sort_by_key(|(modified, _, _)| *modified);
    for (_, len, path) in files {
        if total <= CACHE_LIMIT_BYTES {
            break;
        }
        if path == keep {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys_differ_for_different_paths() {
        let a = cache_key(Path::new(r"C:\wallpapers\a.mp4"));
        let b = cache_key(Path::new(r"C:\wallpapers\b.mp4"));
        assert_eq!(a.len(), 16);
        assert_ne!(a, b);
        assert_eq!(a, cache_key(Path::new(r"C:\wallpapers\a.mp4")));
    }

    #[test]
    fn missing_files_are_not_converted() {
        let dir = std::env::temp_dir().join(format!("cloudy-transcode-missing-{}", std::process::id()));
        let cache = dir.join("cache");
        let ffmpeg = Path::new("ffmpeg-does-not-exist");
        let out = prepare(&dir.join("nope.mp4"), &cache, ffmpeg).unwrap();
        assert_eq!(out, dir.join("nope.mp4"));
        assert!(!cache.exists());
    }

    /// End-to-end check with the bundled ffmpeg: an HEVC clip is converted to
    /// an H.264 MP4 and the second call reuses the cached copy. Skipped when
    /// the converter is not present.
    #[test]
    fn converts_hevc_clip_to_h264_and_caches_it() {
        let Some(ffmpeg) = find_ffmpeg(None) else {
            eprintln!("bundled ffmpeg not found; skipping conversion test");
            return;
        };
        let dir = std::env::temp_dir().join(format!("cloudy-transcode-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("sample-hevc.mp4");

        let status = Command::new(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=64x64:rate=10",
                "-t",
                "1",
                "-c:v",
                "libx265",
                "-pix_fmt",
                "yuv420p",
                "-x265-params",
                "log-level=none",
            ])
            .arg(&input)
            .status()
            .expect("could not run ffmpeg");
        assert!(status.success(), "could not generate the HEVC test clip");
        assert_eq!(
            windows_platform::detect_video_codec(&input),
            Some("HEVC (H.265)")
        );
        assert!(needs_conversion(&input));

        let cache = dir.join("cache");
        let output = prepare(&input, &cache, &ffmpeg).expect("conversion failed");
        assert_ne!(output, input);
        assert_eq!(
            windows_platform::detect_video_codec(&output),
            Some("H.264")
        );
        assert!(output.starts_with(&cache));

        // Second call must reuse the cached copy without converting again.
        let before = std::fs::metadata(&output).unwrap().modified().unwrap();
        let again = prepare(&input, &cache, &ffmpeg).unwrap();
        assert_eq!(again, output);
        let after = std::fs::metadata(&again).unwrap().modified().unwrap();
        assert_eq!(before, after);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
