//! Images from URLs, files and `data:` URLs: avatars, world thumbnails,
//! screenshots. Gallery: `--page images`, the web's `?page=images`.
//!
//! - [`RemoteImages`] (a global) loads each source once, off the UI thread:
//!   local paths, `file://` and `data:` URLs directly; `http(s)` through the
//!   app's [`ImageFetch`] (the backend's VRChat image fetcher, with its
//!   cookies, user agent and proxy), backed by a disk cache when
//!   [`RemoteImages::with_disk_cache`] names a folder.
//! - Decoded images stay in memory up to a limit; the least recently drawn
//!   are dropped (and freed on the GPU) past it.
//! - [`RemoteImage`] draws one, fading in over 200ms the first time it
//!   arrives (`FadeInImage`); [`EntityAvatar`] is the app's `EntityAvatar`.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    div, img, prelude::*, px, AnyElement, App, Global, ImageSource, ObjectFit, RenderImage,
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
/// Files kept in the disk cache; the oldest go past it.
pub const DISK_LIMIT: usize = 2000;
/// `transition-opacity duration-200 ease-out`.
const FADE: Duration = Duration::from_millis(200);

enum Entry {
    Loading,
    Ready {
        image: Arc<RenderImage>,
        /// When it arrived, for the fade; `None` when it was already on
        /// hand the first time it was drawn (no fade, like a cached `<img>`).
        arrived: Option<Instant>,
        last_used: u64,
    },
    Failed,
}

pub struct RemoteImages {
    fetch: Option<Arc<dyn ImageFetch>>,
    disk: Option<Arc<PathBuf>>,
    limit: usize,
    entries: HashMap<SharedString, Entry>,
    /// White copies of loaded images, for [`RemoteImage::silhouette`].
    silhouettes: HashMap<SharedString, Arc<RenderImage>>,
    clock: u64,
}

impl Global for RemoteImages {}

impl Default for RemoteImages {
    fn default() -> Self {
        Self {
            fetch: None,
            disk: None,
            limit: MEMORY_LIMIT,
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

    /// Installs the store as the global the image elements use.
    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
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
pub fn image_state(source: &SharedString, window: &mut Window, cx: &mut App) -> ImageState {
    let images = store(cx);
    images.clock += 1;
    let now = images.clock;
    match images.entries.get_mut(source) {
        Some(Entry::Ready {
            image,
            arrived,
            last_used,
        }) => {
            *last_used = now;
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
        Some(Entry::Failed) => ImageState::Failed,
        None => {
            images.entries.insert(source.clone(), Entry::Loading);
            start_load(source.clone(), cx);
            ImageState::Loading
        }
    }
}

fn start_load(source: SharedString, cx: &mut App) {
    let images = cx.global::<RemoteImages>();
    let remote = source.starts_with("http://") || source.starts_with("https://");
    let fetch = images.fetch.clone();
    let disk = images.disk.clone();
    let task = cx.background_spawn({
        let source = source.clone();
        async move {
            let bytes = if remote {
                let cached = disk.as_ref().map(|dir| dir.join(cache_name(&source)));
                match cached.as_ref().and_then(|path| std::fs::read(path).ok()) {
                    Some(bytes) => {
                        // Touch it, so pruning keeps recently used files.
                        if let Some(path) = &cached {
                            let _ = std::fs::File::options()
                                .append(true)
                                .open(path)
                                .and_then(|f| f.set_modified(std::time::SystemTime::now()));
                        }
                        bytes
                    }
                    None => {
                        let fetch = fetch.ok_or("no image fetcher for http(s) images")?;
                        let bytes = fetch.fetch(&source).await?;
                        if let Some(path) = &cached {
                            let _ = std::fs::write(path, &bytes);
                        }
                        bytes
                    }
                }
            } else {
                read_local(&source)?
            };
            decode(&bytes)
        }
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let images = cx.global_mut::<RemoteImages>();
            images.clock += 1;
            let entry = match result {
                Ok(image) => Entry::Ready {
                    image: Arc::new(image),
                    arrived: Some(Instant::now()),
                    last_used: images.clock,
                },
                Err(_) => Entry::Failed,
            };
            images.entries.insert(source, entry);
            evict(cx);
            cx.refresh_windows();
        })
    })
    .detach();
}

/// Drops the least recently drawn images past the memory limit.
fn evict(cx: &mut App) {
    let images = cx.global_mut::<RemoteImages>();
    let ready: Vec<(u64, SharedString)> = images
        .entries
        .iter()
        .filter_map(|(key, entry)| match entry {
            Entry::Ready { last_used, .. } => Some((*last_used, key.clone())),
            _ => None,
        })
        .collect();
    if ready.len() <= images.limit {
        return;
    }
    let mut ready = ready;
    ready.sort();
    let excess = ready.len() - images.limit;
    let mut dropped = Vec::with_capacity(excess);
    for (_, key) in ready.into_iter().take(excess) {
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
fn decode_animation(bytes: &[u8]) -> Option<RenderImage> {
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
            let mut buffer = frame.into_buffer();
            for pixel in buffer.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            Frame::from_parts(buffer, left, top, delay)
        })
        .collect();
    Some(RenderImage::new(frames))
}

/// Decodes to GPUI's BGRA frames: every frame of an animation (drawn
/// playing by an `img` with an id, see [`AnimatedImage`]), else one.
fn decode(bytes: &[u8]) -> Result<RenderImage, String> {
    if let Some(animation) = decode_animation(bytes) {
        return Ok(animation);
    }
    let reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut rgba = reader.decode().map_err(|e| e.to_string())?.into_rgba8();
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
                pixel[0] = 255;
                pixel[1] = 255;
                pixel[2] = 255;
            }
            let buffer =
                image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)?;
            Some(Frame::new(buffer))
        })
        .collect::<Option<_>>()?;
    Some(RenderImage::new(frames))
}

/// The white copy of `source`'s loaded `image`, made once.
fn silhouette_of(
    source: &SharedString,
    image: &Arc<RenderImage>,
    cx: &mut App,
) -> Arc<RenderImage> {
    let images = store(cx);
    if let Some(white) = images.silhouettes.get(source) {
        return white.clone();
    }
    match whiten(image) {
        Some(white) => {
            let white = Arc::new(white);
            images.silhouettes.insert(source.clone(), white.clone());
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
}

impl RemoteImage {
    pub fn new(source: impl Into<SharedString>) -> Self {
        Self {
            source: source.into(),
            fallback: None,
            radius: 0.,
            silhouette: false,
        }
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
        match image_state(&self.source, window, cx) {
            ImageState::Ready(image, opacity) => img(ImageSource::Render(if self.silhouette {
                silhouette_of(&self.source, &image, cx)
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
}

impl AnimatedImage {
    pub fn new(id: impl Into<gpui::ElementId>, source: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            fit: ObjectFit::Cover,
        }
    }
    pub fn fit(mut self, fit: ObjectFit) -> Self {
        self.fit = fit;
        self
    }
}

impl RenderOnce for AnimatedImage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.source.is_empty() {
            return div().into_any_element();
        }
        match image_state(&self.source, window, cx) {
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
    match image_state(source, window, cx) {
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

/// Sources that failed, to retry them (e.g. after signing in).
pub fn retry_failed(cx: &mut App) {
    let images = store(cx);
    let failed: HashSet<SharedString> = images
        .entries
        .iter()
        .filter(|(_, e)| matches!(e, Entry::Failed))
        .map(|(k, _)| k.clone())
        .collect();
    for key in failed {
        images.entries.remove(&key);
    }
    cx.refresh_windows();
}

/// The memory image for `source` without starting a load.
pub fn is_loaded(source: &str, cx: &App) -> bool {
    cx.try_global::<RemoteImages>()
        .is_some_and(|images| matches!(images.entries.get(source), Some(Entry::Ready { .. })))
}

/// Whether `source` failed to load, without starting a load.
pub fn is_failed(source: &str, cx: &App) -> bool {
    cx.try_global::<RemoteImages>()
        .is_some_and(|images| matches!(images.entries.get(source), Some(Entry::Failed)))
}

#[cfg(test)]
mod tests {
    use super::*;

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
