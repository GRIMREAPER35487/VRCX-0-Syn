//! Wallpaper pixels: the CSS `filter` a wallpaper hook sets
//! (`--vrcx-0-wallpaper-filter`, `--vrcx-0-main-content-wallpaper-filter`,
//! `.vrcx-0-app-root::before { filter: ... }` in `globals.css`) and the
//! `backdrop-filter` a theme puts on a surface, both applied to the decoded
//! image on the CPU.
//!
//! GPUI has no filters, so the image is processed once per (image, filter)
//! on the background executor and the processed copy is drawn instead. The
//! copies are cached ([`Processed`], a small LRU) and freed on the GPU when
//! they fall out of it.
//!
//! Supported filter functions (CSS Filter Effects 1, sRGB): `blur`,
//! `brightness`, `contrast`, `grayscale`, `hue-rotate`, `invert`,
//! `opacity` (folded into the layer's opacity), `saturate`, `sepia`.
//! `drop-shadow` and `url()` filters have no meaning for a full-bleed
//! image and are reported as unsupported.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use gpui::{App, Global, ObjectFit, RenderImage, SharedString, Window};
use image::Frame;
use vrcx_0_native_kit::images::{decode_step, image_state_hinted, ImageState};

use super::css::{eval_fraction, eval_length, eval_quantity, split_args, Unit};

// ------------------------------------------------------------ Filter model

/// One function of a CSS `filter` list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterOp {
    /// Gaussian deviation in CSS pixels.
    Blur(f32),
    Brightness(f32),
    Contrast(f32),
    Grayscale(f32),
    /// Degrees.
    HueRotate(f32),
    Invert(f32),
    Opacity(f32),
    Saturate(f32),
    Sepia(f32),
}

/// A parsed CSS `filter` / `backdrop-filter` list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilterSpec {
    pub ops: Vec<FilterOp>,
}

/// What [`FilterSpec::parse`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedFilter {
    pub spec: FilterSpec,
    /// Functions it could not apply (`drop-shadow(...)`, `url(...)`,
    /// malformed arguments).
    pub unsupported: Vec<String>,
}

impl FilterSpec {
    /// A filter list: `none`, or whitespace separated functions
    /// (`saturate(1.08) contrast(0.96)`). `vars` resolves `var()` and
    /// `calc()` inside the arguments.
    pub fn parse(value: &str, vars: &HashMap<String, String>) -> ParsedFilter {
        let mut out = ParsedFilter::default();
        let value = value.trim();
        if value.is_empty() || value.eq_ignore_ascii_case("none") {
            return out;
        }
        for item in split_args(value, char::is_whitespace) {
            match parse_function(item, vars) {
                Some(op) => out.spec.ops.push(op),
                None => out.unsupported.push(item.to_string()),
            }
        }
        out
    }

    /// Nothing to draw differently.
    pub fn is_identity(&self) -> bool {
        self.pixel_ops().next().is_none()
    }

    /// The product of every `opacity()` (it applies to the layer, not the
    /// pixels).
    pub fn opacity(&self) -> f32 {
        self.ops
            .iter()
            .filter_map(|op| match op {
                FilterOp::Opacity(a) => Some(a.clamp(0., 1.)),
                _ => None,
            })
            .product()
    }

    fn pixel_ops(&self) -> impl Iterator<Item = &FilterOp> {
        self.ops.iter().filter(|op| match op {
            FilterOp::Opacity(_) => false,
            FilterOp::Blur(sigma) => *sigma > 0.,
            _ => true,
        })
    }

    /// This list followed by `more` (`backdrop-filter` over the wallpaper's
    /// own filter).
    pub fn then(&self, more: &FilterSpec) -> FilterSpec {
        FilterSpec {
            ops: self.ops.iter().chain(more.ops.iter()).copied().collect(),
        }
    }

    /// Whether any function blurs (the result then depends on the size the
    /// image is drawn at).
    pub fn blurs(&self) -> bool {
        self.pixel_ops().any(|op| matches!(op, FilterOp::Blur(_)))
    }

    /// A stable cache key of the pixel-changing part.
    pub fn key(&self) -> String {
        self.pixel_ops()
            .map(|op| format!("{op:?}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// `name(args)` as one op.
fn parse_function(item: &str, vars: &HashMap<String, String>) -> Option<FilterOp> {
    let open = item.find('(')?;
    let inner = item.strip_suffix(')')?.get(open + 1..)?;
    let name = item[..open].trim().to_ascii_lowercase();
    // The amount: a number or a percentage; omitted means 1 (`blur` 0).
    let amount = |default: f32| -> Option<f32> {
        if inner.trim().is_empty() {
            return Some(default);
        }
        eval_fraction(inner, vars)
    };
    match name.as_str() {
        "blur" => {
            if inner.trim().is_empty() {
                return Some(FilterOp::Blur(0.));
            }
            eval_length(inner, vars, None).map(|v| FilterOp::Blur(v.max(0.)))
        }
        "brightness" => amount(1.).map(|a| FilterOp::Brightness(a.max(0.))),
        "contrast" => amount(1.).map(|a| FilterOp::Contrast(a.max(0.))),
        "grayscale" => amount(1.).map(|a| FilterOp::Grayscale(a.clamp(0., 1.))),
        "invert" => amount(1.).map(|a| FilterOp::Invert(a.clamp(0., 1.))),
        "opacity" => amount(1.).map(|a| FilterOp::Opacity(a.clamp(0., 1.))),
        "saturate" => amount(1.).map(|a| FilterOp::Saturate(a.max(0.))),
        "sepia" => amount(1.).map(|a| FilterOp::Sepia(a.clamp(0., 1.))),
        "hue-rotate" => {
            if inner.trim().is_empty() {
                return Some(FilterOp::HueRotate(0.));
            }
            // Angles come back in degrees; a bare `0` is allowed.
            let q = eval_quantity(inner, vars, None)?;
            (q.unit == Unit::Num).then_some(FilterOp::HueRotate(q.v))
        }
        _ => None,
    }
}

// ------------------------------------------------------------ Fit

/// `--vrcx-0-wallpaper-size` as the image fit.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    /// `100% 100%`.
    Fill,
    /// `auto`: the image's own size, centred.
    Auto,
}

impl Fit {
    /// `cover`, `contain`, `100% 100%` / `100%` and `auto`; `None` for sizes
    /// that have no equivalent (`50vw`, `300px 200px`).
    pub fn parse(value: &str) -> Option<Fit> {
        let value = value.trim().to_ascii_lowercase();
        match value.as_str() {
            "cover" => Some(Fit::Cover),
            "contain" => Some(Fit::Contain),
            "auto" | "auto auto" => Some(Fit::Auto),
            "100% 100%" | "100%" => Some(Fit::Fill),
            _ => None,
        }
    }

    pub fn object_fit(self) -> ObjectFit {
        match self {
            Fit::Cover => ObjectFit::Cover,
            Fit::Contain => ObjectFit::Contain,
            Fit::Fill => ObjectFit::Fill,
            Fit::Auto => ObjectFit::None,
        }
    }

    /// CSS pixels per image pixel when `image` is drawn into `view`.
    fn scale(self, image: (f32, f32), view: (f32, f32)) -> f32 {
        let (sx, sy) = (view.0 / image.0.max(1.), view.1 / image.1.max(1.));
        match self {
            Fit::Cover => sx.max(sy),
            Fit::Contain => sx.min(sy),
            Fit::Fill => (sx + sy) / 2.,
            Fit::Auto => 1.,
        }
    }
}

/// `--vrcx-0-wallpaper-position` values that mean the centre, the only
/// position an image fit can express.
pub fn position_is_centered(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "center" | "center center" | "50% 50%" | "50%"
    )
}

/// `--vrcx-0-wallpaper-repeat` values that draw the image once.
pub fn repeat_is_none(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("no-repeat")
}

// ------------------------------------------------------------ Pixels

fn clamp01(v: f32) -> f32 {
    v.clamp(0., 1.)
}

/// The colour part of every function, in order, on `px` (BGRA bytes).
fn color_pass(px: &mut [u8], ops: &[FilterOp]) {
    if ops.is_empty() {
        return;
    }
    for pixel in px.as_chunks_mut::<4>().0 {
        let (mut b, mut g, mut r) = (
            pixel[0] as f32 / 255.,
            pixel[1] as f32 / 255.,
            pixel[2] as f32 / 255.,
        );
        for op in ops {
            match *op {
                FilterOp::Brightness(a) => {
                    r = clamp01(r * a);
                    g = clamp01(g * a);
                    b = clamp01(b * a);
                }
                FilterOp::Contrast(a) => {
                    let off = -0.5 * a + 0.5;
                    r = clamp01(r * a + off);
                    g = clamp01(g * a + off);
                    b = clamp01(b * a + off);
                }
                FilterOp::Invert(a) => {
                    let f = |c: f32| a + c * (1. - 2. * a);
                    r = clamp01(f(r));
                    g = clamp01(f(g));
                    b = clamp01(f(b));
                }
                FilterOp::Grayscale(a) => {
                    let k = 1. - a.clamp(0., 1.);
                    (r, g, b) = matrix(
                        [
                            [
                                0.2126 + 0.7874 * k,
                                0.7152 - 0.7152 * k,
                                0.0722 - 0.0722 * k,
                            ],
                            [
                                0.2126 - 0.2126 * k,
                                0.7152 + 0.2848 * k,
                                0.0722 - 0.0722 * k,
                            ],
                            [
                                0.2126 - 0.2126 * k,
                                0.7152 - 0.7152 * k,
                                0.0722 + 0.9278 * k,
                            ],
                        ],
                        (r, g, b),
                    );
                }
                FilterOp::Sepia(a) => {
                    let k = 1. - a.clamp(0., 1.);
                    (r, g, b) = matrix(
                        [
                            [0.393 + 0.607 * k, 0.769 - 0.769 * k, 0.189 - 0.189 * k],
                            [0.349 - 0.349 * k, 0.686 + 0.314 * k, 0.168 - 0.168 * k],
                            [0.272 - 0.272 * k, 0.534 - 0.534 * k, 0.131 + 0.869 * k],
                        ],
                        (r, g, b),
                    );
                }
                FilterOp::Saturate(s) => {
                    (r, g, b) = matrix(
                        [
                            [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
                            [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
                            [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
                        ],
                        (r, g, b),
                    );
                }
                FilterOp::HueRotate(deg) => {
                    let (sin, cos) = deg.to_radians().sin_cos();
                    (r, g, b) = matrix(
                        [
                            [
                                0.213 + cos * 0.787 - sin * 0.213,
                                0.715 - cos * 0.715 - sin * 0.715,
                                0.072 - cos * 0.072 + sin * 0.928,
                            ],
                            [
                                0.213 - cos * 0.213 + sin * 0.143,
                                0.715 + cos * 0.285 + sin * 0.140,
                                0.072 - cos * 0.072 - sin * 0.283,
                            ],
                            [
                                0.213 - cos * 0.213 - sin * 0.787,
                                0.715 - cos * 0.715 + sin * 0.715,
                                0.072 + cos * 0.928 + sin * 0.072,
                            ],
                        ],
                        (r, g, b),
                    );
                }
                FilterOp::Blur(_) | FilterOp::Opacity(_) => {}
            }
        }
        pixel[0] = (b * 255. + 0.5) as u8;
        pixel[1] = (g * 255. + 0.5) as u8;
        pixel[2] = (r * 255. + 0.5) as u8;
    }
}

/// A 3x3 colour matrix, clamped.
fn matrix(m: [[f32; 3]; 3], (r, g, b): (f32, f32, f32)) -> (f32, f32, f32) {
    (
        clamp01(m[0][0] * r + m[0][1] * g + m[0][2] * b),
        clamp01(m[1][0] * r + m[1][1] * g + m[1][2] * b),
        clamp01(m[2][0] * r + m[2][1] * g + m[2][2] * b),
    )
}

/// The three box sizes whose blurs add up to a Gaussian of `sigma` pixels.
fn gauss_boxes(sigma: f32) -> [usize; 3] {
    const N: f32 = 3.;
    let ideal = (12. * sigma * sigma / N + 1.).sqrt();
    let mut lower = ideal.floor() as i32;
    if lower % 2 == 0 {
        lower -= 1;
    }
    let lower = lower.max(1);
    let upper = lower + 2;
    let l = lower as f32;
    let m = ((12. * sigma * sigma - N * l * l - 4. * N * l - 3. * N) / (-4. * l - 4.))
        .round()
        .max(0.) as usize;
    std::array::from_fn(|i| {
        if i < m {
            lower as usize
        } else {
            upper as usize
        }
    })
}

/// One box blur of radius `r` along lines (edge pixels repeat).
/// `len` pixels a line, `count` lines, `ps` the byte step between pixels of
/// a line and `ls` between lines.
fn box_pass(src: &[u8], dst: &mut [u8], len: usize, count: usize, ps: usize, ls: usize, r: usize) {
    if len == 0 {
        return;
    }
    let div = (2 * r + 1) as u32;
    for line in 0..count {
        let base = line * ls;
        for c in 0..4 {
            let at = |i: usize| src[base + i * ps + c] as u32;
            let first = at(0);
            let mut acc = first * r as u32;
            for k in 0..=r {
                acc += at(k.min(len - 1));
            }
            for i in 0..len {
                dst[base + i * ps + c] = ((acc + div / 2) / div) as u8;
                let add = at((i + r + 1).min(len - 1));
                let sub = at(i.saturating_sub(r));
                acc = acc + add - sub;
            }
        }
    }
}

/// A Gaussian blur of `sigma` image pixels (three box blurs per axis).
fn blur(px: &mut [u8], w: usize, h: usize, sigma: f32) {
    if sigma < 0.4 || w == 0 || h == 0 {
        return;
    }
    let mut tmp = vec![0u8; px.len()];
    for size in gauss_boxes(sigma) {
        let r = (size - 1) / 2;
        if r == 0 {
            continue;
        }
        box_pass(px, &mut tmp, w, h, 4, w * 4, r);
        box_pass(&tmp, px, h, w, w * 4, 4, r);
    }
}

/// `spec` applied to BGRA pixels `w` x `h`. `css_per_px` is how many CSS
/// pixels one image pixel covers on screen (a blur of `N` CSS pixels is
/// `N / css_per_px` image pixels).
pub fn apply_filter(px: &mut [u8], w: usize, h: usize, spec: &FilterSpec, css_per_px: f32) {
    let mut run: Vec<FilterOp> = Vec::new();
    for op in spec.pixel_ops().copied() {
        match op {
            FilterOp::Blur(sigma) => {
                color_pass(px, &run);
                run.clear();
                blur(px, w, h, sigma / css_per_px.max(1e-3));
            }
            other => run.push(other),
        }
    }
    color_pass(px, &run);
}

// ------------------------------------------------------------ Cache

/// A processed copy: the image, the filter and the size it was made for.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct ProcKey {
    source: SharedString,
    step: u32,
    filter: String,
    fit: Fit,
    /// Only set for a blurring filter (the blur depends on the drawn size).
    view: Option<(u32, u32)>,
}

enum Slot {
    Pending,
    Ready(Arc<RenderImage>),
    /// Could not be processed (animation, no bytes): draw the original.
    Skip,
}

/// The processed wallpapers (a global).
#[derive(Default)]
pub struct Processed {
    slots: HashMap<ProcKey, Slot>,
    /// Ready keys, least recently used first.
    order: VecDeque<ProcKey>,
    /// When each ready copy was last asked for: one unused for
    /// [`vrcx_0_native_kit::images::IDLE_KEEP`] (an old window size, a theme
    /// left behind) is dropped.
    used: HashMap<ProcKey, std::time::Instant>,
}

impl Global for Processed {}

/// Runs [`drop_stale`] every 15 s, so copies go even once no wallpaper is
/// drawn at all (a theme without one). Call once at startup.
pub fn start_trim(cx: &mut App) {
    cx.spawn(async move |cx| loop {
        cx.background_executor()
            .timer(std::time::Duration::from_secs(15))
            .await;
        // An idle window on screen is not redrawn, so the copy it shows
        // looks unused: keep it until the window is in use again.
        if !vrcx_0_native_kit::idle::holding_frame() {
            cx.update(drop_stale);
        }
    })
    .detach();
}

/// Drops the processed copies nobody asked for in
/// [`vrcx_0_native_kit::images::IDLE_KEEP`].
fn drop_stale(cx: &mut App) {
    if !cx.has_global::<Processed>() {
        return;
    }
    let store = cx.global_mut::<Processed>();
    let keep = vrcx_0_native_kit::images::IDLE_KEEP;
    let stale: Vec<ProcKey> = store
        .used
        .iter()
        .filter(|(_, at)| at.elapsed() >= keep)
        .map(|(key, _)| key.clone())
        .collect();
    if stale.is_empty() {
        return;
    }
    let mut dropped = Vec::new();
    for key in stale {
        store.used.remove(&key);
        store.order.retain(|k| *k != key);
        if let Some(Slot::Ready(image)) = store.slots.remove(&key) {
            dropped.push(image);
        }
    }
    for image in dropped {
        cx.drop_image(image, None);
    }
}

/// Ready copies kept (a window-sized BGRA image is 4-16 MB).
const KEEP: usize = 6;

/// The wallpaper `source` with `spec` applied, ready to draw, and the
/// opacity its arrival fade has reached. `None` while the source is
/// loading or the filter is being applied (the layer draws nothing yet,
/// like the web's transparent layer before the image arrives). `view` is
/// the CSS size the image is drawn into.
pub fn wallpaper_pixels(
    source: &SharedString,
    hint: f32,
    spec: &FilterSpec,
    fit: Fit,
    view: (f32, f32),
    window: &mut Window,
    cx: &mut App,
) -> Option<(Arc<RenderImage>, f32)> {
    let ImageState::Ready(base, fade) = image_state_hinted(source, Some(hint), window, cx) else {
        return None;
    };
    if spec.is_identity() || base.frame_count() != 1 {
        return Some((base, fade));
    }
    if !cx.has_global::<Processed>() {
        cx.set_global(Processed::default());
    }
    let key = ProcKey {
        source: source.clone(),
        step: decode_step(hint, window.scale_factor()),
        filter: spec.key(),
        fit,
        view: spec
            .blurs()
            .then(|| ((view.0 / 32.).round() as u32, (view.1 / 32.).round() as u32)),
    };
    drop_stale(cx);
    let store = cx.global_mut::<Processed>();
    match store.slots.get(&key) {
        Some(Slot::Ready(image)) => {
            let image = image.clone();
            store.used.insert(key.clone(), std::time::Instant::now());
            let touched = store
                .order
                .iter()
                .position(|k| *k == key)
                .and_then(|at| store.order.remove(at));
            if let Some(k) = touched {
                store.order.push_back(k);
            }
            Some((image, fade))
        }
        Some(Slot::Skip) => Some((base, fade)),
        Some(Slot::Pending) => None,
        None => {
            store.slots.insert(key.clone(), Slot::Pending);
            let size = base.size(0);
            let (w, h) = (size.width.0 as u32, size.height.0 as u32);
            let bytes = base.as_bytes(0).map(<[u8]>::to_vec);
            let spec = spec.clone();
            let css_per_px = fit.scale((w as f32, h as f32), view);
            let task = cx.background_executor().spawn(async move {
                let mut bytes = bytes?;
                apply_filter(&mut bytes, w as usize, h as usize, &spec, css_per_px);
                let buffer = image::RgbaImage::from_raw(w, h, bytes)?;
                Some(Frame::new(buffer))
            });
            cx.spawn(async move |cx| {
                let frame: Option<Frame> = task.await;
                cx.update(|cx| {
                    let store = cx.global_mut::<Processed>();
                    let mut dropped = Vec::new();
                    match frame {
                        Some(frame) => {
                            let image = Arc::new(RenderImage::new(vec![frame]));
                            store.slots.insert(key.clone(), Slot::Ready(image));
                            store.used.insert(key.clone(), std::time::Instant::now());
                            store.order.push_back(key);
                            while store.order.len() > KEEP {
                                if let Some(old) = store.order.pop_front() {
                                    store.used.remove(&old);
                                    if let Some(Slot::Ready(image)) = store.slots.remove(&old) {
                                        dropped.push(image);
                                    }
                                }
                            }
                        }
                        None => {
                            store.slots.insert(key, Slot::Skip);
                        }
                    }
                    for image in dropped {
                        cx.drop_image(image, None);
                    }
                    cx.refresh_windows();
                })
            })
            .detach();
            None
        }
    }
}

// ------------------------------------------------------------ Tests

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> HashMap<String, String> {
        HashMap::new()
    }

    #[test]
    fn parses_the_wallpaper_filter_of_the_background_image() {
        let parsed = FilterSpec::parse("saturate(1.08) contrast(0.96)", &none());
        assert!(parsed.unsupported.is_empty());
        assert_eq!(
            parsed.spec.ops,
            vec![FilterOp::Saturate(1.08), FilterOp::Contrast(0.96)]
        );
        assert!(!parsed.spec.is_identity());
        assert!(FilterSpec::parse("none", &none()).spec.is_identity());
        assert!(FilterSpec::parse("", &none()).spec.is_identity());
    }

    #[test]
    fn parses_every_function_and_unit() {
        let parsed = FilterSpec::parse(
            "blur(8px) brightness(80%) grayscale(0.5) hue-rotate(0.25turn) invert(1) opacity(50%) sepia(20%)",
            &none(),
        );
        assert!(parsed.unsupported.is_empty(), "{:?}", parsed.unsupported);
        assert_eq!(
            parsed.spec.ops,
            vec![
                FilterOp::Blur(8.),
                FilterOp::Brightness(0.8),
                FilterOp::Grayscale(0.5),
                FilterOp::HueRotate(90.),
                FilterOp::Invert(1.),
                FilterOp::Opacity(0.5),
                FilterOp::Sepia(0.2),
            ]
        );
        assert_eq!(parsed.spec.opacity(), 0.5);
        // `opacity` is not a pixel change.
        assert!(FilterSpec::parse("opacity(0.5)", &none())
            .spec
            .is_identity());
        assert!(FilterSpec::parse("blur(0px)", &none()).spec.is_identity());
        // Clamped like the spec says.
        assert_eq!(
            FilterSpec::parse("grayscale(3) brightness(-1)", &none())
                .spec
                .ops,
            vec![FilterOp::Grayscale(1.), FilterOp::Brightness(0.)]
        );
    }

    #[test]
    fn filter_arguments_take_var_and_calc() {
        let vars: HashMap<String, String> = [
            ("--b".to_string(), "4px".to_string()),
            ("--s".to_string(), "1.2".to_string()),
        ]
        .into_iter()
        .collect();
        let parsed = FilterSpec::parse("blur(calc(var(--b) * 2)) saturate(var(--s))", &vars);
        assert_eq!(
            parsed.spec.ops,
            vec![FilterOp::Blur(8.), FilterOp::Saturate(1.2)]
        );
    }

    #[test]
    fn unsupported_functions_are_reported_and_skipped() {
        let parsed = FilterSpec::parse("drop-shadow(0 0 4px red) blur(2px) url(#f)", &none());
        assert_eq!(parsed.spec.ops, vec![FilterOp::Blur(2.)]);
        assert_eq!(parsed.unsupported.len(), 2);
    }

    #[test]
    fn size_position_and_repeat_values() {
        assert_eq!(Fit::parse("cover"), Some(Fit::Cover));
        assert_eq!(Fit::parse(" Contain "), Some(Fit::Contain));
        assert_eq!(Fit::parse("100% 100%"), Some(Fit::Fill));
        assert_eq!(Fit::parse("auto"), Some(Fit::Auto));
        assert_eq!(Fit::parse("300px 200px"), None);
        assert!(position_is_centered("center"));
        assert!(position_is_centered("50% 50%"));
        assert!(!position_is_centered("top left"));
        assert!(repeat_is_none("no-repeat"));
        assert!(!repeat_is_none("repeat"));
    }

    fn bgra(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let [r, g, b] = f(x, y);
                out.extend([b, g, r, 255]);
            }
        }
        out
    }

    #[test]
    fn colour_functions_match_the_spec() {
        let one = |css: &str, rgb: [u8; 3]| {
            let mut px = bgra(1, 1, |_, _| rgb);
            let spec = FilterSpec::parse(css, &none()).spec;
            apply_filter(&mut px, 1, 1, &spec, 1.);
            [px[2], px[1], px[0]]
        };
        assert_eq!(one("brightness(0.5)", [200, 100, 50]), [100, 50, 25]);
        assert_eq!(one("invert(1)", [200, 100, 50]), [55, 155, 205]);
        assert_eq!(one("contrast(0)", [200, 100, 50]), [128, 128, 128]);
        // Full desaturation gives the luma on every channel.
        let gray = one("grayscale(1)", [255, 0, 0]);
        assert_eq!(gray[0], gray[1]);
        assert_eq!(gray[1], gray[2]);
        assert!((gray[0] as i32 - 54).abs() <= 1, "{gray:?}");
        assert_eq!(one("saturate(1)", [10, 200, 90]), [10, 200, 90]);
        assert_eq!(one("hue-rotate(0deg)", [10, 200, 90]), [10, 200, 90]);
        assert_eq!(one("sepia(0)", [10, 200, 90]), [10, 200, 90]);
        // Hue 180 of pure red lands near cyan.
        let rotated = one("hue-rotate(180deg)", [255, 0, 0]);
        assert!(rotated[0] < 60 && rotated[1] > 90, "{rotated:?}");
    }

    #[test]
    fn blur_spreads_an_edge_and_keeps_flat_areas() {
        let (w, h) = (32, 8);
        let mut px = bgra(
            w,
            h,
            |x, _| if x < 16 { [0, 0, 0] } else { [255, 255, 255] },
        );
        let flat = px.clone();
        let spec = FilterSpec::parse("blur(4px)", &none()).spec;
        apply_filter(&mut px, w, h, &spec, 1.);
        let at = |px: &[u8], x: usize| px[(3 * w + x) * 4];
        // Far from the edge nothing changes; at the edge it is mid grey.
        assert_eq!(at(&px, 0), at(&flat, 0));
        assert_eq!(at(&px, 31), at(&flat, 31));
        let (a, b) = (at(&px, 15), at(&px, 16));
        assert!(a > 20 && a < 235 && b > 20 && b < 235, "{a} {b}");
        assert!(at(&px, 12) < at(&px, 20));
        // A blur given in CSS pixels shrinks with the image: 4 CSS px at
        // 4 css-px-per-image-px is one image pixel.
        let mut small = bgra(
            w,
            h,
            |x, _| if x < 16 { [0, 0, 0] } else { [255, 255, 255] },
        );
        apply_filter(&mut small, w, h, &spec, 4.);
        assert!(at(&small, 12) <= at(&px, 12));
        assert!(at(&small, 14) < at(&px, 15) + 1);
    }

    #[test]
    fn gauss_boxes_have_odd_sizes_that_grow_with_sigma() {
        for sigma in [1., 2.5, 8., 24.] {
            let boxes = gauss_boxes(sigma);
            assert!(boxes.iter().all(|b| b % 2 == 1), "{boxes:?}");
        }
        assert!(gauss_boxes(24.)[0] > gauss_boxes(2.)[0]);
    }

    #[test]
    fn filter_keys_ignore_opacity_and_identity_blurs() {
        let a = FilterSpec::parse("saturate(1.1) opacity(0.5)", &none()).spec;
        let b = FilterSpec::parse("saturate(1.1)", &none()).spec;
        assert_eq!(a.key(), b.key());
        assert!(a.then(&b).key().contains("Saturate"));
        assert!(!b.blurs());
        assert!(FilterSpec::parse("blur(3px)", &none()).spec.blurs());
    }
}
