//! Images from URLs, files and `data:` URLs: avatars, world thumbnails,
//! screenshots. Gallery: `--page images`, the web's `?page=images`.
//!
//! - [`RemoteImages`] (a global) loads each source once, off the UI thread:
//!   local paths, `file://` and `data:` URLs directly; `http(s)` through the
//!   app's [`ImageFetch`] (the backend's VRChat image fetcher, with its
//!   cookies, user agent and proxy), backed by a disk cache when
//!   [`RemoteImages::with_disk_cache`] names a folder.
//! - Each image is decoded only as large as it is drawn: callers give a
//!   size hint ([`RemoteImage::size_hint`]), rounded up to a step
//!   ([`decode_step`]), and the decode shrinks to it (animation frames
//!   too). The cache key is the source plus that step.
//! - The fullscreen viewer alone asks for the original size
//!   ([`full_image_state`]) and frees it itself ([`release_full_image`]).
//! - Decoded images stay in memory up to a byte budget; the least recently
//!   drawn are dropped (and freed on the GPU) past it, never one drawn in
//!   the last [`RECENT`].
//! - [`RemoteImage`] draws one, fading in over 200ms the first time it
//!   arrives (`FadeInImage`); [`EntityAvatar`] is the app's `EntityAvatar`.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::scale::px;
use gpui::{
    div, img, prelude::*, AnyElement, App, Global, ImageSource, ObjectFit, RenderImage,
    SharedString, Window,
};
use image::{Frame, ImageReader};
use sha2::{Digest, Sha256};
use smallvec::SmallVec;

use crate::components::icon;
use crate::theme::theme;

/// Bytes for a URL, produced off the UI thread.
pub type FetchFuture = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>>;

/// How the app downloads `http(s)` images. The future is polled on GPUI's
/// background executor, so a tokio client must run on its own runtime
/// (`handle.spawn(...)`) and hand back the result.
pub trait ImageFetch: Send + Sync {
    fn fetch(&self, url: &str) -> FetchFuture;
}

/// Images kept decoded in memory by default.
pub const MEMORY_LIMIT: usize = 400;
/// Decoded bytes kept in memory by default. Images on screen are never
/// dropped, so a page that shows more than this still draws them all.
pub const MEMORY_BUDGET: usize = 64 * 1024 * 1024;
/// Images not drawn for this long are dropped by the idle trim, so leaving
/// an image-heavy page gives its memory (and GPU textures) back even when
/// nothing new loads. The disk cache makes bringing them back cheap.
pub const IDLE_KEEP: Duration = Duration::from_secs(60);
/// How often the idle trim runs.
const TRIM_EVERY: Duration = Duration::from_secs(15);
/// Images drawn this recently are never evicted (they are on screen).
pub const RECENT: Duration = Duration::from_secs(2);
/// Decode sizes, in device pixels: a hint rounds up to the next one.
const STEPS: [u32; 7] = [32, 64, 128, 256, 512, 1024, 2048];
/// The longest side any still image keeps, hinted or not.
const MAX_SIDE: u32 = 2048;
/// The step of [`full_image_state`]: the image as it is.
const FULL_STEP: u32 = u32::MAX;
/// The longest side a full image keeps: past every VRChat screenshot (8K)
/// and within the GPU's texture limit.
const FULL_MAX_SIDE: u32 = 8192;
/// An animation larger than this once shrunk keeps only its first frame.
const ANIMATION_BUDGET: usize = 32 * 1024 * 1024;
/// Files kept in the disk cache; the oldest go past it.
pub const DISK_LIMIT: usize = 2000;
/// `transition-opacity duration-200 ease-out`.
const FADE: Duration = Duration::from_millis(200);
/// The wait after a first failed load.
const RETRY_FIRST: Duration = Duration::from_secs(30);

/// A source at one decode step (`0`: unhinted, full size up to
/// [`MAX_SIDE`]).
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    source: SharedString,
    step: u32,
}

enum Entry {
    Loading,
    Ready {
        image: Arc<RenderImage>,
        /// When it arrived, for the fade; `None` when it was already on
        /// hand the first time it was drawn (no fade, like a cached `<img>`).
        arrived: Option<Instant>,
        last_used: u64,
        drawn_at: Instant,
        bytes: usize,
    },
    /// The load failed; it is tried again when drawn after [`retry_delay`].
    Failed {
        /// When to try again; `None` while that try runs.
        retry_at: Option<Instant>,
        attempts: u32,
    },
}

/// The wait after the `attempts`th failure in a row: 30s, doubling up to 16
/// minutes, so a broken URL is not asked for over and over.
fn retry_delay(attempts: u32) -> Duration {
    RETRY_FIRST * (1 << attempts.saturating_sub(1).min(5))
}

pub struct RemoteImages {
    fetch: Option<Arc<dyn ImageFetch>>,
    disk: Option<Arc<PathBuf>>,
    limit: usize,
    budget: usize,
    entries: HashMap<Key, Entry>,
    /// White copies of loaded images, for [`RemoteImage::silhouette`].
    silhouettes: HashMap<Key, Arc<RenderImage>>,
    clock: u64,
}

impl Global for RemoteImages {}

impl Default for RemoteImages {
    fn default() -> Self {
        Self {
            fetch: None,
            disk: None,
            limit: MEMORY_LIMIT,
            budget: MEMORY_BUDGET,
            entries: HashMap::new(),
            silhouettes: HashMap::new(),
            clock: 0,
        }
    }
}

impl RemoteImages {
    /// Downloads `http(s)` images through `fetch`.
    pub fn with_fetch(mut self, fetch: Arc<dyn ImageFetch>) -> Self {
        self.fetch = Some(fetch);
        self
    }

    /// Keeps downloaded images in `dir` between runs.
    pub fn with_disk_cache(mut self, dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        prune_disk(&dir, DISK_LIMIT);
        self.disk = Some(Arc::new(dir));
        self
    }

    pub fn with_memory_limit(mut self, limit: usize) -> Self {
        self.limit = limit.max(1);
        self
    }

    /// Decoded bytes kept before the least recently drawn are dropped.
    pub fn with_memory_budget(mut self, bytes: usize) -> Self {
        self.budget = bytes;
        self
    }

    /// Installs the store as the global the image elements use, and starts
    /// the idle trim ([`IDLE_KEEP`]).
    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
        // An idle window does not redraw, so images on screen would look
        // unused: one forced redraw first marks everything on screen as drawn
        // (a minimized window draws nothing, so its images go, as they should).
        // An idle window left on screen is not redrawn for this: it keeps its
        // images, and its memory stays trimmed (`idle`).
        cx.spawn(async move |cx| loop {
            cx.background_executor().timer(TRIM_EVERY).await;
            if crate::idle::holding_frame() {
                continue;
            }
            cx.update(|cx| cx.refresh_windows());
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if !crate::idle::holding_frame() {
                cx.update(|cx| trim_unused(IDLE_KEEP, cx));
            }
        })
        .detach();
    }

    /// Decoded images in memory now.
    pub fn len(&self) -> usize {
        self.entries
            .values()
            .filter(|e| matches!(e, Entry::Ready { .. }))
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Decoded bytes in memory now.
    pub fn bytes(&self) -> usize {
        self.entries
            .values()
            .map(|e| match e {
                Entry::Ready { bytes, .. } => *bytes,
                _ => 0,
            })
            .sum()
    }
}

/// The decode step for a hint of `logical` pixels at `scale`: the first
/// [`STEPS`] entry at least that many device pixels; `0` (unhinted) past
/// the last.
pub fn decode_step(logical: f32, scale: f32) -> u32 {
    let device = (logical * scale.max(1.)).ceil().max(1.) as u32;
    STEPS.into_iter().find(|s| *s >= device).unwrap_or(0)
}

fn key_for(source: &SharedString, hint: Option<f32>, window: &Window) -> Key {
    Key {
        source: source.clone(),
        step: hint.map_or(0, |h| decode_step(h, window.scale_factor())),
    }
}

fn store(cx: &mut App) -> &mut RemoteImages {
    if !cx.has_global::<RemoteImages>() {
        cx.set_global(RemoteImages::default());
    }
    cx.global_mut::<RemoteImages>()
}

/// Where an image stands, for drawing.
pub enum ImageState {
    Loading,
    /// The image and its opacity (below 1 while fading in).
    Ready(Arc<RenderImage>, f32),
    Failed,
}

/// The state of `source`, starting its load the first time it is asked for.
/// Decoded at full size (up to [`MAX_SIDE`]); prefer [`image_state_hinted`].
pub fn image_state(source: &SharedString, window: &mut Window, cx: &mut App) -> ImageState {
    image_state_hinted(source, None, window, cx)
}

/// [`image_state`] decoded for drawing at most `hint` logical pixels on its
/// shorter side.
pub fn image_state_hinted(
    source: &SharedString,
    hint: Option<f32>,
    window: &mut Window,
    cx: &mut App,
) -> ImageState {
    state_of(key_for(source, hint, window), window, cx)
}

/// `source` at its own size (up to [`FULL_MAX_SIDE`]), for the fullscreen
/// viewer. Kept outside the memory budget: give it back with
/// [`release_full_image`] when it is no longer shown.
pub fn full_image_state(source: &SharedString, window: &mut Window, cx: &mut App) -> ImageState {
    let key = Key {
        source: source.clone(),
        step: FULL_STEP,
    };
    state_of(key, window, cx)
}

/// Frees what [`full_image_state`] loaded for `source`, on the GPU too. A
/// load still running is thrown away when it ends.
pub fn release_full_image(source: &SharedString, cx: &mut App) {
    if !cx.has_global::<RemoteImages>() {
        return;
    }
    let key = Key {
        source: source.clone(),
        step: FULL_STEP,
    };
    if let Some(Entry::Ready { image, .. }) = cx.global_mut::<RemoteImages>().entries.remove(&key) {
        // Deferred: a window being updated right now would be skipped.
        cx.defer(move |cx| cx.drop_image(image, None));
    }
}

fn state_of(key: Key, window: &mut Window, cx: &mut App) -> ImageState {
    let images = store(cx);
    images.clock += 1;
    let now = images.clock;
    match images.entries.get_mut(&key) {
        Some(Entry::Ready {
            image,
            arrived,
            last_used,
            drawn_at,
            ..
        }) => {
            *last_used = now;
            *drawn_at = Instant::now();
            let opacity = match arrived {
                Some(at) => {
                    let t = (at.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.);
                    if t < 1. {
                        window.request_animation_frame();
                    } else {
                        *arrived = None;
                    }
                    // ease-out
                    1. - (1. - t) * (1. - t)
                }
                None => 1.,
            };
            ImageState::Ready(image.clone(), opacity)
        }
        Some(Entry::Loading) => ImageState::Loading,
        Some(Entry::Failed { retry_at, .. }) => {
            // Still drawn as failed while the new try runs.
            if retry_at.is_some_and(|at| Instant::now() >= at) {
                *retry_at = None;
                start_load(key, cx);
            }
            ImageState::Failed
        }
        None => {
            images.entries.insert(key.clone(), Entry::Loading);
            start_load(key, cx);
            ImageState::Loading
        }
    }
}

fn start_load(key: Key, cx: &mut App) {
    let source = key.source.clone();
    let step = key.step;
    let images = cx.global::<RemoteImages>();
    let remote = source.starts_with("http://") || source.starts_with("https://");
    let fetch = images.fetch.clone();
    let disk = images.disk.clone();
    let task = cx.background_spawn({
        async move {
            if remote {
                let cached = disk.as_ref().map(|dir| dir.join(cache_name(&source)));
                if let Some(path) = &cached {
                    if let Ok(bytes) = std::fs::read(path) {
                        match decode_sized(&bytes, step) {
                            Ok(image) => {
                                // Touch it, so pruning keeps recently used files.
                                let _ = std::fs::File::options()
                                    .append(true)
                                    .open(path)
                                    .and_then(|f| f.set_modified(std::time::SystemTime::now()));
                                return Ok(image);
                            }
                            // A bad file must not fail every later try.
                            Err(_) => {
                                let _ = std::fs::remove_file(path);
                            }
                        }
                    }
                }
                let fetch = fetch.ok_or("no image fetcher for http(s) images")?;
                let bytes = fetch.fetch(&source).await?;
                let image = decode_sized(&bytes, step)?;
                // Only what decodes is kept: an error page is asked for again.
                if let Some(path) = &cached {
                    let _ = std::fs::write(path, &bytes);
                }
                Ok(image)
            } else {
                decode_sized(&read_local(&source)?, step)
            }
        }
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let images = cx.global_mut::<RemoteImages>();
            // Released while loading, or already loaded by a later request.
            if matches!(images.entries.get(&key), None | Some(Entry::Ready { .. })) {
                return;
            }
            images.clock += 1;
            let entry = match result {
                Ok(image) => Entry::Ready {
                    bytes: image_bytes(&image),
                    image: Arc::new(image),
                    arrived: Some(Instant::now()),
                    last_used: images.clock,
                    drawn_at: Instant::now(),
                },
                Err(_) => {
                    let attempts = match images.entries.get(&key) {
                        Some(Entry::Failed { attempts, .. }) => attempts + 1,
                        _ => 1,
                    };
                    Entry::Failed {
                        retry_at: Some(Instant::now() + retry_delay(attempts)),
                        attempts,
                    }
                }
            };
            images.entries.insert(key, entry);
            evict(cx);
            cx.refresh_windows();
        })
    })
    .detach();
}

/// Decoded size of every frame (BGRA, 4 bytes a pixel).
fn image_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .map(|i| {
            let size = image.size(i);
            size.width.0 as usize * size.height.0 as usize * 4
        })
        .sum()
}

/// Drops the least recently drawn images past the count limit or the byte
/// budget, sparing any drawn in the last [`RECENT`] (on screen now).
fn evict(cx: &mut App) {
    let images = cx.global_mut::<RemoteImages>();
    let mut ready: Vec<(u64, Key, usize, Instant)> = images
        .entries
        .iter()
        // A full image is its viewer's to free, and must not push out the
        // page's thumbnails.
        .filter(|(key, _)| key.step != FULL_STEP)
        .filter_map(|(key, entry)| match entry {
            Entry::Ready {
                last_used,
                bytes,
                drawn_at,
                ..
            } => Some((*last_used, key.clone(), *bytes, *drawn_at)),
            _ => None,
        })
        .collect();
    let mut count = ready.len();
    let mut total: usize = ready.iter().map(|r| r.2).sum();
    if count <= images.limit && total <= images.budget {
        return;
    }
    ready.sort_by_key(|r| r.0);
    let mut dropped = Vec::new();
    for (_, key, bytes, drawn_at) in ready {
        if count <= images.limit && total <= images.budget {
            break;
        }
        if drawn_at.elapsed() < RECENT {
            continue;
        }
        if let Some(Entry::Ready { image, .. }) = images.entries.remove(&key) {
            dropped.push(image);
        }
        if let Some(white) = images.silhouettes.remove(&key) {
            dropped.push(white);
        }
        count -= 1;
        total -= bytes;
    }
    for image in dropped {
        cx.drop_image(image, None);
    }
}

/// Drops every decoded image (and its silhouette) not drawn in the last
/// `keep`, whatever the limits: the eviction above only runs when a new image
/// arrives, so without this a page left behind keeps its images for good.
pub fn trim_unused(keep: Duration, cx: &mut App) {
    let Some(images) = cx.try_global::<RemoteImages>() else {
        return;
    };
    let stale: Vec<Key> = images
        .entries
        .iter()
        .filter_map(|(key, entry)| match entry {
            Entry::Ready { drawn_at, .. } if drawn_at.elapsed() >= keep => Some(key.clone()),
            _ => None,
        })
        .collect();
    if stale.is_empty() {
        return;
    }
    let images = cx.global_mut::<RemoteImages>();
    let mut dropped = Vec::new();
    for key in stale {
        if let Some(Entry::Ready { image, .. }) = images.entries.remove(&key) {
            dropped.push(image);
        }
        if let Some(white) = images.silhouettes.remove(&key) {
            dropped.push(white);
        }
    }
    for image in dropped {
        cx.drop_image(image, None);
    }
}

fn cache_name(url: &str) -> String {
    let digest = Sha256::digest(url.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Keeps the `limit` most recently used files in `dir`.
fn prune_disk(dir: &Path, limit: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some((meta.modified().ok()?, e.path()))
        })
        .collect();
    if files.len() <= limit {
        return;
    }
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, path) in files.into_iter().skip(limit) {
        let _ = std::fs::remove_file(path);
    }
}

fn read_local(source: &str) -> Result<Vec<u8>, String> {
    if let Some(rest) = source.strip_prefix("data:") {
        let (meta, data) = rest.split_once(',').ok_or("bad data URL")?;
        if !meta.ends_with(";base64") {
            return Err("only base64 data URLs".into());
        }
        use base64::Engine;
        return base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .map_err(|e| e.to_string());
    }
    let path = source.strip_prefix("file:///").unwrap_or(source);
    std::fs::read(path).map_err(|e| e.to_string())
}

/// Every frame of an animated GIF, WebP or APNG, as GPUI's BGRA frames
/// with their delays; `None` for a still image or another format.
fn decode_animation(bytes: &[u8], step: u32) -> Option<RenderImage> {
    use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
    use image::AnimationDecoder;
    let cursor = || std::io::Cursor::new(bytes);
    let frames: Vec<Frame> = match image::guess_format(bytes).ok()? {
        image::ImageFormat::Gif => GifDecoder::new(cursor())
            .ok()?
            .into_frames()
            .collect_frames(),
        image::ImageFormat::WebP => {
            let decoder = WebPDecoder::new(cursor()).ok()?;
            if !decoder.has_animation() {
                return None;
            }
            decoder.into_frames().collect_frames()
        }
        image::ImageFormat::Png => {
            let decoder = PngDecoder::new(cursor()).ok()?;
            if !decoder.is_apng().ok()? {
                return None;
            }
            decoder.apng().ok()?.into_frames().collect_frames()
        }
        _ => return None,
    }
    .ok()?;
    if frames.len() < 2 {
        return None;
    }
    let frames: SmallVec<[Frame; 1]> = frames
        .into_iter()
        .map(|frame| {
            let delay = frame.delay();
            let (left, top) = (frame.left(), frame.top());
            let buffer = frame.into_buffer();
            let (w, h) = buffer.dimensions();
            let factor = shrink_factor(w, h, step);
            let mut buffer = shrink(buffer, factor);
            for pixel in buffer.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            let scale = |v: u32| (v as f32 * factor) as u32;
            Frame::from_parts(buffer, scale(left), scale(top), delay)
        })
        .collect();
    let image = RenderImage::new(frames);
    if image_bytes(&image) > ANIMATION_BUDGET {
        // Too big to keep playing: the first frame alone.
        let first = image.as_bytes(0)?.to_vec();
        let size = image.size(0);
        let buffer = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, first)?;
        return Some(RenderImage::new(SmallVec::<[Frame; 1]>::from_elem(
            Frame::new(buffer),
            1,
        )));
    }
    Some(image)
}

/// How much to scale a `w`x`h` image for `step` (`<= 1`): its shorter side
/// down to the step (cover-fit stays sharp), its longer side within
/// [`MAX_SIDE`]; [`FULL_STEP`] only within [`FULL_MAX_SIDE`].
fn shrink_factor(w: u32, h: u32, step: u32) -> f32 {
    let (short, long) = (w.min(h).max(1) as f32, w.max(h).max(1) as f32);
    if step == FULL_STEP {
        return (FULL_MAX_SIDE as f32 / long).min(1.);
    }
    let mut factor = (MAX_SIDE as f32 / long).min(1.);
    if step > 0 {
        factor = factor.min(step as f32 / short);
    }
    factor
}

fn shrink(buffer: image::RgbaImage, factor: f32) -> image::RgbaImage {
    if factor >= 1. {
        return buffer;
    }
    let (w, h) = buffer.dimensions();
    let nw = ((w as f32 * factor).round() as u32).max(1);
    let nh = ((h as f32 * factor).round() as u32).max(1);
    image::imageops::resize(&buffer, nw, nh, image::imageops::FilterType::Triangle)
}

/// Decodes to GPUI's BGRA frames at full size (up to [`MAX_SIDE`]).
#[cfg(test)]
fn decode(bytes: &[u8]) -> Result<RenderImage, String> {
    decode_sized(bytes, 0)
}

/// Decodes to GPUI's BGRA frames, shrunk for `step` (see
/// [`shrink_factor`]): every frame of an animation (drawn playing by an
/// `img` with an id, see [`AnimatedImage`]), else one.
fn decode_sized(bytes: &[u8], step: u32) -> Result<RenderImage, String> {
    if let Some(animation) = decode_animation(bytes, step) {
        return Ok(animation);
    }
    let reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let rgba = reader.decode().map_err(|e| e.to_string())?.into_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgba = shrink(rgba, shrink_factor(w, h, step));
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let frames: SmallVec<[Frame; 1]> = SmallVec::from_elem(Frame::new(rgba), 1);
    Ok(RenderImage::new(frames))
}

/// Every pixel made white, its alpha kept: CSS `brightness(0) invert`.
fn whiten(image: &RenderImage) -> Option<RenderImage> {
    let frames: SmallVec<[Frame; 1]> = (0..image.frame_count())
        .map(|i| {
            let size = image.size(i);
            let mut bytes = image.as_bytes(i)?.to_vec();
            for pixel in bytes.as_chunks_mut::<4>().0 {
                pixel[..3].fill(255);
            }
            let buffer =
                image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)?;
            Some(Frame::new(buffer))
        })
        .collect::<Option<_>>()?;
    Some(RenderImage::new(frames))
}

/// The white copy of `source`'s loaded `image`, made once.
fn silhouette_of(key: &Key, image: &Arc<RenderImage>, cx: &mut App) -> Arc<RenderImage> {
    let images = store(cx);
    if let Some(white) = images.silhouettes.get(key) {
        return white.clone();
    }
    match whiten(image) {
        Some(white) => {
            let white = Arc::new(white);
            images.silhouettes.insert(key.clone(), white.clone());
            white
        }
        None => image.clone(),
    }
}

/// An image filling its parent (`size-full object-cover`), fading in on
/// arrival; nothing while loading (the parent's own background shows, as
/// with the web's transparent `<img>`), the fallback if it fails or the
/// source is empty.
#[derive(IntoElement)]
pub struct RemoteImage {
    source: SharedString,
    fallback: Option<AnyElement>,
    radius: f32,
    silhouette: bool,
    hint: Option<f32>,
}

impl RemoteImage {
    pub fn new(source: impl Into<SharedString>) -> Self {
        Self {
            source: source.into(),
            fallback: None,
            radius: 0.,
            silhouette: false,
            hint: None,
        }
    }

    /// The most logical pixels it is drawn at (its box's larger side):
    /// decoded no larger than that needs. Unhinted, full size.
    pub fn size_hint(mut self, logical: f32) -> Self {
        self.hint = Some(logical);
        self
    }

    /// Drawn as a white silhouette (`brightness-0 invert`): monochrome
    /// favicons on a dark background.
    pub fn silhouette(mut self, on: bool) -> Self {
        self.silhouette = on;
        self
    }

    pub fn fallback(mut self, fallback: impl IntoElement) -> Self {
        self.fallback = Some(fallback.into_any_element());
        self
    }

    /// The parent's corner radius: GPUI's `overflow_hidden` clips to the
    /// box, not its rounded corners, so the image rounds its own.
    pub fn rounded(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
}

impl RenderOnce for RemoteImage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fallback = || self.fallback.unwrap_or_else(|| div().into_any_element());
        if self.source.is_empty() {
            return fallback();
        }
        match image_state_hinted(&self.source, self.hint, window, cx) {
            ImageState::Ready(image, opacity) => img(ImageSource::Render(if self.silhouette {
                silhouette_of(&key_for(&self.source, self.hint, window), &image, cx)
            } else {
                image
            }))
            .size_full()
            .object_fit(ObjectFit::Cover)
            .rounded(px(self.radius))
            .opacity(opacity)
            .into_any_element(),
            ImageState::Loading => div().size_full().into_any_element(),
            ImageState::Failed => fallback(),
        }
    }
}

/// A remote image that plays when animated (GIF, WebP, APNG): GPUI's
/// `img` keeps the frame clock in element state, so it needs an id.
/// `object-contain` or `object-cover` as `fit` says; nothing while
/// loading or on failure (`FadeInImage fallback={null}`).
#[derive(IntoElement)]
pub struct AnimatedImage {
    id: gpui::ElementId,
    source: SharedString,
    fit: ObjectFit,
    hint: Option<f32>,
}

impl AnimatedImage {
    pub fn new(id: impl Into<gpui::ElementId>, source: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            fit: ObjectFit::Cover,
            hint: None,
        }
    }
    pub fn fit(mut self, fit: ObjectFit) -> Self {
        self.fit = fit;
        self
    }
    /// See [`RemoteImage::size_hint`]; shrinks every frame.
    pub fn size_hint(mut self, logical: f32) -> Self {
        self.hint = Some(logical);
        self
    }
}

impl RenderOnce for AnimatedImage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.source.is_empty() {
            return div().into_any_element();
        }
        match image_state_hinted(&self.source, self.hint, window, cx) {
            ImageState::Ready(image, opacity) => img(ImageSource::Render(image))
                .id(self.id)
                .size_full()
                .object_fit(self.fit)
                .opacity(opacity)
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }
}

/// Any decoded image as a GPUI source, for `img()` with other fits.
pub fn loaded(source: &SharedString, window: &mut Window, cx: &mut App) -> Option<ImageSource> {
    loaded_hinted(source, None, window, cx)
}

/// [`loaded`] with a size hint (see [`RemoteImage::size_hint`]).
pub fn loaded_hinted(
    source: &SharedString,
    hint: Option<f32>,
    window: &mut Window,
    cx: &mut App,
) -> Option<ImageSource> {
    match image_state_hinted(source, hint, window, cx) {
        ImageState::Ready(image, _) => Some(ImageSource::Render(image)),
        _ => None,
    }
}

/// `EntityAvatar`'s kinds: the fallback icon and the frame's shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    /// `UsersRound`, square.
    Group,
    /// `Globe`, landscape.
    World,
    /// `PersonStanding`, square.
    Avatar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EntitySize {
    /// `h-10 rounded-[10px]` (world `w-[53px]`).
    #[default]
    Lg,
    /// `h-12 rounded-xl` (world `w-16`).
    Xl,
}

/// `EntityAvatar`: a `bg-muted` frame with a `ring-1 ring-inset
/// ring-foreground/10`, the image covering it, or the kind's 16px muted
/// icon when there is none or it fails.
#[derive(IntoElement)]
pub struct EntityAvatar {
    kind: EntityKind,
    url: SharedString,
    size: EntitySize,
}

impl EntityAvatar {
    pub fn new(kind: EntityKind, url: impl Into<SharedString>) -> Self {
        Self {
            kind,
            url: url.into(),
            size: EntitySize::Lg,
        }
    }

    pub fn size(mut self, size: EntitySize) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for EntityAvatar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let (h, radius, square, landscape) = match self.size {
            EntitySize::Lg => (40., 10., 40., 53.),
            EntitySize::Xl => (48., 12., 48., 64.),
        };
        let w = if self.kind == EntityKind::World {
            landscape
        } else {
            square
        };
        let fallback = icon(
            match self.kind {
                EntityKind::Group => "users-round",
                EntityKind::World => "globe",
                EntityKind::Avatar => "person-standing",
            },
            16.,
            p.get("muted-foreground"),
        );
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .w(px(w))
            .h(px(h))
            .rounded(px(radius))
            .bg(p.get("muted"))
            .child(
                RemoteImage::new(self.url)
                    .size_hint(w)
                    .fallback(fallback)
                    .rounded(radius),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(radius))
                    .border_1()
                    .border_color(p.get("foreground/10")),
            )
    }
}

/// Makes every failed source due again (after signing in or reconnecting);
/// each is retried when next drawn.
pub fn retry_failed(cx: &mut App) {
    let images = store(cx);
    let now = Instant::now();
    for entry in images.entries.values_mut() {
        if let Entry::Failed {
            retry_at: Some(at),
            attempts,
        } = entry
        {
            *at = now;
            *attempts = 0;
        }
    }
    cx.refresh_windows();
}

/// Whether any size of `source` is in an entry state `pred` accepts.
fn any_entry(source: &str, cx: &App, pred: fn(&Entry) -> bool) -> bool {
    cx.try_global::<RemoteImages>().is_some_and(|images| {
        images
            .entries
            .iter()
            .any(|(k, e)| k.source == source && pred(e))
    })
}

/// Whether `source` is in memory at any size, without starting a load.
pub fn is_loaded(source: &str, cx: &App) -> bool {
    any_entry(source, cx, |e| matches!(e, Entry::Ready { .. }))
}

/// Whether `source` failed to load at any size, without starting a load.
pub fn is_failed(source: &str, cx: &App) -> bool {
    any_entry(source, cx, |e| matches!(e, Entry::Failed { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_image_keeps_its_own_size() {
        assert_eq!(shrink_factor(3840, 2160, 0), 2048. / 3840.);
        assert_eq!(shrink_factor(3840, 2160, FULL_STEP), 1.);
        assert_eq!(shrink_factor(7680, 4320, FULL_STEP), 1.);
        assert_eq!(shrink_factor(16384, 100, FULL_STEP), 0.5);
    }

    const PNG_1X1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn decodes_png_and_data_urls() {
        let image = decode(PNG_1X1).unwrap();
        assert_eq!(image.frame_count(), 1);
        use base64::Engine;
        let url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(PNG_1X1)
        );
        assert_eq!(read_local(&url).unwrap(), PNG_1X1);
        assert!(decode(b"<html>error</html>").is_err());
    }

    #[test]
    fn steps_round_up_and_shrink_keeps_cover_side() {
        assert_eq!(decode_step(40., 1.), 64);
        assert_eq!(decode_step(40., 1.5), 64);
        assert_eq!(decode_step(96., 2.), 256);
        assert_eq!(decode_step(5000., 1.), 0);
        // Shorter side down to the step.
        assert_eq!(shrink_factor(1024, 512, 128), 0.25);
        // Never enlarged.
        assert_eq!(shrink_factor(100, 100, 256), 1.);
        // Unhinted: only the longest-side cap.
        assert_eq!(shrink_factor(4096, 1024, 0), 0.5);
        let big = image::RgbaImage::from_pixel(400, 200, image::Rgba([1, 2, 3, 255]));
        assert_eq!(shrink(big, 0.5).dimensions(), (200, 100));
    }

    #[test]
    fn retries_back_off_and_stop_growing() {
        assert_eq!(retry_delay(1), Duration::from_secs(30));
        assert_eq!(retry_delay(2), Duration::from_secs(60));
        assert_eq!(retry_delay(6), Duration::from_secs(960));
        assert_eq!(retry_delay(60), Duration::from_secs(960));
    }

    #[test]
    fn whiten_keeps_alpha() {
        let buffer = image::RgbaImage::from_raw(2, 1, vec![10, 20, 30, 255, 0, 0, 0, 0]).unwrap();
        let src = RenderImage::new(SmallVec::<[Frame; 1]>::from_elem(Frame::new(buffer), 1));
        let white = whiten(&src).unwrap();
        assert_eq!(
            white.as_bytes(0).unwrap(),
            &[255, 255, 255, 255, 255, 255, 255, 0]
        );
    }

    #[test]
    fn decodes_ico_favicons() {
        // DuckDuckGo's favicons (`BioLinkFavicon`) are `.ico` files.
        let rgba = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
        let mut ico = Vec::new();
        image::DynamicImage::ImageRgba8(rgba)
            .write_to(&mut std::io::Cursor::new(&mut ico), image::ImageFormat::Ico)
            .unwrap();
        assert_eq!(decode(&ico).unwrap().frame_count(), 1);
    }

    #[test]
    fn disk_cache_names_are_stable_and_prune_keeps_newest() {
        assert_eq!(cache_name("https://a/b"), cache_name("https://a/b"));
        assert_ne!(cache_name("https://a/b"), cache_name("https://a/c"));
        let dir = std::env::temp_dir().join(format!("kit-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..5 {
            let path = dir.join(format!("{i}"));
            std::fs::write(&path, b"x").unwrap();
            let t = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 + i);
            std::fs::File::options()
                .append(true)
                .open(&path)
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        prune_disk(&dir, 2);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["3", "4"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
