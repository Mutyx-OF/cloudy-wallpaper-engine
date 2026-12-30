//! Discover: live-wallpaper catalog from livewallpapers4free.com.
//!
//! The catalog comes from the site's WordPress REST API: its posts endpoint
//! returns 100 wallpapers per page (about 45 pages). Each post carries the
//! post URL, title, category ids and its featured preview image. We fetch
//! every page (a few at a time), convert it to catalog items and cache the
//! result on disk for six hours.
//!
//! Each wallpaper has several download qualities (Full HD, 2K QHD, 4K UHD,
//! 8K UHD). They are listed on the post page in the "Download Live Wallpaper"
//! section as `/download/<id>/` links. The frontend asks for them with
//! `discover_download_options`, lets the user pick one, then calls
//! `discover_download` with the chosen link. The MP4 is saved into
//! `%USERPROFILE%\Videos\Cloudy Wallpapers\<title> (<quality>).mp4` and
//! imported into the user's library.
//!
//! HTTP goes through Windows' built-in `curl.exe` (System32, present since
//! Windows 10 1803), the same way the rest of the app talks to the network.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::commands::CommandError;
use crate::state::AppState;

/// The page the catalog is taken from.
pub const SOURCE_URL: &str = "https://livewallpapers4free.com/";
const SITE_HOST: &str = "livewallpapers4free.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// How long a fetched catalog stays fresh before refetching.
const CACHE_MAX_AGE_SECS: u64 = 6 * 60 * 60;
/// Parallel post-page fetches (one page holds 100 wallpapers).
/// Attempts per page (first try plus retries with backoff).
const FETCH_ATTEMPTS: u32 = 3;
/// Emitted when a background catalog refresh has updated the cache.
pub const CATALOG_UPDATED_EVENT: &str = "discover-catalog-updated";
/// True while a catalog fetch is running (avoids parallel refreshes).
static FETCH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// One live wallpaper from the catalog.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiscoverItem {
    pub id: String,
    pub title: String,
    /// Category slug, e.g. `anime`.
    pub category: String,
    /// Category label, e.g. `Anime`.
    pub category_label: String,
    /// Post page on livewallpapers4free.com; also where its download links live.
    pub page_url: String,
    /// Preview image (remote).
    pub thumb_url: String,
    /// Resolution badge from the card, e.g. `HD · 2K +2`.
    #[serde(default)]
    pub resolutions: String,
    /// Library entry id when this wallpaper is already downloaded. Filled in
    /// by the `discover_catalog` command, not stored in the cache.
    #[serde(default)]
    pub local_id: Option<String>,
}

/// One downloadable quality of a wallpaper (Full HD, 2K QHD, 4K UHD, ...).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DownloadOption {
    /// Quality name, e.g. `Full HD`.
    pub name: String,
    /// Dimensions, e.g. `1920 × 1080`.
    pub dimensions: String,
    /// Download counter text, e.g. `31 downloads`.
    pub downloads: String,
    /// File size in bytes when the server reports it.
    #[serde(default)]
    pub size: Option<u64>,
    /// Download link on the site; returns the MP4 file directly.
    pub url: String,
}

/// Catalog returned to the frontend.
#[derive(Debug, Clone, Serialize)]
pub struct DiscoverCatalog {
    pub source: String,
    pub fetched_at: u64,
    pub total_pages: u32,
    pub items: Vec<DiscoverItem>,
    /// Listing pages that failed to load (catalog is then partial).
    pub failed_pages: u32,
    /// True when this response comes from an old cache and a fresh catalog
    /// is being fetched in the background (`discover-catalog-updated` fires
    /// when it is ready).
    pub refreshing: bool,
    /// Folder downloads are saved to.
    pub downloads_dir: String,
}

/// Progress event payload for an active download.
#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgress {
    pub url: String,
    pub downloaded: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CatalogCache {
    /// Site the catalog came from. A cache from another site is ignored.
    #[serde(default)]
    source: String,
    /// True when this cache holds every page of the site's catalog.
    #[serde(default)]
    complete: bool,
    fetched_at: u64,
    total_pages: u32,
    /// Listing pages that failed during this fetch (not stored in the cache).
    #[serde(default, skip_serializing)]
    failed_pages: u32,
    items: Vec<DiscoverItem>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/* ------------------------------------------------------------------ paths */

/// Folder where downloaded wallpapers are stored:
/// `%USERPROFILE%\Videos\Cloudy Wallpapers`.
pub fn downloads_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("Videos").join("Cloudy Wallpapers")
}

/// Clean text for use inside a Windows file name (no extension).
fn sanitize_part(text: &str, fallback: &str) -> String {
    let mut name = String::new();
    for ch in text.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '(' | ')') {
            name.push(ch);
        } else if ch.is_alphanumeric() {
            // Keep non-ASCII letters (e.g. Japanese titles) but drop emoji
            // and punctuation that Windows forbids.
            name.push(ch);
        } else {
            name.push(' ');
        }
    }
    // Collapse whitespace and trim dots/spaces (Windows forbids trailing dots).
    let mut clean = name.split_whitespace().collect::<Vec<_>>().join(" ");
    clean = clean.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    if clean.is_empty() {
        // Fall back to the last piece of the fallback URL.
        let base = fallback
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("wallpaper");
        clean = base.to_string();
    }
    if clean.len() > 90 {
        let mut cut = 90;
        while !clean.is_char_boundary(cut) {
            cut -= 1;
        }
        clean.truncate(cut);
    }
    clean
}

/// File name (without extension) a wallpaper is saved under.
pub fn base_file_name(title: &str, fallback_url: &str) -> String {
    sanitize_part(title, fallback_url)
}

/// Turn a title and quality name into a safe Windows file name ending in
/// `.mp4`, e.g. `Yakuza - Ink Steel and Honor (4K UHD).mp4`.
pub fn file_name_for(title: &str, quality: &str, fallback_url: &str) -> String {
    let base = base_file_name(title, fallback_url);
    let quality = sanitize_part(quality, "");
    let quality = quality.trim();
    if quality.is_empty() {
        format!("{base}.mp4")
    } else {
        format!("{base} ({quality}).mp4")
    }
}

/// Only allow https URLs on the wallpaper site.
fn validate_site_url(raw: &str) -> Result<reqwest::Url, CommandError> {
    let url = reqwest::Url::parse(raw)
        .map_err(|err| CommandError::new(format!("invalid URL: {err}")))?;
    if url.scheme() != "https" {
        return Err(CommandError::new("only https URLs are allowed"));
    }
    if url.host_str() != Some(SITE_HOST) {
        return Err(CommandError::new(format!("URL host must be {SITE_HOST}")));
    }
    Ok(url)
}

/// Only allow wallpaper post pages from the site.
fn validate_page_url(raw: &str) -> Result<reqwest::Url, CommandError> {
    let url = validate_site_url(raw)?;
    let path = url.path();
    if path == "/" || path.starts_with("/download/") || path.starts_with("/wp-") {
        return Err(CommandError::new("URL is not a wallpaper page"));
    }
    Ok(url)
}

/// Only allow `/download/<id>/` links from the site.
fn validate_download_url(raw: &str) -> Result<reqwest::Url, CommandError> {
    let url = validate_site_url(raw)?;
    let path = url.path().trim_end_matches('/');
    let Some(id) = path.strip_prefix("/download/") else {
        return Err(CommandError::new("URL is not a download link"));
    };
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(CommandError::new("URL is not a download link"));
    }
    Ok(url)
}

/* ----------------------------------------------------------------- parser */

#[derive(Debug, Deserialize)]
struct RestPost {
    id: u64,
    link: String,
    title: RestRendered,
    #[serde(default)]
    categories: Vec<u64>,
    #[serde(default, rename = "_embedded")]
    embedded: RestEmbedded,
}

#[derive(Debug, Deserialize)]
struct RestRendered {
    rendered: String,
}

#[derive(Debug, Default, Deserialize)]
struct RestEmbedded {
    #[serde(default, rename = "wp:featuredmedia")]
    featured: Vec<RestMedia>,
}

#[derive(Debug, Default, Deserialize)]
struct RestMedia {
    #[serde(default)]
    source_url: String,
    #[serde(default)]
    media_details: RestMediaDetails,
}

#[derive(Debug, Default, Deserialize)]
struct RestMediaDetails {
    #[serde(default)]
    sizes: HashMap<String, RestSize>,
}

#[derive(Debug, Deserialize)]
struct RestSize {
    source_url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RestCategory {
    id: u64,
    slug: String,
    name: String,
}

fn tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?s)<[^>]+>"#).expect("tag regex"))
}

fn unescape_html(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&#8211;", "–")
        .replace("&#8217;", "'")
        .replace("&#8220;", "\"")
        .replace("&#8221;", "\"")
}

/// Strip the site's category suffix: "Games Live Wallpapers" -> "Games".
fn clean_category_label(name: &str) -> String {
    let label = name.trim();
    label
        .strip_suffix(" Live Wallpapers")
        .or_else(|| label.strip_suffix(" Live Wallpaper"))
        .unwrap_or(label)
        .trim()
        .to_string()
}

/// Resolution badge from the post's categories, e.g. `4K · 8K`.
fn resolution_badge(slugs: &[String]) -> String {
    const ORDER: &[(&str, &str)] = &[
        ("hd", "HD"),
        ("2560x1440", "2K"),
        ("4k", "4K"),
        ("5k-5984x2560-ultra-wide", "5K"),
        ("5k2k-5120x2160", "5K2K"),
        ("qhd-ultrawide-3440x1440", "QHD"),
        ("dqhd-ultrawide-5120x1440", "DQHD"),
        ("dual-screen", "Dual Screen"),
        ("8k-7680x4320", "8K"),
    ];
    ORDER
        .iter()
        .filter(|(slug, _)| slugs.iter().any(|s| s == slug))
        .map(|(_, label)| *label)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Preview image from the post's embedded featured media. Prefers the
/// 480×270 card size, then falls back to smaller sizes and the full image.
fn thumb_from_media(media: &RestMedia) -> String {
    for key in [
        "enjoyvideo_post_thumb",
        "enjoyvideo_featured_large_thumb",
        "medium_large",
        "medium",
        "large",
        "thumbnail",
    ] {
        if let Some(size) = media.media_details.sizes.get(key) {
            if size.source_url.starts_with("https://") {
                return size.source_url.clone();
            }
        }
    }
    if media.source_url.starts_with("https://") {
        media.source_url.clone()
    } else {
        String::new()
    }
}

/// Parse one REST page of posts into catalog items.
fn parse_rest_posts(
    json: &str,
    cats: &HashMap<u64, RestCategory>,
) -> Result<Vec<DiscoverItem>, String> {
    let posts: Vec<RestPost> =
        serde_json::from_str(json).map_err(|err| format!("bad post JSON: {err}"))?;
    let mut items = Vec::new();
    for post in posts {
        let decoded = unescape_html(&post.title.rendered);
        let title = tag_re().replace_all(&decoded, "").trim().to_string();
        if title.is_empty()
            || !post.link.starts_with("https://")
            || !post.link.contains(SITE_HOST)
        {
            continue;
        }
        let thumb_url = post
            .embedded
            .featured
            .first()
            .map(thumb_from_media)
            .unwrap_or_default();
        let mut slugs: Vec<String> = Vec::new();
        let mut category: Option<(String, String)> = None;
        for id in &post.categories {
            if let Some(cat) = cats.get(id) {
                slugs.push(cat.slug.clone());
                if category.is_none() {
                    if let Some(slug) = cat.slug.strip_suffix("-live-wallpapers") {
                        category = Some((slug.to_string(), clean_category_label(&cat.name)));
                    }
                }
            }
        }
        let (category, category_label) =
            category.unwrap_or_else(|| ("other".to_string(), "Other".to_string()));
        items.push(DiscoverItem {
            id: post.id.to_string(),
            title,
            category,
            category_label,
            page_url: post.link,
            thumb_url,
            resolutions: resolution_badge(&slugs),
            local_id: None,
        });
    }
    Ok(items)
}

/// Parse the download options from a wallpaper post page. Returns an empty
/// list when the page has no "Download Live Wallpaper" section.
pub fn parse_download_options(html: &str) -> Vec<DownloadOption> {
    let Some(start) = html.find("enjoyvideo-downloads") else {
        return Vec::new();
    };
    let section = match html[start..].find("</section>") {
        Some(end) => &html[start..start + end],
        None => &html[start..],
    };
    let anchor_re = Regex::new(r#"(?s)<a\b([^>]*)>(.*?)</a>"#).expect("anchor regex");
    let href_re = Regex::new(r#"href="([^"]+)""#).expect("href regex");
    let name_re = Regex::new(r#"(?s)enjoyvideo-download-name"[^>]*>(.*?)</span>"#).expect("name regex");
    let dims_re =
        Regex::new(r#"(?s)enjoyvideo-download-meta"[^>]*>\s*([^<]*)"#).expect("dims regex");
    let count_re =
        Regex::new(r#"(?s)dlm-download-count-value"[^>]*>([^<]*)<"#).expect("count regex");

    let mut options = Vec::new();
    let mut seen = HashSet::new();
    for caps in anchor_re.captures_iter(section) {
        let attrs = &caps[1];
        if !attrs.contains("dlm-download-link") {
            continue;
        }
        let Some(url) = href_re
            .captures(attrs)
            .map(|c| unescape_html(&c[1]))
            .filter(|u| validate_download_url(u).is_ok())
        else {
            continue;
        };
        if !seen.insert(url.clone()) {
            continue;
        }
        let inner = &caps[2];
        let name = name_re
            .captures(inner)
            .map(|c| unescape_html(&tag_re().replace_all(&c[1], "")).trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let dimensions = dims_re
            .captures(inner)
            .map(|c| unescape_html(&c[1]).trim().trim_end_matches('·').trim().to_string())
            .unwrap_or_default();
        let downloads = count_re
            .captures(inner)
            .map(|c| unescape_html(&c[1]).trim().to_string())
            .unwrap_or_default();
        options.push(DownloadOption {
            name,
            dimensions,
            downloads,
            size: None,
            url,
        });
    }
    options
}

/* ------------------------------------------------------------------ fetch */

/// Path of Windows' built-in curl. Falls back to `curl` on PATH.
fn curl_bin() -> String {
    if let Some(root) = std::env::var_os("SystemRoot") {
        let system = PathBuf::from(root).join("System32").join("curl.exe");
        if system.is_file() {
            return system.to_string_lossy().into_owned();
        }
    }
    "curl".to_string()
}

/// Build a curl command that never opens a console window.
fn curl_command() -> Command {
    let mut command = Command::new(curl_bin());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn fail_message(stderr: &[u8], url: &str) -> String {
    let detail = String::from_utf8_lossy(stderr);
    let detail = detail.trim();
    if detail.is_empty() {
        format!("{url}: request failed")
    } else {
        format!("{url}: {detail}")
    }
}

async fn fetch_html(url: &str) -> Result<String, String> {
    let url = url.to_string();
    let task_url = url.clone();
    tokio::task::spawn_blocking(move || {
        let output = curl_command()
            .args([
                "-sS",
                "-L",
                "--fail",
                "--max-time",
                "45",
                "--connect-timeout",
                "15",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "-A",
                USER_AGENT,
                "-H",
                "Accept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                "-H",
                "Accept-Language: en-US,en;q=0.9",
                &task_url,
            ])
            .output()
            .map_err(|err| format!("{task_url}: could not run curl: {err}"))?;
        if !output.status.success() {
            return Err(fail_message(&output.stderr, &task_url));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    })
    .await
    .map_err(|err| format!("{url}: fetch task failed: {err}"))?
}

async fn fetch_json(url: &str) -> Result<String, String> {
    let url = url.to_string();
    let task_url = url.clone();
    tokio::task::spawn_blocking(move || {
        let output = curl_command()
            .args([
                "-sS",
                "-L",
                "--fail",
                "--max-time",
                "45",
                "--connect-timeout",
                "15",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "-A",
                USER_AGENT,
                "-H",
                "Accept: application/json",
                &task_url,
            ])
            .output()
            .map_err(|err| format!("{task_url}: could not run curl: {err}"))?;
        if !output.status.success() {
            return Err(fail_message(&output.stderr, &task_url));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    })
    .await
    .map_err(|err| format!("{url}: fetch task failed: {err}"))?
}

/// Fetch the category list (id -> slug/name) so posts can be labelled.
/// Retries with backoff like the post pages; an empty map is returned only
/// when every attempt fails.
async fn fetch_categories() -> HashMap<u64, RestCategory> {
    let url = format!("{SOURCE_URL}wp-json/wp/v2/categories?per_page=100&_fields=id,slug,name,count");
    for attempt in 0..FETCH_ATTEMPTS {
        if attempt > 0 {
            let backoff = 600u64.saturating_mul(1 << (attempt - 1));
            tokio::time::sleep(Duration::from_millis(backoff)).await;
        }
        let Ok(text) = fetch_json(&url).await else {
            continue;
        };
        let list: Vec<RestCategory> = match serde_json::from_str(&text) {
            Ok(list) => list,
            Err(err) => {
                tracing::warn!(%err, "bad livewallpapers4free categories JSON");
                continue;
            }
        };
        if !list.is_empty() {
            return list.into_iter().map(|cat| (cat.id, cat)).collect();
        }
    }
    tracing::warn!("could not fetch livewallpapers4free categories");
    HashMap::new()
}

/// Number of REST pages of 100 posts, from the `X-WP-TotalPages` header.
async fn fetch_total_pages() -> Option<u32> {
    let url = format!("{SOURCE_URL}wp-json/wp/v2/posts?per_page=100&page=1&_fields=id");
    tokio::task::spawn_blocking(move || {
        let output = curl_command()
            .args([
                "-sS",
                "-I",
                "--max-time",
                "25",
                "--connect-timeout",
                "15",
                "--proto",
                "=https",
                "-A",
                USER_AGENT,
                &url,
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.trim().eq_ignore_ascii_case("x-wp-totalpages") {
                value.trim().parse::<u32>().ok()
            } else {
                None
            }
        })
    })
    .await
    .ok()
    .flatten()
}

const POSTS_QUERY: &str =
    "wp-json/wp/v2/posts?per_page=100&_embed=wp:featuredmedia&_fields=id,link,title,featured_media,categories,_links,_embedded&page=";

fn posts_url(page: u32) -> String {
    format!("{SOURCE_URL}{POSTS_QUERY}{page}")
}

/// Fetch one page of posts, retrying with backoff on errors.
async fn fetch_posts_page(
    page: u32,
    cats: &HashMap<u64, RestCategory>,
) -> Result<Vec<DiscoverItem>, String> {
    let url = posts_url(page);
    let mut last_err = String::new();
    for attempt in 0..FETCH_ATTEMPTS {
        if attempt > 0 {
            let backoff = 600u64.saturating_mul(1 << (attempt - 1));
            tokio::time::sleep(Duration::from_millis(backoff)).await;
        }
        match fetch_json(&url).await {
            Ok(json) => return parse_rest_posts(&json, cats),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

/// Pages fetched on the first, quick catalog load (100 wallpapers per page).
const QUICK_PAGES: u32 = 2;
/// Safety cap for the number of REST pages fetched (site has ~45 today).
const MAX_PAGES: u32 = 80;

/// Fetch the catalog pages one by one. `max_pages = None` walks the whole
/// catalog; `Some(n)` stops after `n` pages (used for a quick first load).
async fn fetch_catalog(max_pages: Option<u32>) -> Result<CatalogCache, CommandError> {
    let cats = fetch_categories().await;
    let known_total = fetch_total_pages().await.map(|n| n.clamp(1, MAX_PAGES));
    let limit = max_pages.unwrap_or(MAX_PAGES);
    let pages = known_total.unwrap_or(limit).min(limit);

    let mut items: Vec<DiscoverItem> = Vec::new();
    let mut seen = HashSet::new();
    let mut failed_pages = 0u32;
    let mut loaded_pages = 0u32;
    let mut first_err: Option<String> = None;
    let mut reached_end = false;
    for p in 1..=pages {
        match fetch_posts_page(p, &cats).await {
            Ok(page_items) => {
                loaded_pages += 1;
                if page_items.len() < 100 {
                    reached_end = true;
                }
                for item in page_items {
                    if seen.insert(item.page_url.clone()) {
                        items.push(item);
                    }
                }
                if reached_end {
                    break;
                }
            }
            Err(err) => {
                failed_pages += 1;
                first_err.get_or_insert_with(|| err.clone());
                tracing::warn!(%err, "livewallpapers4free post page failed");
            }
        }
    }
    if items.is_empty() {
        return Err(CommandError::new(format!(
            "could not reach livewallpapers4free.com. Check your internet connection. ({})",
            first_err.unwrap_or_else(|| "no wallpapers returned".to_string())
        )));
    }
    // Newest first: post ids grow over time.
    items.sort_by(|a, b| {
        let id_a = a.id.parse::<u64>().unwrap_or(0);
        let id_b = b.id.parse::<u64>().unwrap_or(0);
        id_b.cmp(&id_a)
    });
    let total_pages = known_total.unwrap_or(loaded_pages).max(loaded_pages).max(1);
    let all_pages = match known_total {
        Some(total) => loaded_pages >= total.min(limit),
        None => reached_end || loaded_pages < limit,
    };
    let complete = failed_pages == 0 && all_pages;
    tracing::info!(
        items = items.len(),
        pages = loaded_pages,
        failed_pages,
        complete,
        "livewallpapers4free catalog fetched"
    );
    Ok(CatalogCache {
        source: SOURCE_URL.to_string(),
        complete,
        fetched_at: now_secs(),
        total_pages,
        failed_pages,
        items,
    })
}

/* ---------------------------------------------------------------- commands */

/// Read the on-disk catalog cache, if it exists and parses.
fn read_cache(path: &std::path::Path) -> Option<CatalogCache> {
    let raw = std::fs::read_to_string(path).ok()?;
    let cache = serde_json::from_str::<CatalogCache>(&raw).ok()?;
    // Ignore caches written for a different site (or an older catalog format).
    if cache.source != SOURCE_URL {
        return None;
    }
    Some(cache)
}

fn write_cache(path: &std::path::Path, cache: &CatalogCache) {
    if let Err(err) = std::fs::write(path, serde_json::to_string(cache).unwrap_or_default()) {
        tracing::warn!(%err, "could not write discover cache");
    }
}

/// Start a background catalog refresh when one is not already running.
/// When it finishes the cache is written and `discover-catalog-updated` is
/// emitted so the UI can reload without blocking on startup.
fn spawn_background_refresh(app: AppHandle, cache_path: PathBuf) {
    if FETCH_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let result = fetch_catalog(None).await;
        FETCH_IN_FLIGHT.store(false, Ordering::SeqCst);
        match result {
            Ok(fresh) => {
                write_cache(&cache_path, &fresh);
                if let Err(err) = app.emit(CATALOG_UPDATED_EVENT, ()) {
                    tracing::debug!(%err, "failed to emit catalog update");
                }
            }
            Err(err) => {
                tracing::warn!(%err, "background livewallpapers4free catalog refresh failed");
            }
        }
    });
}


/// Mark wallpapers that are already in the library. A wallpaper can be there
/// under any quality: `<title>.mp4` or `<title> (<quality>).mp4`.
fn mark_installed(state: &AppState, items: &mut [DiscoverItem]) {
    let downloads = downloads_dir();
    let library = state.library.lock().expect("library lock poisoned");
    let entries: Vec<(String, PathBuf)> = library
        .entries()
        .iter()
        .map(|entry| (entry.id.clone(), entry.path.clone()))
        .collect();
    drop(library);
    for item in items {
        let base = base_file_name(&item.title, &item.page_url);
        let plain = format!("{base}.mp4");
        let prefix = format!("{base} (");
        item.local_id = entries
            .iter()
            .find(|(_, path)| {
                path.parent() == Some(downloads.as_path())
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .map(|name| name == plain || name.starts_with(&prefix))
                        .unwrap_or(false)
            })
            .map(|(id, _)| id.clone());
    }
}

/// Search the site's catalog. The site's own search looks at titles, text
/// and tags, so this asks the site (WordPress `search=`), then labels the
/// results like the catalog. Returns up to 60 newest matches.
#[tauri::command]
pub async fn discover_search(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<DiscoverItem>, CommandError> {
    let query = query.trim().to_string();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let base = format!(
        "{SOURCE_URL}wp-json/wp/v2/posts?per_page=60&_embed=wp:featuredmedia&_fields=id,link,title,featured_media,categories,_links,_embedded"
    );
    let mut url = reqwest::Url::parse(&base)
        .map_err(|err| CommandError::new(format!("bad search URL: {err}")))?;
    url.query_pairs_mut().append_pair("search", &query);
    let cats = fetch_categories().await;
    let json = fetch_json(url.as_str())
        .await
        .map_err(|err| CommandError::new(format!("search failed ({err})")))?;
    let mut items = parse_rest_posts(&json, &cats).map_err(CommandError::new)?;
    items.sort_by(|a, b| {
        let id_a = a.id.parse::<u64>().unwrap_or(0);
        let id_b = b.id.parse::<u64>().unwrap_or(0);
        id_b.cmp(&id_a)
    });
    mark_installed(&state, &mut items);
    Ok(items)
}

/// Full livewallpapers4free.com catalog. An existing cache is returned
/// immediately; if it is older than six hours a fresh catalog is fetched in
/// the background and announced with `discover-catalog-updated`. `refresh`
/// forces a blocking fetch. Falls back to a stale cache if the site cannot be
/// reached.
#[tauri::command]
pub async fn discover_catalog(
    app: AppHandle,
    state: State<'_, AppState>,
    refresh: Option<bool>,
) -> Result<DiscoverCatalog, CommandError> {
    let refresh = refresh.unwrap_or(false);
    let cache_path = state.paths.data_dir.join("discover-cache.json");

    let mut cache = read_cache(&cache_path);
    let stale = cache
        .as_ref()
        .map(|c| now_secs().saturating_sub(c.fetched_at) >= CACHE_MAX_AGE_SECS)
        .unwrap_or(true);
    let incomplete = cache.as_ref().map(|c| !c.complete).unwrap_or(false);
    let mut failed_pages = 0u32;
    let mut refreshing = false;

    if cache.is_some() && !refresh {
        if stale || incomplete {
            // Missing pages or old data: show what we have and fetch the
            // whole catalog in the background.
            refreshing = true;
            spawn_background_refresh(app, cache_path.clone());
        }
    } else if refresh || cache.is_none() {
        // A quick first load (newest pages), then the rest in the background.
        match fetch_catalog(Some(QUICK_PAGES)).await {
            Ok(fresh) => {
                failed_pages = fresh.failed_pages;
                let needs_more = !fresh.complete;
                write_cache(&cache_path, &fresh);
                cache = Some(fresh);
                if needs_more {
                    refreshing = true;
                    spawn_background_refresh(app.clone(), cache_path.clone());
                }
            }
            Err(err) => {
                // Stale cache beats an empty page when offline.
                if let Some(stale) = read_cache(&cache_path) {
                    tracing::warn!(%err, "livewallpapers4free unreachable; using stale cache");
                    failed_pages = 1;
                    cache = Some(stale);
                }
                if cache.is_none() {
                    return Err(err);
                }
            }
        }
    }

    let mut cache = cache.expect("cache is populated above");
    mark_installed(&state, &mut cache.items);
    let downloads = downloads_dir();

    Ok(DiscoverCatalog {
        source: SOURCE_URL.to_string(),
        fetched_at: cache.fetched_at,
        total_pages: cache.total_pages,
        items: cache.items,
        failed_pages,
        refreshing,
        downloads_dir: downloads.display().to_string(),
    })
}

/// List the download qualities (Full HD, 2K QHD, 4K UHD, ...) of one
/// wallpaper by reading its post page.
#[tauri::command]
pub async fn discover_download_options(page_url: String) -> Result<Vec<DownloadOption>, CommandError> {
    let url = validate_page_url(&page_url)?;
    let html = fetch_html(url.as_str())
        .await
        .map_err(|err| CommandError::new(format!("could not load the wallpaper page ({err})")))?;
    let mut options = parse_download_options(&html);
    if options.is_empty() {
        return Err(CommandError::new(
            "This wallpaper has no download links on livewallpapers4free.com.",
        ));
    }
    // Ask the server for each file's size in parallel (a one-byte range
    // request answers with the total in `Content-Range`).
    let mut handles = Vec::new();
    for option in &options {
        let url = option.url.clone();
        handles.push(tokio::spawn(async move { probe_content_length(&url).await }));
    }
    for (option, handle) in options.iter_mut().zip(handles) {
        if let Ok(Some(size)) = handle.await {
            if size > 0 {
                option.size = Some(size);
            }
        }
    }
    Ok(options)
}

/// Download one wallpaper quality into the user's videos folder and add it
/// to the library. Returns the new (or existing) library entry.
#[tauri::command]
pub async fn discover_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_url: String,
    title: String,
    quality: Option<String>,
) -> Result<wallpaper_library::WallpaperEntry, CommandError> {
    let url = validate_download_url(&download_url)?;
    let quality = quality.unwrap_or_default();
    let dir = downloads_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|err| CommandError::new(format!("could not create {}: {err}", dir.display())))?;
    let file_name = file_name_for(&title, &quality, &download_url);
    let final_path = dir.join(&file_name);

    // Already downloaded: just make sure it is in the library.
    if final_path.exists() && final_path.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        return import_downloaded(&app, &state, &final_path);
    }

    let total = probe_content_length(url.as_str()).await.unwrap_or(0);

    // Save to a `.part` file so a broken download never leaves a corrupt MP4 in
    // the library; rename only after curl reports success.
    let part_path = dir.join(format!("{file_name}.part"));
    let _ = std::fs::remove_file(&part_path);
    let mut child = curl_command()
        .args([
            "-sS",
            "-L",
            "--fail",
            "--max-time",
            "1800",
            "--connect-timeout",
            "15",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "-A",
            USER_AGENT,
            "-H",
            "Accept: video/mp4,*/*",
            "-o",
        ])
        .arg(&part_path)
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| CommandError::new(format!("could not start curl: {err}")))?;

    let mut downloaded: u64 = 0;
    let mut last_emit = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if let Ok(meta) = std::fs::metadata(&part_path) {
                    let len = meta.len();
                    if len != downloaded && last_emit.elapsed() >= Duration::from_millis(250) {
                        downloaded = len;
                        last_emit = std::time::Instant::now();
                        let _ = app.emit(
                            "discover-download-progress",
                            &DownloadProgress {
                                url: download_url.clone(),
                                downloaded,
                                total,
                            },
                        );
                    }
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            Err(err) => {
                let _ = child.kill();
                let _ = std::fs::remove_file(&part_path);
                return Err(CommandError::new(format!("download failed: {err}")));
            }
        }
    };

    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        use std::io::Read;
        let _ = pipe.read_to_string(&mut stderr);
    }
    if !status.success() {
        let _ = std::fs::remove_file(&part_path);
        return Err(CommandError::new(format!(
            "download failed: {}",
            fail_message(stderr.as_bytes(), &download_url)
        )));
    }
    let downloaded = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if downloaded == 0 {
        let _ = std::fs::remove_file(&part_path);
        return Err(CommandError::new("download was empty"));
    }
    // Rename over an existing file (Windows refuses if the target exists).
    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&part_path, &final_path)
        .map_err(|err| CommandError::new(format!("could not finalise download: {err}")))?;
    let _ = app.emit(
        "discover-download-progress",
        &DownloadProgress {
            url: download_url,
            downloaded,
            total: if total > 0 { total } else { downloaded },
        },
    );
    tracing::info!(path = %final_path.display(), bytes = downloaded, "wallpaper downloaded");

    import_downloaded(&app, &state, &final_path)
}

/// File size of the download, used for the progress bar. The site answers a
/// one-byte range request with `Content-Range: bytes 0-0/<total>`; `None`
/// when the server does not say (the progress bar then shows downloaded bytes
/// only).
async fn probe_content_length(url: &str) -> Option<u64> {
    let url = url.to_string();
    tokio::task::spawn_blocking(move || {
        let output = curl_command()
            .args([
                "-sS",
                "-L",
                "-D",
                "-",
                "-o",
                "NUL",
                "-r",
                "0-0",
                "--max-time",
                "30",
                "--connect-timeout",
                "15",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "-A",
                USER_AGENT,
                &url,
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut total = None;
        for line in text.lines() {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            if name.trim().eq_ignore_ascii_case("content-range") {
                if let Some(size) = value.trim().rsplit('/').next().and_then(|s| s.trim().parse::<u64>().ok()) {
                    total = Some(size);
                }
            } else if name.trim().eq_ignore_ascii_case("content-length") && total.is_none() {
                if let Ok(len) = value.trim().parse::<u64>() {
                    // Only trust a length larger than the one-byte probe.
                    if len > 1 {
                        total = Some(len);
                    }
                }
            }
        }
        total
    })
    .await
    .ok()
    .flatten()
}

/// Add a downloaded file to the library, persist, and tell the UI.
fn import_downloaded(
    app: &AppHandle,
    state: &AppState,
    path: &std::path::Path,
) -> Result<wallpaper_library::WallpaperEntry, CommandError> {
    let entry = {
        let mut library = state.library.lock().expect("library lock poisoned");
        let entry = library.import(path)?;
        library.save()?;
        entry
    };
    if let Err(err) = app.emit("library-changed", ()) {
        tracing::debug!(%err, "failed to emit library-changed");
    }
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cats() -> HashMap<u64, RestCategory> {
        let mut cats = HashMap::new();
        for (id, slug, name) in [
            (125u64, "2560x1440", "2K (2560x1440)"),
            (70, "4k", "4K (3840x2160)"),
            (4237, "8k-7680x4320", "8K (7680x4320)"),
            (9, "fantasy-live-wallpapers", "Fantasy Live Wallpapers"),
            (8, "sci-fi-live-wallpapers", "Sci-Fi Live Wallpapers"),
        ] {
            cats.insert(id, RestCategory { id, slug: slug.to_string(), name: name.to_string() });
        }
        cats
    }

    const SAMPLE: &str = r#"[
      {"id":54732,"link":"https://livewallpapers4free.com/yakuza-ink-steel-and-honor/",
       "title":{"rendered":"Yakuza &#8211; Ink Steel and Honor"},
       "categories":[125,70,4237,9],
       "_embedded":{"wp:featuredmedia":[{"source_url":"https://livewallpapers4free.com/wp-content/uploads/full.jpg",
         "media_details":{"sizes":{"enjoyvideo_post_thumb":{"source_url":"https://livewallpapers4free.com/wp-content/uploads/yakuza-480x270.jpg"},
                                  "medium":{"source_url":"https://livewallpapers4free.com/wp-content/uploads/yakuza-300x169.jpg"}}}}]}},
      {"id":13474,"link":"https://livewallpapers4free.com/feraligatr-waterfall/",
       "title":{"rendered":"Feraligatr <b>&amp;</b> Waterfall"},
       "categories":[8],
       "_embedded":{"wp:featuredmedia":[{"source_url":"https://livewallpapers4free.com/wp-content/uploads/feraligatr.jpg","media_details":{"sizes":{}}}]}},
      {"id":1,"link":"https://evil.example/x/","title":{"rendered":"Bad host"},"categories":[]}
    ]"#;

    const POST: &str = r#"
<section class="enjoyvideo-downloads"><h2 class="enjoyvideo-downloads-title">Download Live Wallpaper</h2>
<div class="enjoyvideo-download-list">
  <div class="wp-block-button enjoyvideo-download-row"><a data-e-Disable-Page-Transition="true" class="dlm-download-link dlm-download-default wp-block-button__link wp-element-button" title="" href="https://livewallpapers4free.com/download/54743/" rel="nofollow" id="download-link-54743" data-redirect="false" ><span class="enjoyvideo-download-details"><span class="enjoyvideo-download-name">Full HD</span><span class="enjoyvideo-download-meta">1920 × 1080<span class="enjoyvideo-download-dot" aria-hidden="true"> · </span><span class="dlm-download-count-value">31 downloads</span></span></span><span class="enjoyvideo-download-action"><span class="enjoyvideo-download-icon" aria-hidden="true">↓</span>Download</span><span class="screen-reader-text"> yakuza-ink-steel-and-honor-HD-live.mp4</span></a></div>
  <div class="wp-block-button enjoyvideo-download-row"><a class="dlm-download-link" href="https://livewallpapers4free.com/download/54737/" rel="nofollow"><span class="enjoyvideo-download-details"><span class="enjoyvideo-download-name">4K UHD</span><span class="enjoyvideo-download-meta">3840 × 2160<span class="enjoyvideo-download-dot"> · </span><span class="dlm-download-count-value">137 downloads</span></span></span></a></div>
  <div class="wp-block-button enjoyvideo-download-row"><a class="dlm-download-link" href="https://evil.example/download/1/"><span class="enjoyvideo-download-name">Bad</span></a></div>
</div></section>
"#;

    #[test]
    fn parses_posts_from_a_rest_page() {
        let items = parse_rest_posts(SAMPLE, &test_cats()).unwrap();
        assert_eq!(items.len(), 2);

        let first = &items[0];
        assert_eq!(first.id, "54732");
        assert_eq!(first.title, "Yakuza – Ink Steel and Honor");
        assert_eq!(first.category, "fantasy");
        assert_eq!(first.category_label, "Fantasy");
        assert_eq!(first.resolutions, "2K · 4K · 8K");
        assert_eq!(first.page_url, "https://livewallpapers4free.com/yakuza-ink-steel-and-honor/");
        assert_eq!(
            first.thumb_url,
            "https://livewallpapers4free.com/wp-content/uploads/yakuza-480x270.jpg"
        );

        let second = &items[1];
        assert_eq!(second.title, "Feraligatr & Waterfall");
        assert_eq!(second.category, "sci-fi");
        assert_eq!(second.category_label, "Sci-Fi");
        assert_eq!(second.resolutions, "");
        assert_eq!(second.thumb_url, "https://livewallpapers4free.com/wp-content/uploads/feraligatr.jpg");
    }

    #[test]
    fn unknown_categories_fall_back_to_other() {
        let json = r#"[{"id":2,"link":"https://livewallpapers4free.com/a/","title":{"rendered":"A"},"categories":[999]}]"#;
        let items = parse_rest_posts(json, &test_cats()).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].category, "other");
        assert_eq!(items[0].category_label, "Other");
        assert_eq!(items[0].thumb_url, "");
    }

    #[test]
    fn parses_download_options_from_a_post_page() {
        let options = parse_download_options(POST);
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].name, "Full HD");
        assert_eq!(options[0].dimensions, "1920 × 1080");
        assert_eq!(options[0].downloads, "31 downloads");
        assert_eq!(options[0].url, "https://livewallpapers4free.com/download/54743/");
        assert_eq!(options[1].name, "4K UHD");
        assert_eq!(options[1].dimensions, "3840 × 2160");
        assert_eq!(options[1].url, "https://livewallpapers4free.com/download/54737/");
    }

    #[test]
    fn post_pages_without_the_section_have_no_options() {
        assert!(parse_download_options("<html><body>no downloads</body></html>").is_empty());
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(
            file_name_for("Yakuza – Ink Steel and Honor", "4K UHD", "https://livewallpapers4free.com/download/1/"),
            "Yakuza Ink Steel and Honor (4K UHD).mp4"
        );
        assert_eq!(
            file_name_for("Firefly Afterflare", "", "https://livewallpapers4free.com/download/1/"),
            "Firefly Afterflare.mp4"
        );
        assert_eq!(
            file_name_for("A/B:C*D?\"E<F>G|H", "Full HD", "https://livewallpapers4free.com/download/1/"),
            "A B C D E F G H (Full HD).mp4"
        );
        assert_eq!(
            file_name_for("   ", "", "https://livewallpapers4free.com/download/1/"),
            "1.mp4"
        );
        assert!(file_name_for("桜の少女", "2K QHD", "x").starts_with("桜の少女 (2K QHD)"));
    }

    #[test]
    fn urls_are_checked() {
        assert!(validate_download_url("https://livewallpapers4free.com/download/54743/").is_ok());
        assert!(validate_download_url("http://livewallpapers4free.com/download/54743/").is_err());
        assert!(validate_download_url("https://evil.example/download/54743/").is_err());
        assert!(validate_download_url("https://livewallpapers4free.com/yakuza/").is_err());
        assert!(validate_download_url("https://livewallpapers4free.com/download/../x/").is_err());
        assert!(validate_page_url("https://livewallpapers4free.com/yakuza-ink-steel-and-honor/").is_ok());
        assert!(validate_page_url("https://livewallpapers4free.com/download/54743/").is_err());
        assert!(validate_page_url("https://livewallpapers4free.com/").is_err());
        assert!(validate_page_url("https://evil.example/page/").is_err());
    }

    #[tokio::test]
    #[ignore = "network test: fetches the live livewallpapers4free.com catalog"]
    async fn live_catalog_is_complete_and_valid() {
        let catalog = fetch_catalog(None).await.expect("live fetch");
        assert!(
            catalog.items.len() > 1000,
            "expected a full catalog, got {}",
            catalog.items.len()
        );
        assert!(catalog.total_pages > 10);
        assert!(
            catalog.complete,
            "catalog is incomplete ({} items, {} failed pages, {} total pages)",
            catalog.items.len(),
            catalog.failed_pages,
            catalog.total_pages
        );
        let unique: HashSet<&String> = catalog.items.iter().map(|i| &i.page_url).collect();
        assert_eq!(unique.len(), catalog.items.len(), "duplicate items");
        for item in &catalog.items {
            assert!(!item.title.is_empty());
            assert!(validate_page_url(&item.page_url).is_ok(), "bad url {}", item.page_url);
            assert!(item.thumb_url.starts_with("https://"), "bad thumb for {}", item.title);
        }
        let labelled = catalog.items.iter().filter(|i| i.category != "other").count();
        assert!(labelled > catalog.items.len() / 2, "categories did not resolve ({labelled} labelled)");
        let with_badge = catalog.items.iter().filter(|i| !i.resolutions.is_empty()).count();
        assert!(with_badge > catalog.items.len() / 2, "resolution badges missing ({with_badge} found)");
        eprintln!("first: {} | {} | {}", catalog.items[0].title, catalog.items[0].category_label, catalog.items[0].resolutions);
        eprintln!(
            "catalog: {} items over {} pages, {} failed pages",
            catalog.items.len(),
            catalog.total_pages,
            catalog.failed_pages
        );
    }

    #[test]
    fn downloads_dir_is_inside_the_user_profile() {
        let dir = downloads_dir();
        assert_eq!(dir.file_name().unwrap(), "Cloudy Wallpapers");
        assert_eq!(dir.parent().unwrap().file_name().unwrap(), "Videos");
    }
}
