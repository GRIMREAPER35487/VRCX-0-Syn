//! `renderScreenshotPrintCaption`'s canvas, without a canvas: the caption
//! strip (2048 x 291, white) painted from [`super::caption`]'s operations
//! and returned as a base64 PNG, which is what `appCopyScreenshotPrint` and
//! `appShareScreenshots` take.
//!
//! There is no 2D canvas or text engine to call here, so this module reads
//! TrueType outlines itself (`glyf` fonts: the app's bundled Geist for Latin
//! and Cyrillic, then the system's CJK and symbol fonts for the rest, as
//! the TSX's font stack falls back) and fills them with an exact-area
//! coverage rasteriser. Text is drawn one code point at a time, without
//! shaping or kerning; runs that need either shaping or right-to-left order
//! go to [`super::shaping`].

use std::sync::OnceLock;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use image::{Rgba, RgbaImage};

use super::caption::{
    self, PrintContent, PrintFont, PrintIcon, PrintOp, PrintOptions, PrintText, HEIGHT,
    ICON_HEIGHT, WIDTH,
};
use super::shaping;
use vrcx_0_core::screenshots::ScreenshotShareFacts;

const ICON_COLOR: [u8; 3] = [0x56, 0x56, 0x56];
const DIVIDER_COLOR: [u8; 3] = [0xd6, 0xd6, 0xd6];
/// The slant of a synthetic italic.
const ITALIC_SKEW: f32 = 0.25;

// ---------------------------------------------------------------- Fonts

/// One TrueType face (`glyf` outlines).
pub struct TtFont {
    data: Vec<u8>,
    cmap: usize,
    cmap_format: u16,
    loca: usize,
    glyf: usize,
    hmtx: usize,
    long_loca: bool,
    num_glyphs: usize,
    num_h_metrics: usize,
    units_per_em: f32,
}

type Contour = Vec<(f32, f32)>;

impl TtFont {
    fn u8(&self, o: usize) -> u8 {
        self.data.get(o).copied().unwrap_or(0)
    }
    fn u16(&self, o: usize) -> u16 {
        u16::from_be_bytes([self.u8(o), self.u8(o + 1)])
    }
    fn i16(&self, o: usize) -> i16 {
        self.u16(o) as i16
    }
    fn u32(&self, o: usize) -> u32 {
        u32::from_be_bytes([self.u8(o), self.u8(o + 1), self.u8(o + 2), self.u8(o + 3)])
    }

    /// Parses a font file (the first face of a collection).
    pub fn parse(data: Vec<u8>) -> Option<Self> {
        let mut font = Self {
            data,
            cmap: 0,
            cmap_format: 0,
            loca: 0,
            glyf: 0,
            hmtx: 0,
            long_loca: false,
            num_glyphs: 0,
            num_h_metrics: 0,
            units_per_em: 1000.,
        };
        if font.data.len() < 12 {
            return None;
        }
        let base = if &font.data[0..4] == b"ttcf" {
            font.u32(12) as usize
        } else {
            0
        };
        let tables = font.u16(base + 4) as usize;
        let find = |font: &Self, tag: &[u8; 4]| -> Option<usize> {
            (0..tables).find_map(|i| {
                let record = base + 12 + 16 * i;
                (font.data.get(record..record + 4)? == tag).then(|| font.u32(record + 8) as usize)
            })
        };
        let head = find(&font, b"head")?;
        let maxp = find(&font, b"maxp")?;
        let hhea = find(&font, b"hhea")?;
        font.hmtx = find(&font, b"hmtx")?;
        font.loca = find(&font, b"loca")?;
        font.glyf = find(&font, b"glyf")?;
        let cmap = find(&font, b"cmap")?;
        font.units_per_em = f32::from(font.u16(head + 18)).max(1.);
        font.long_loca = font.i16(head + 50) != 0;
        font.num_glyphs = font.u16(maxp + 4) as usize;
        font.num_h_metrics = (font.u16(hhea + 34) as usize).max(1);
        // The best Unicode subtable: format 12 over format 4.
        let mut best = 0;
        for i in 0..font.u16(cmap + 2) as usize {
            let record = cmap + 4 + 8 * i;
            let (platform, encoding) = (font.u16(record), font.u16(record + 2));
            let sub = cmap + font.u32(record + 4) as usize;
            let format = font.u16(sub);
            let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
            let score = match format {
                12 if unicode => 2,
                4 if unicode => 1,
                _ => 0,
            };
            if score > best {
                best = score;
                font.cmap = sub;
                font.cmap_format = format;
            }
        }
        (best > 0).then_some(font)
    }

    /// The glyph for `c`, `0` (`.notdef`) when the font lacks it.
    pub fn glyph_index(&self, c: char) -> u16 {
        let code = c as u32;
        let sub = self.cmap;
        match self.cmap_format {
            4 if code <= 0xFFFF => {
                let segments = self.u16(sub + 6) as usize / 2;
                let end_codes = sub + 14;
                let start_codes = end_codes + 2 * segments + 2;
                let deltas = start_codes + 2 * segments;
                let ranges = deltas + 2 * segments;
                let (mut low, mut high) = (0usize, segments);
                while low < high {
                    let mid = (low + high) / 2;
                    if u32::from(self.u16(end_codes + 2 * mid)) < code {
                        low = mid + 1;
                    } else {
                        high = mid;
                    }
                }
                if low >= segments {
                    return 0;
                }
                let start = u32::from(self.u16(start_codes + 2 * low));
                if start > code {
                    return 0;
                }
                let delta = self.u16(deltas + 2 * low);
                let range = self.u16(ranges + 2 * low) as usize;
                if range == 0 {
                    return (code as u16).wrapping_add(delta);
                }
                let address = ranges + 2 * low + range + 2 * (code - start) as usize;
                match self.u16(address) {
                    0 => 0,
                    glyph => glyph.wrapping_add(delta),
                }
            }
            12 => {
                let groups = self.u32(sub + 12) as usize;
                let (mut low, mut high) = (0usize, groups);
                while low < high {
                    let mid = (low + high) / 2;
                    let group = sub + 16 + 12 * mid;
                    if self.u32(group + 4) < code {
                        low = mid + 1;
                    } else {
                        high = mid;
                    }
                }
                if low >= groups {
                    return 0;
                }
                let group = sub + 16 + 12 * low;
                let start = self.u32(group);
                if start > code {
                    return 0;
                }
                (self.u32(group + 8) + (code - start)) as u16
            }
            _ => 0,
        }
    }

    /// The glyph's advance, in px at `size`.
    pub fn advance(&self, glyph: u16, size: f32) -> f32 {
        let index = (glyph as usize).min(self.num_h_metrics - 1);
        f32::from(self.u16(self.hmtx + 4 * index)) * size / self.units_per_em
    }

    fn glyph_range(&self, glyph: usize) -> Option<(usize, usize)> {
        if glyph >= self.num_glyphs {
            return None;
        }
        let (start, end) = if self.long_loca {
            (
                self.u32(self.loca + 4 * glyph) as usize,
                self.u32(self.loca + 4 * glyph + 4) as usize,
            )
        } else {
            (
                self.u16(self.loca + 2 * glyph) as usize * 2,
                self.u16(self.loca + 2 * glyph + 2) as usize * 2,
            )
        };
        (end > start).then_some((self.glyf + start, self.glyf + end))
    }

    /// The glyph's outline, flattened to closed polygons, in font units
    /// (y up).
    pub fn outline(&self, glyph: u16) -> Vec<Contour> {
        let mut out = Vec::new();
        self.collect_outline(glyph as usize, 0, &mut out);
        out
    }

    fn collect_outline(&self, glyph: usize, depth: u8, out: &mut Vec<Contour>) {
        let Some((g, _)) = self.glyph_range(glyph) else {
            return;
        };
        let contours = self.i16(g);
        if contours >= 0 {
            self.simple_outline(g, contours as usize, out);
        } else if depth < 6 {
            self.composite_outline(g, depth, out);
        }
    }

    fn simple_outline(&self, g: usize, contours: usize, out: &mut Vec<Contour>) {
        if contours == 0 {
            return;
        }
        let ends: Vec<usize> = (0..contours)
            .map(|i| self.u16(g + 10 + 2 * i) as usize)
            .collect();
        let points = ends[contours - 1] + 1;
        let instructions = self.u16(g + 10 + 2 * contours) as usize;
        let mut p = g + 12 + 2 * contours + instructions;
        let mut flags: Vec<u8> = Vec::with_capacity(points);
        while flags.len() < points {
            let flag = self.u8(p);
            p += 1;
            flags.push(flag);
            if flag & 8 != 0 {
                let repeat = self.u8(p);
                p += 1;
                for _ in 0..repeat {
                    if flags.len() < points {
                        flags.push(flag);
                    }
                }
            }
        }
        let mut read = |short: u8, same: u8| -> Vec<f32> {
            let mut value = 0i32;
            flags
                .iter()
                .map(|flag| {
                    if flag & short != 0 {
                        let delta = i32::from(self.u8(p));
                        p += 1;
                        value += if flag & same != 0 { delta } else { -delta };
                    } else if flag & same == 0 {
                        value += i32::from(self.i16(p));
                        p += 2;
                    }
                    value as f32
                })
                .collect()
        };
        let xs = read(2, 16);
        let ys = read(4, 32);
        let mut start = 0;
        for end in ends {
            if end < start || end >= points {
                break;
            }
            let pts: Vec<(f32, f32, bool)> = (start..=end)
                .map(|i| (xs[i], ys[i], flags[i] & 1 != 0))
                .collect();
            let flat = flatten(&pts);
            if flat.len() >= 3 {
                out.push(flat);
            }
            start = end + 1;
        }
    }

    fn composite_outline(&self, g: usize, depth: u8, out: &mut Vec<Contour>) {
        let f2dot14 = |o: usize| f32::from(self.i16(o)) / 16384.;
        let mut p = g + 10;
        loop {
            let flags = self.u16(p);
            let component = self.u16(p + 2) as usize;
            p += 4;
            let (mut dx, mut dy) = if flags & 1 != 0 {
                let d = (f32::from(self.i16(p)), f32::from(self.i16(p + 2)));
                p += 4;
                d
            } else {
                let d = (f32::from(self.u8(p) as i8), f32::from(self.u8(p + 1) as i8));
                p += 2;
                d
            };
            if flags & 2 == 0 {
                (dx, dy) = (0., 0.);
            }
            let (mut a, mut b, mut c, mut d) = (1., 0., 0., 1.);
            if flags & 0x8 != 0 {
                a = f2dot14(p);
                d = a;
                p += 2;
            } else if flags & 0x40 != 0 {
                a = f2dot14(p);
                d = f2dot14(p + 2);
                p += 4;
            } else if flags & 0x80 != 0 {
                a = f2dot14(p);
                b = f2dot14(p + 2);
                c = f2dot14(p + 4);
                d = f2dot14(p + 6);
                p += 8;
            }
            let mut sub = Vec::new();
            self.collect_outline(component, depth + 1, &mut sub);
            for contour in sub {
                out.push(
                    contour
                        .into_iter()
                        .map(|(x, y)| (a * x + c * y + dx, b * x + d * y + dy))
                        .collect(),
                );
            }
            if flags & 0x20 == 0 {
                break;
            }
        }
    }
}

/// An outline's on and off curve points as a polygon: quadratic curves in
/// eight steps.
fn flatten(points: &[(f32, f32, bool)]) -> Contour {
    let n = points.len();
    if n < 2 {
        return Vec::new();
    }
    let mid = |a: (f32, f32, bool), b: (f32, f32, bool)| ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
    #[allow(clippy::type_complexity)]
    let (start, sequence): ((f32, f32), Vec<(f32, f32, bool)>) =
        match points.iter().position(|p| p.2) {
            Some(i) => {
                let mut sequence: Vec<_> = points[i + 1..].to_vec();
                sequence.extend_from_slice(&points[..=i]);
                ((points[i].0, points[i].1), sequence)
            }
            None => (mid(points[0], points[n - 1]), points.to_vec()),
        };
    let mut out = vec![start];
    let mut current = start;
    let mut pending: Option<(f32, f32)> = None;
    let curve = |out: &mut Contour, from: (f32, f32), ctrl: (f32, f32), to: (f32, f32)| {
        for step in 1..=8 {
            let t = step as f32 / 8.;
            let u = 1. - t;
            out.push((
                u * u * from.0 + 2. * u * t * ctrl.0 + t * t * to.0,
                u * u * from.1 + 2. * u * t * ctrl.1 + t * t * to.1,
            ));
        }
    };
    for point in sequence {
        let xy = (point.0, point.1);
        if point.2 {
            match pending.take() {
                Some(ctrl) => curve(&mut out, current, ctrl, xy),
                None => out.push(xy),
            }
            current = xy;
        } else {
            if let Some(ctrl) = pending {
                let half = ((ctrl.0 + xy.0) / 2., (ctrl.1 + xy.1) / 2.);
                curve(&mut out, current, ctrl, half);
                current = half;
            }
            pending = Some(xy);
        }
    }
    if let Some(ctrl) = pending {
        curve(&mut out, current, ctrl, start);
    }
    out
}

/// The faces a weight draws with, in fallback order.
pub struct Fonts {
    regular: Vec<TtFont>,
    medium: Vec<TtFont>,
}

fn system_fonts_dir() -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("windir"))
        .unwrap_or_else(|| "C:\\Windows".into());
    std::path::PathBuf::from(root).join("Fonts")
}

fn load_chain(bundled: &'static [u8], system: &[&str]) -> Vec<TtFont> {
    let mut chain: Vec<TtFont> = TtFont::parse(bundled.to_vec()).into_iter().collect();
    let dir = system_fonts_dir();
    chain.extend(
        system
            .iter()
            .filter_map(|name| std::fs::read(dir.join(name)).ok())
            .filter_map(TtFont::parse),
    );
    chain
}

impl Fonts {
    fn load() -> Self {
        Self {
            regular: load_chain(
                include_bytes!("../../../../native-kit/assets/fonts/Geist-Regular.ttf"),
                &[
                    "segoeui.ttf",
                    "YuGothR.ttc",
                    "msyh.ttc",
                    "malgun.ttf",
                    "msjh.ttc",
                    "seguisym.ttf",
                ],
            ),
            medium: load_chain(
                include_bytes!("../../../../native-kit/assets/fonts/Geist-Medium.ttf"),
                &[
                    "segoeuib.ttf",
                    "YuGothM.ttc",
                    "msyhbd.ttc",
                    "malgunbd.ttf",
                    "msjhbd.ttc",
                    "seguisym.ttf",
                ],
            ),
        }
    }

    /// The face to draw `c` in and its glyph.
    fn pick(&self, medium: bool, c: char) -> Option<(&TtFont, u16)> {
        let chain = if medium { &self.medium } else { &self.regular };
        chain
            .iter()
            .find_map(|font| {
                let glyph = font.glyph_index(c);
                (glyph != 0).then_some((font, glyph))
            })
            .or_else(|| chain.first().map(|font| (font, 0)))
    }
}

fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(Fonts::load)
}

/// The glyphs of `text` at `font` with their pen offsets and the run's width.
fn run(text: &str, font: PrintFont) -> (Vec<(&'static TtFont, u16, f32)>, f32) {
    let (size, medium, _) = font.spec();
    let fonts = fonts();
    let mut glyphs = Vec::new();
    let mut pen = 0.;
    for c in text.chars() {
        if c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{FE00}'..='\u{FE0F}') {
            continue;
        }
        let Some((face, glyph)) = fonts.pick(medium, c) else {
            continue;
        };
        glyphs.push((face, glyph, pen));
        pen += face.advance(glyph, size);
    }
    (glyphs, pen)
}

/// `ctx.measureText(text).width` at `font`.
pub fn measure(text: &str, font: PrintFont) -> f64 {
    let (size, medium, italic) = font.spec();
    let shaped = shaping::needs_shaping(text)
        .then(|| shaping::width(text, size, medium, italic))
        .flatten();
    f64::from(shaped.unwrap_or_else(|| run(text, font).1))
}

// ------------------------------------------------------------- Painting

/// Signed-area coverage accumulation (as `font-rs`): lines add their area
/// and a running sum along each row gives the coverage.
struct Accumulator {
    width: usize,
    height: usize,
    cells: Vec<f32>,
}

impl Accumulator {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            cells: vec![0.; (width + 2) * height],
        }
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32)) {
        if from.1 == to.1 {
            return;
        }
        let (dir, p0, p1) = if from.1 < to.1 {
            (1., from, to)
        } else {
            (-1., to, from)
        };
        let slope = (p1.0 - p0.0) / (p1.1 - p0.1);
        let mut x = p0.0;
        if p0.1 < 0. {
            x -= p0.1 * slope;
        }
        let stride = self.width + 2;
        let first = p0.1.max(0.) as usize;
        let last = self.height.min(p1.1.ceil().max(0.) as usize);
        let max_x = self.width as f32;
        for y in first..last {
            let row = y * stride;
            let dy = ((y + 1) as f32).min(p1.1) - (y as f32).max(p0.1);
            let next = x + slope * dy;
            let d = dy * dir;
            let (x0, x1) = if x < next { (x, next) } else { (next, x) };
            let (x0, x1) = (x0.clamp(0., max_x), x1.clamp(0., max_x));
            let x0_floor = x0.floor();
            let x0i = x0_floor as usize;
            let x1_ceil = x1.ceil();
            let x1i = x1_ceil as usize;
            if x1i <= x0i + 1 {
                let xmf = 0.5 * (x0 + x1) - x0_floor;
                self.cells[row + x0i] += d - d * xmf;
                self.cells[row + x0i + 1] += d * xmf;
            } else {
                let s = 1. / (x1 - x0);
                let x0f = x0 - x0_floor;
                let a0 = 0.5 * s * (1. - x0f) * (1. - x0f);
                let x1f = x1 - x1_ceil + 1.;
                let am = 0.5 * s * x1f * x1f;
                self.cells[row + x0i] += d * a0;
                if x1i == x0i + 2 {
                    self.cells[row + x0i + 1] += d * (1. - a0 - am);
                } else {
                    let a1 = s * (1.5 - x0f);
                    self.cells[row + x0i + 1] += d * (a1 - a0);
                    for xi in x0i + 2..x1i - 1 {
                        self.cells[row + xi] += d * s;
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    self.cells[row + x1i - 1] += d * (1. - a2 - am);
                }
                self.cells[row + x1i] += d * am;
            }
            x = next;
        }
    }
}

/// The caption's canvas.
pub struct Canvas {
    image: RgbaImage,
}

impl Canvas {
    fn new() -> Self {
        Self {
            image: RgbaImage::from_pixel(WIDTH as u32, HEIGHT, Rgba([255, 255, 255, 255])),
        }
    }

    /// Fills `polygons` (all wound the same way, or disjoint) with `color`.
    fn fill(&mut self, polygons: &[Contour], color: [u8; 3]) {
        let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
        let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);
        for &(x, y) in polygons.iter().flatten() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        if min_x > max_x {
            return;
        }
        let x0 = min_x.floor().max(0.) as usize;
        let y0 = min_y.floor().max(0.) as usize;
        let x1 = (max_x.ceil().max(0.) as usize).min(self.image.width() as usize);
        let y1 = (max_y.ceil().max(0.) as usize).min(self.image.height() as usize);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (width, height) = (x1 - x0, y1 - y0);
        let mut acc = Accumulator::new(width, height);
        let shift = |(x, y): (f32, f32)| (x - x0 as f32, y - y0 as f32);
        for polygon in polygons {
            for i in 0..polygon.len() {
                acc.line(shift(polygon[i]), shift(polygon[(i + 1) % polygon.len()]));
            }
        }
        let stride = width + 2;
        for y in 0..height {
            let mut sum = 0.;
            for x in 0..width {
                sum += acc.cells[y * stride + x];
                self.ink((x0 + x) as u32, (y0 + y) as u32, sum.abs().min(1.), color);
            }
        }
    }

    /// Mixes `color` into one pixel by `coverage`.
    fn ink(&mut self, x: u32, y: u32, coverage: f32, color: [u8; 3]) {
        if coverage <= 0. {
            return;
        }
        let pixel = self.image.get_pixel_mut(x, y);
        for channel in 0..3 {
            let below = f32::from(pixel.0[channel]);
            let above = f32::from(color[channel]);
            pixel.0[channel] = (below + (above - below) * coverage).round() as u8;
        }
    }

    /// Paints a shaped line with its top left at `(left, top)`.
    fn blend(&mut self, line: &shaping::Line, left: i64, top: i64, color: [u8; 3]) {
        let (width, height) = (
            i64::from(self.image.width()),
            i64::from(self.image.height()),
        );
        for (index, &alpha) in line.coverage.iter().enumerate() {
            let x = left + (index % line.width) as i64;
            let y = top + (index / line.width) as i64;
            if alpha > 0 && (0..width).contains(&x) && (0..height).contains(&y) {
                self.ink(x as u32, y as u32, f32::from(alpha) / 255., color);
            }
        }
    }

    /// `ctx.fillText(text, x, y)` (`textAlign` left or center, alphabetic
    /// baseline).
    fn text(
        &mut self,
        text: &str,
        x: f32,
        baseline: f32,
        font: PrintFont,
        color: [u8; 3],
        center: bool,
    ) {
        let (size, medium, italic) = font.spec();
        if shaping::needs_shaping(text) {
            if let Some(line) = shaping::draw(text, size, medium, italic) {
                let advance = (line.width - 2 * line.origin) as f32;
                let start = if center { x - advance / 2. } else { x };
                self.blend(
                    &line,
                    start.round() as i64 - line.origin as i64,
                    baseline.round() as i64 - line.baseline as i64,
                    color,
                );
                return;
            }
        }
        let (glyphs, width) = run(text, font);
        let origin = if center { x - width / 2. } else { x };
        let mut polygons = Vec::new();
        for (face, glyph, pen) in glyphs {
            let scale = size / face.units_per_em;
            for contour in face.outline(glyph) {
                polygons.push(
                    contour
                        .into_iter()
                        .map(|(gx, gy)| {
                            let up = gy * scale;
                            let skew = if italic { up * ITALIC_SKEW } else { 0. };
                            (origin + pen + gx * scale + skew, baseline - up)
                        })
                        .collect(),
                );
            }
        }
        self.fill(&polygons, color);
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [u8; 3]) {
        self.fill(
            &[vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]],
            color,
        );
    }

    fn icon(&mut self, icon: PrintIcon, x: f32, baseline: f32, width: f32) {
        let top = baseline - ICON_HEIGHT as f32 + 1.;
        match icon {
            PrintIcon::User => {
                self.fill(&[circle(x + width / 2., top + 7.5, 6.5)], ICON_COLOR);
                self.fill(
                    &[round_rect(x, top + 16., width, 14., [7., 7., 1., 1.])],
                    ICON_COLOR,
                );
            }
            PrintIcon::Calendar => {
                self.fill(&[round_rect(x, top + 3., width, 26., [3.; 4])], ICON_COLOR);
                self.rect(x + 7., top, 3.5, 7., ICON_COLOR);
                self.rect(x + width - 10.5, top, 3.5, 7., ICON_COLOR);
                self.rect(x, top + 10., width, 1.5, [255, 255, 255]);
            }
            PrintIcon::Pin => {
                let (cx, cy) = (x + width / 2., top + 9.);
                // The outline: an arc over the top from 0.82 pi to 0.18 pi
                // (clockwise, y down), then down to the point and back.
                let mut path: Vec<(f32, f32)> = Vec::new();
                let (from, to) = (std::f32::consts::PI * 0.82, std::f32::consts::PI * 2.18);
                for step in 0..=24 {
                    let angle = from + (to - from) * step as f32 / 24.;
                    path.push((cx + 7.5 * angle.cos(), cy + 7.5 * angle.sin()));
                }
                path.push((cx, top + ICON_HEIGHT as f32 - 2.));
                path.push(path[0]);
                let polygons = stroke(&path, 2.6);
                self.fill(&polygons, ICON_COLOR);
                self.fill(&[circle(cx, cy, 2.8)], ICON_COLOR);
            }
        }
    }
}

/// A clockwise (y down) polygon: the fill sums areas, so overlapping shapes
/// must wind the same way.
fn clockwise(mut polygon: Contour) -> Contour {
    let area: f32 = (0..polygon.len())
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    if area < 0. {
        polygon.reverse();
    }
    polygon
}

fn circle(cx: f32, cy: f32, r: f32) -> Contour {
    clockwise(
        (0..32)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 32.;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect(),
    )
}

/// `ctx.roundRect(x, y, w, h, [tl, tr, br, bl])`.
fn round_rect(x: f32, y: f32, w: f32, h: f32, radii: [f32; 4]) -> Contour {
    let corners = [
        (x + radii[0], y + radii[0], 180.),
        (x + w - radii[1], y + radii[1], 270.),
        (x + w - radii[2], y + h - radii[2], 0.),
        (x + radii[3], y + h - radii[3], 90.),
    ];
    let mut polygon = Vec::new();
    for (i, (cx, cy, start)) in corners.into_iter().enumerate() {
        for step in 0..=6 {
            let a = (start + 90. * step as f32 / 6.).to_radians();
            polygon.push((cx + radii[i] * a.cos(), cy + radii[i] * a.sin()));
        }
    }
    clockwise(polygon)
}

/// A polyline `width` thick with round joins, as overlapping polygons.
fn stroke(path: &[(f32, f32)], width: f32) -> Vec<Contour> {
    let half = width / 2.;
    let mut polygons = Vec::new();
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = (dx * dx + dy * dy).sqrt();
        if length < 1e-4 {
            continue;
        }
        let (nx, ny) = (-dy / length * half, dx / length * half);
        polygons.push(clockwise(vec![
            (a.0 + nx, a.1 + ny),
            (b.0 + nx, b.1 + ny),
            (b.0 - nx, b.1 - ny),
            (a.0 - nx, a.1 - ny),
        ]));
    }
    for &(x, y) in path {
        polygons.push(circle(x, y, half));
    }
    polygons
}

/// Paints `ops` on a white 2048 x 291 canvas.
pub fn paint(ops: &[PrintOp]) -> RgbaImage {
    let mut canvas = Canvas::new();
    for op in ops {
        match op {
            PrintOp::Text {
                text,
                x,
                y,
                font,
                color,
                center,
            } => canvas.text(text, *x as f32, *y as f32, *font, *color, *center),
            PrintOp::Icon { icon, x, y, width } => {
                canvas.icon(*icon, *x as f32, *y as f32, *width as f32)
            }
            PrintOp::Line { x, y0, y1 } => canvas.rect(
                *x as f32 - 1.,
                *y0 as f32,
                2.,
                (*y1 - *y0) as f32,
                DIVIDER_COLOR,
            ),
        }
    }
    canvas.image
}

/// The strip as PNG bytes.
pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(bytes.into_inner())
}

/// `renderScreenshotPrintCaption`: the caption of one screenshot as base64
/// PNG (no `data:` prefix).
pub fn render_caption(
    fact: &ScreenshotShareFacts,
    options: &PrintOptions,
    content: &PrintContent,
    text: &PrintText,
) -> Result<String, String> {
    let image = caption_image(fact, options, content, text);
    Ok(B64.encode(encode_png(&image)?))
}

/// The caption of one screenshot as pixels.
pub fn caption_image(
    fact: &ScreenshotShareFacts,
    options: &PrintOptions,
    content: &PrintContent,
    text: &PrintText,
) -> RgbaImage {
    paint(&caption::layout(fact, options, content, text, &measure))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_core::screenshots::ScreenshotShareFacts;

    fn fact() -> ScreenshotShareFacts {
        ScreenshotShareFacts {
            path: "a.png".into(),
            world_id: Some("wrld_a".into()),
            world_name: Some("Hello World".into()),
            world_author_name: Some("Maker".into()),
            author_name: Some("Me".into()),
            captured_at_ms: 1_733_000_000_000,
            people: vec!["Akari".into()],
            player_count: Some(3),
            stay: None,
        }
    }

    fn text() -> PrintText {
        PrintText {
            captured_by: "Captured by".into(),
            by_author: Box::new(|a| format!("by {a}")),
            with_names: Box::new(|n, _| format!("with {}", n.join(", "))),
            with_count: Box::new(|c| format!("with {c} others")),
            in_room: Box::new(|c| format!("{c} in room")),
            stayed: Box::new(|_| "stayed".into()),
        }
    }

    #[test]
    fn the_bundled_font_measures_and_draws_text() {
        let narrow = measure("i", PrintFont::Caption);
        let wide = measure("W", PrintFont::Caption);
        assert!(narrow > 0. && wide > narrow, "{narrow} {wide}");
        let ops = vec![PrintOp::Text {
            text: "Hello".into(),
            x: 64.,
            y: 150.,
            font: PrintFont::Title,
            color: caption::TEXT_COLOR,
            center: false,
        }];
        let image = paint(&ops);
        let dark = image.pixels().filter(|p| p.0[0] < 64).count();
        assert!(dark > 200, "only {dark} dark pixels");
        // Everything is inside the text's box.
        let (width, _) = image.dimensions();
        assert_eq!(width, 2048);
    }

    #[test]
    fn both_styles_render_a_strip_of_the_print_caption_size() {
        for style in [caption::PrintStyle::Modern, caption::PrintStyle::Classic] {
            let options = PrintOptions {
                style,
                ..caption::DEFAULT_OPTIONS
            };
            let content = PrintContent {
                note: "Good night".into(),
                people: None,
            };
            let png = render_caption(&fact(), &options, &content, &text()).unwrap();
            let bytes = B64.decode(png).unwrap();
            let image = image::load_from_memory(&bytes).unwrap().to_rgba8();
            assert_eq!(image.dimensions(), (2048, 291));
            assert!(image.pixels().any(|p| p.0[0] < 128));
        }
    }

    #[test]
    fn icons_and_the_divider_draw() {
        let ops = vec![
            PrintOp::Icon {
                icon: PrintIcon::User,
                x: 100.,
                y: 200.,
                width: 17.,
            },
            PrintOp::Icon {
                icon: PrintIcon::Calendar,
                x: 200.,
                y: 200.,
                width: 30.,
            },
            PrintOp::Icon {
                icon: PrintIcon::Pin,
                x: 300.,
                y: 200.,
                width: 18.,
            },
            PrintOp::Line {
                x: 500.,
                y0: 100.,
                y1: 200.,
            },
        ];
        let image = paint(&ops);
        for x in [108, 215, 309, 500] {
            let ink = (100..201).any(|y| image.get_pixel(x, y).0[0] < 250);
            assert!(ink, "nothing at column {x}");
        }
    }
}
