//! A small CSS custom-property engine: enough of CSS to evaluate VRCX-0's
//! `globals.css` variables and the declarations of community themes and the
//! user's custom CSS, so a theme can repaint and reshape the native UI.
//!
//! Supported:
//!
//! * rules whose selectors are root-like (`:root`, `html`, `body`, `*`, with
//!   `.dark` / `.light` / `[data-theme=...]` / `:not(...)` of those),
//!   `@layer` blocks, `@supports` blocks and `@media` blocks
//!   ([`Cond`]: `prefers-color-scheme`, `width` / `height` in the
//!   `min-` / `max-` / range forms, `orientation`, the `prefers-*` and
//!   pointer features, `and` / `or` / `not`), re-evaluated against an
//!   [`Env`] (the mode and the window's CSS size);
//! * custom property declarations and these values: `#hex`, `rgb()`,
//!   `hsl()`, `oklch()`, `oklab()`, `color-mix()`, `var()` (with fallback),
//!   `transparent`, `black`, `white`, and lengths / numbers / angles with
//!   `calc()`, `min()`, `max()`, `clamp()` ([`eval_length`], [`eval_number`]);
//! * rules on the app's named surfaces (`.vrcx-0-titlebar`,
//!   `[data-slot='card']`, ... see [`SURFACES`]): their `background`,
//!   `color`, `border-color` and `backdrop-filter` declarations become
//!   per-surface overrides of the matching palette colour, and
//!   `background` / `color` / `font-family` on root-like selectors set the
//!   page colours and the UI font.
//!
//! Anything else is counted in the [`CssReport`] and left out.

use std::collections::HashMap;

use gpui::Hsla;

// ------------------------------------------------------------ Colours

/// A colour in OKLab with alpha: the space `color-mix` is done in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Col {
    pub l: f32,
    pub a: f32,
    pub b: f32,
    pub alpha: f32,
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0., 1.);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

impl Col {
    pub fn from_srgb(r: f32, g: f32, b: f32, alpha: f32) -> Self {
        let (r, g, b) = (srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        Self {
            l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
            alpha,
        }
    }

    pub fn from_hsla(color: Hsla) -> Self {
        let rgba = gpui::Rgba::from(color);
        Self::from_srgb(rgba.r, rgba.g, rgba.b, rgba.a)
    }

    pub fn to_hsla(self) -> Hsla {
        let l = (self.l + 0.396_337_78 * self.a + 0.215_803_76 * self.b).powi(3);
        let m = (self.l - 0.105_561_346 * self.a - 0.063_854_17 * self.b).powi(3);
        let s = (self.l - 0.089_484_18 * self.a - 1.291_485_5 * self.b).powi(3);
        gpui::Rgba {
            r: linear_to_srgb(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
            g: linear_to_srgb(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
            b: linear_to_srgb(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
            a: self.alpha.clamp(0., 1.),
        }
        .into()
    }

    fn from_oklch(l: f32, c: f32, h_deg: f32, alpha: f32) -> Self {
        let h = h_deg.to_radians();
        Self {
            l,
            a: c * h.cos(),
            b: c * h.sin(),
            alpha,
        }
    }

    fn chroma(self) -> f32 {
        (self.a * self.a + self.b * self.b).sqrt()
    }

    fn hue(self) -> f32 {
        self.b.atan2(self.a).to_degrees().rem_euclid(360.)
    }

    /// How far apart two colours look, for deciding whether a variable moved.
    pub fn distance(self, other: Col) -> f32 {
        let (dl, da, db) = (self.l - other.l, self.a - other.a, self.b - other.b);
        (dl * dl + da * da + db * db).sqrt() + (self.alpha - other.alpha).abs()
    }
}

/// The space a `color-mix` is done in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MixSpace {
    Oklab,
    Oklch,
    Srgb,
}

/// `color-mix(in <space>, a, b)` with `pa` and `pb` as weights summing to 1
/// (`alpha_scale` below 1 when the CSS percentages summed under 100%).
fn mix_colors(space: MixSpace, a: Col, pa: f32, b: Col, pb: f32, alpha_scale: f32) -> Col {
    let alpha = (a.alpha * pa + b.alpha * pb).clamp(0., 1.);
    if alpha <= 0. {
        return Col {
            l: 0.,
            a: 0.,
            b: 0.,
            alpha: 0.,
        };
    }
    // Premultiplied weights.
    let (wa, wb) = (a.alpha * pa / alpha, b.alpha * pb / alpha);
    let out_alpha = alpha * alpha_scale;
    match space {
        MixSpace::Oklab => Col {
            l: a.l * wa + b.l * wb,
            a: a.a * wa + b.a * wb,
            b: a.b * wa + b.b * wb,
            alpha: out_alpha,
        },
        MixSpace::Srgb => {
            let (x, y) = (a.to_hsla(), b.to_hsla());
            let (x, y) = (gpui::Rgba::from(x), gpui::Rgba::from(y));
            Col::from_srgb(
                x.r * wa + y.r * wb,
                x.g * wa + y.g * wb,
                x.b * wa + y.b * wb,
                out_alpha,
            )
        }
        MixSpace::Oklch => {
            const POWERLESS: f32 = 1e-4;
            let (ca, cb) = (a.chroma(), b.chroma());
            let (mut ha, mut hb) = (a.hue(), b.hue());
            // A grey has no hue: it takes the other colour's.
            if ca < POWERLESS && cb >= POWERLESS {
                ha = hb;
            } else if cb < POWERLESS && ca >= POWERLESS {
                hb = ha;
            }
            // The shorter arc.
            if hb - ha > 180. {
                ha += 360.;
            } else if ha - hb > 180. {
                hb += 360.;
            }
            let hue = ha * pa + hb * pb;
            Col::from_oklch(a.l * wa + b.l * wb, ca * wa + cb * wb, hue, out_alpha)
        }
    }
}

// ------------------------------------------------------------ Value parsing

/// Splits at top-level separators (outside parentheses and quotes),
/// dropping empty pieces.
fn split_top(s: &str, is_sep: impl Fn(char) -> bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            c if depth == 0 && is_sep(c) => {
                if i > start {
                    parts.push(&s[start..i]);
                }
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    if start < s.len() {
        parts.push(&s[start..]);
    }
    parts
        .into_iter()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect()
}

/// `name(inner)`.
fn split_func(value: &str) -> Option<(&str, &str)> {
    let value = value.trim();
    let open = value.find('(')?;
    if !value.ends_with(')') {
        return None;
    }
    let name = &value[..open];
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    Some((name, &value[open + 1..value.len() - 1]))
}

/// A number, or a percent as a fraction of `percent_of` (`none` is 0).
fn number(token: &str, percent_of: f32) -> Option<f32> {
    let token = token.trim().to_ascii_lowercase();
    if token == "none" {
        return Some(0.);
    }
    if let Some(p) = token.strip_suffix('%') {
        return p.trim().parse::<f32>().ok().map(|v| v / 100. * percent_of);
    }
    let token = token.strip_suffix("deg").unwrap_or(&token);
    token.parse::<f32>().ok()
}

fn alpha_of(token: Option<&&str>) -> Option<f32> {
    match token {
        None => Some(1.),
        Some(t) => number(t, 1.).map(|a| a.clamp(0., 1.)),
    }
}

fn parse_hex(hex: &str) -> Option<Col> {
    let digits = hex.strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let (r, g, b, a) = match digits.len() {
        3 | 4 => {
            let nibble = |shift: u32| ((value >> shift) & 0xf) * 17;
            if digits.len() == 3 {
                (nibble(8), nibble(4), nibble(0), 255)
            } else {
                (nibble(12), nibble(8), nibble(4), nibble(0))
            }
        }
        6 => ((value >> 16) & 0xff, (value >> 8) & 0xff, value & 0xff, 255),
        8 => (
            (value >> 24) & 0xff,
            (value >> 16) & 0xff,
            (value >> 8) & 0xff,
            value & 0xff,
        ),
        _ => return None,
    };
    Some(Col::from_srgb(
        r as f32 / 255.,
        g as f32 / 255.,
        b as f32 / 255.,
        a as f32 / 255.,
    ))
}

/// A CSS colour value. `vars` holds the cascaded custom properties
/// (`--name` to its raw value) that `var()` reads.
#[cfg(test)]
pub fn parse_color(value: &str, vars: &HashMap<String, String>) -> Option<Col> {
    color_at(value, vars, 0)
}

fn color_at(value: &str, vars: &HashMap<String, String>, depth: u8) -> Option<Col> {
    if depth > 24 {
        return None;
    }
    let value = value.trim();
    if value.starts_with('#') {
        return parse_hex(value);
    }
    match value.to_ascii_lowercase().as_str() {
        "transparent" => {
            return Some(Col {
                l: 0.,
                a: 0.,
                b: 0.,
                alpha: 0.,
            })
        }
        "black" => return Some(Col::from_srgb(0., 0., 0., 1.)),
        "white" => return Some(Col::from_srgb(1., 1., 1., 1.)),
        _ => {}
    }
    let (name, inner) = split_func(value)?;
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "var" => {
            let var = inner.split(',').next()?.trim();
            if let Some(raw) = vars.get(var) {
                return color_at(raw, vars, depth + 1);
            }
            let fallback = inner.split_once(',')?.1;
            return color_at(fallback, vars, depth + 1);
        }
        "color-mix" => return color_mix(inner, vars, depth),
        _ => {}
    }
    // Components may be `var()` / `calc()` numbers (`oklch(var(--l) 0.1 200)`).
    let args: Vec<String> = split_top(inner, |c| c == ',' || c == '/' || c.is_whitespace())
        .into_iter()
        .map(|arg| resolve_arg(arg, vars))
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match name.as_str() {
        "rgb" | "rgba" => {
            if args.len() < 3 {
                return None;
            }
            let channel = |t: &str| number(t, 255.).map(|v| (v / 255.).clamp(0., 1.));
            Some(Col::from_srgb(
                channel(args[0])?,
                channel(args[1])?,
                channel(args[2])?,
                alpha_of(args.get(3))?,
            ))
        }
        "hsl" | "hsla" => {
            if args.len() < 3 {
                return None;
            }
            let hsla = Hsla {
                h: number(args[0], 360.)?.rem_euclid(360.) / 360.,
                s: number(args[1], 1.)?.clamp(0., 1.),
                l: number(args[2], 1.)?.clamp(0., 1.),
                a: 1.,
            };
            let mut col = Col::from_hsla(hsla);
            col.alpha = alpha_of(args.get(3))?;
            Some(col)
        }
        "oklch" => {
            if args.len() < 3 {
                return None;
            }
            Some(Col::from_oklch(
                number(args[0], 1.)?,
                number(args[1], 0.4)?,
                number(args[2], 360.)?,
                alpha_of(args.get(3))?,
            ))
        }
        "oklab" => {
            if args.len() < 3 {
                return None;
            }
            Some(Col {
                l: number(args[0], 1.)?,
                a: number(args[1], 0.4)?,
                b: number(args[2], 0.4)?,
                alpha: alpha_of(args.get(3))?,
            })
        }
        _ => None,
    }
}

fn color_mix(inner: &str, vars: &HashMap<String, String>, depth: u8) -> Option<Col> {
    let parts = split_top(inner, |c| c == ',');
    if parts.len() != 3 {
        return None;
    }
    let mut words = parts[0].split_whitespace();
    if !words.next()?.eq_ignore_ascii_case("in") {
        return None;
    }
    let space = match words.next()?.to_ascii_lowercase().as_str() {
        "oklch" | "lch" | "hsl" | "hwb" => MixSpace::Oklch,
        "srgb" | "srgb-linear" => MixSpace::Srgb,
        _ => MixSpace::Oklab,
    };
    let operand = |part: &str| -> Option<(Col, Option<f32>)> {
        let tokens = split_top(part, char::is_whitespace);
        let mut percent = None;
        let mut color = Vec::new();
        for token in tokens {
            match token.strip_suffix('%').and_then(|p| p.parse::<f32>().ok()) {
                Some(p) => percent = Some(p),
                None => color.push(token),
            }
        }
        Some((color_at(&color.join(" "), vars, depth + 1)?, percent))
    };
    let (a, pa) = operand(parts[1])?;
    let (b, pb) = operand(parts[2])?;
    let (pa, pb) = match (pa, pb) {
        (None, None) => (50., 50.),
        (Some(x), None) => (x, 100. - x),
        (None, Some(y)) => (100. - y, y),
        (Some(x), Some(y)) => (x, y),
    };
    let sum = pa + pb;
    if sum <= 0. || pa < 0. || pb < 0. {
        return None;
    }
    let scale = if sum < 100. { sum / 100. } else { 1. };
    Some(mix_colors(space, a, pa / sum, b, pb / sum, scale))
}

/// The address in a `url(...)` value (`none` and anything else is `None`).
pub fn parse_url(value: &str) -> Option<String> {
    let (name, inner) = split_func(value)?;
    if !name.eq_ignore_ascii_case("url") {
        return None;
    }
    let inner = inner.trim();
    let unquoted = match inner.chars().next()? {
        q @ ('"' | '\'') => inner.strip_prefix(q)?.strip_suffix(q)?,
        _ => inner,
    };
    // CSS escapes: `\\`, `\"`, `\'` and the `\A ` line break.
    let mut out = String::with_capacity(unquoted.len());
    let mut chars = unquoted.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('A') | Some('a') => {
                out.push('\n');
                if chars.peek() == Some(&' ') {
                    chars.next();
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    let out = out.trim().to_string();
    (!out.is_empty()).then_some(out)
}

/// [`split_top`] on whitespace or any other separator, for the modules that
/// parse CSS lists (filter functions).
pub fn split_args(s: &str, is_sep: impl Fn(char) -> bool) -> Vec<&str> {
    split_top(s, is_sep)
}

/// `var(...)`'s arguments, `from` being the index after its `(`: the name,
/// the fallback (everything after the first top-level comma) and the index
/// after the closing `)`.
fn var_args(src: &str, from: usize) -> Option<(&str, Option<&str>, usize)> {
    let mut depth = 1i32;
    let mut comma: Option<usize> = None;
    for (i, c) in src.get(from..)?.char_indices() {
        let at = from + i;
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(match comma {
                        Some(k) => (src[from..k].trim(), Some(src[k + 1..at].trim()), at + 1),
                        None => (src[from..at].trim(), None, at + 1),
                    });
                }
            }
            ',' if depth == 1 && comma.is_none() => comma = Some(at),
            _ => {}
        }
    }
    None
}

/// `value` with every `var(--x, fallback)` replaced by what it resolves to
/// (`None` when one has no value and no fallback). For values that are kept
/// as text: font lists, filter lists.
pub fn substitute_vars(value: &str, vars: &HashMap<String, String>) -> Option<String> {
    substitute_at(value, vars, 0)
}

fn substitute_at(value: &str, vars: &HashMap<String, String>, depth: u8) -> Option<String> {
    if depth > 24 {
        return None;
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = find_var(rest) {
        out.push_str(&rest[..at]);
        let (name, fallback, end) = var_args(rest, at + 4)?;
        let text = vars.get(name).map(String::as_str).or(fallback)?;
        out.push_str(&substitute_at(text, vars, depth + 1)?);
        rest = &rest[end..];
    }
    out.push_str(rest);
    Some(out)
}

/// The index of the next `var(` that starts a function (not `somevar(`).
fn find_var(s: &str) -> Option<usize> {
    let lower = s.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("var(") {
        let at = from + i;
        let before = lower[..at].chars().next_back();
        if !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Some(at);
        }
        from = at + 4;
    }
    None
}

// ------------------------------------------------------------ Lengths, numbers, calc()

/// What a [`Qty`] measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// A bare number; angles are in degrees (`0.25turn` is 90), times in
    /// their own unit.
    Num,
    Pct,
    /// A length in CSS pixels.
    Len,
}

/// A value of `calc()` arithmetic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Qty {
    pub v: f32,
    pub unit: Unit,
}

/// The window size a viewport unit or `@media (width)` is measured against
/// until the real one is known.
pub const DEFAULT_VIEWPORT: (f32, f32) = (1280., 800.);

/// The root font size: `1rem` and `1em` are this many CSS pixels.
const ROOT_FONT_PX: f32 = 16.;

struct CalcParser<'a> {
    src: &'a str,
    pos: usize,
    vars: &'a HashMap<String, String>,
    viewport: (f32, f32),
    depth: u8,
}

fn eval_text(
    text: &str,
    vars: &HashMap<String, String>,
    viewport: (f32, f32),
    depth: u8,
) -> Option<Qty> {
    if depth > 24 {
        return None;
    }
    let mut parser = CalcParser {
        src: text,
        pos: 0,
        vars,
        viewport,
        depth,
    };
    let q = parser.expr()?;
    parser.ws();
    (parser.pos == parser.src.len()).then_some(q)
}

fn mul(a: Qty, b: Qty) -> Option<Qty> {
    match (a.unit, b.unit) {
        (Unit::Num, unit) | (unit, Unit::Num) => Some(Qty { v: a.v * b.v, unit }),
        _ => None,
    }
}

impl<'a> CalcParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// `term (('+' | '-') term)*`: operands must share a unit.
    fn expr(&mut self) -> Option<Qty> {
        let mut acc = self.term()?;
        loop {
            self.ws();
            let op = match self.peek() {
                Some(c @ (b'+' | b'-')) => c,
                _ => return Some(acc),
            };
            self.pos += 1;
            let rhs = self.term()?;
            if acc.unit != rhs.unit {
                return None;
            }
            acc.v = if op == b'+' {
                acc.v + rhs.v
            } else {
                acc.v - rhs.v
            };
        }
    }

    /// `factor (('*' | '/') factor)*`.
    fn term(&mut self) -> Option<Qty> {
        let mut acc = self.factor()?;
        loop {
            self.ws();
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    let rhs = self.factor()?;
                    acc = mul(acc, rhs)?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.factor()?;
                    if rhs.unit != Unit::Num || rhs.v == 0. {
                        return None;
                    }
                    acc.v /= rhs.v;
                }
                _ => return Some(acc),
            }
        }
    }

    fn factor(&mut self) -> Option<Qty> {
        self.ws();
        match self.peek()? {
            b'(' => {
                self.pos += 1;
                let q = self.expr()?;
                self.eat(b')').then_some(q)
            }
            b'+' => {
                self.pos += 1;
                self.factor()
            }
            b'-' => {
                self.pos += 1;
                let mut q = self.factor()?;
                q.v = -q.v;
                Some(q)
            }
            b'0'..=b'9' | b'.' => self.number(),
            c if c.is_ascii_alphabetic() => self.function(),
            _ => None,
        }
    }

    fn number(&mut self) -> Option<Qty> {
        let bytes = self.src.as_bytes();
        let start = self.pos;
        while matches!(bytes.get(self.pos), Some(b'0'..=b'9' | b'.')) {
            self.pos += 1;
        }
        // An exponent, but not the `e` of `em`.
        if matches!(bytes.get(self.pos), Some(b'e' | b'E')) {
            let mut p = self.pos + 1;
            if matches!(bytes.get(p), Some(b'+' | b'-')) {
                p += 1;
            }
            if matches!(bytes.get(p), Some(b'0'..=b'9')) {
                while matches!(bytes.get(p), Some(b'0'..=b'9')) {
                    p += 1;
                }
                self.pos = p;
            }
        }
        let v: f32 = self.src[start..self.pos].parse().ok()?;
        if bytes.get(self.pos) == Some(&b'%') {
            self.pos += 1;
            return Some(Qty { v, unit: Unit::Pct });
        }
        let unit_start = self.pos;
        while matches!(bytes.get(self.pos), Some(c) if c.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let (vw, vh) = self.viewport;
        let (mult, unit) = match self.src[unit_start..self.pos].to_ascii_lowercase().as_str() {
            "" => (1., Unit::Num),
            "px" => (1., Unit::Len),
            "rem" | "em" | "pc" => (ROOT_FONT_PX, Unit::Len),
            "ex" | "ch" => (ROOT_FONT_PX / 2., Unit::Len),
            "pt" => (4. / 3., Unit::Len),
            "in" => (96., Unit::Len),
            "cm" => (96. / 2.54, Unit::Len),
            "mm" => (96. / 25.4, Unit::Len),
            "q" => (96. / 101.6, Unit::Len),
            "vw" | "dvw" | "svw" | "lvw" => (vw / 100., Unit::Len),
            "vh" | "dvh" | "svh" | "lvh" => (vh / 100., Unit::Len),
            "vmin" => (vw.min(vh) / 100., Unit::Len),
            "vmax" => (vw.max(vh) / 100., Unit::Len),
            "deg" | "s" | "ms" => (1., Unit::Num),
            "rad" => (180. / std::f32::consts::PI, Unit::Num),
            "turn" => (360., Unit::Num),
            "grad" => (0.9, Unit::Num),
            _ => return None,
        };
        Some(Qty { v: v * mult, unit })
    }

    fn function(&mut self) -> Option<Qty> {
        let bytes = self.src.as_bytes();
        let start = self.pos;
        while matches!(bytes.get(self.pos), Some(c) if c.is_ascii_alphanumeric() || *c == b'-') {
            self.pos += 1;
        }
        let name = self.src[start..self.pos].to_ascii_lowercase();
        if bytes.get(self.pos) != Some(&b'(') {
            return match name.as_str() {
                "pi" => Some(Qty {
                    v: std::f32::consts::PI,
                    unit: Unit::Num,
                }),
                "e" => Some(Qty {
                    v: std::f32::consts::E,
                    unit: Unit::Num,
                }),
                _ => None,
            };
        }
        self.pos += 1;
        let result = match name.as_str() {
            "calc" => self.expr()?,
            "var" => return self.var(),
            "min" | "max" => {
                let mut acc = self.expr()?;
                while self.eat(b',') {
                    let next = self.expr()?;
                    if next.unit != acc.unit {
                        return None;
                    }
                    acc.v = if name == "min" {
                        acc.v.min(next.v)
                    } else {
                        acc.v.max(next.v)
                    };
                }
                acc
            }
            "clamp" => {
                let low = self.expr()?;
                if !self.eat(b',') {
                    return None;
                }
                let mid = self.expr()?;
                if !self.eat(b',') {
                    return None;
                }
                let high = self.expr()?;
                if low.unit != mid.unit || mid.unit != high.unit {
                    return None;
                }
                Qty {
                    v: mid.v.max(low.v).min(high.v.max(low.v)),
                    unit: mid.unit,
                }
            }
            _ => return None,
        };
        self.eat(b')').then_some(result)
    }

    /// After `var(`: the variable's value, or the fallback.
    fn var(&mut self) -> Option<Qty> {
        let src: &'a str = self.src;
        let (name, fallback, end) = var_args(src, self.pos)?;
        self.pos = end;
        let text = self.vars.get(name).map(String::as_str).or(fallback)?;
        eval_text(text, self.vars, self.viewport, self.depth + 1)
    }
}

/// `value` as a number with its unit: `10px`, `0.625rem`, `50%`, `0.25turn`,
/// `calc(var(--radius) - 2px)`, `var(--x, 4px)`, `min(...)`, `clamp(...)`.
/// `viewport` is the window's CSS size (`vw`, `vh`).
pub fn eval_quantity(
    value: &str,
    vars: &HashMap<String, String>,
    viewport: Option<(f32, f32)>,
) -> Option<Qty> {
    eval_text(value, vars, viewport.unwrap_or(DEFAULT_VIEWPORT), 0)
}

/// A length in CSS pixels (`0` unitless is allowed).
pub fn eval_length(
    value: &str,
    vars: &HashMap<String, String>,
    viewport: Option<(f32, f32)>,
) -> Option<f32> {
    let q = eval_quantity(value, vars, viewport)?;
    match q.unit {
        Unit::Len => Some(q.v),
        Unit::Num if q.v == 0. => Some(0.),
        _ => None,
    }
}

/// A unitless number.
#[cfg(test)]
pub fn eval_number(value: &str, vars: &HashMap<String, String>) -> Option<f32> {
    let q = eval_quantity(value, vars, None)?;
    (q.unit == Unit::Num).then_some(q.v)
}

/// A number or a percentage as a fraction (`0.5` and `50%` are both 0.5):
/// opacities, filter amounts.
pub fn eval_fraction(value: &str, vars: &HashMap<String, String>) -> Option<f32> {
    let q = eval_quantity(value, vars, None)?;
    match q.unit {
        Unit::Num => Some(q.v),
        Unit::Pct => Some(q.v / 100.),
        Unit::Len => None,
    }
}

/// A `calc()` / `var()` / `min()` / `max()` / `clamp()` colour component as
/// the plain number the colour parser reads.
fn resolve_arg(token: &str, vars: &HashMap<String, String>) -> String {
    let token = token.trim();
    let lower = token.to_ascii_lowercase();
    let computed = ["calc(", "var(", "min(", "max(", "clamp("]
        .iter()
        .any(|f| lower.starts_with(f));
    if computed {
        if let Some(q) = eval_quantity(token, vars, None) {
            return match q.unit {
                Unit::Num => format!("{}", q.v),
                Unit::Pct => format!("{}%", q.v),
                Unit::Len => format!("{}px", q.v),
            };
        }
    }
    token.to_string()
}

// ------------------------------------------------------------ Media queries

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Ge,
    Le,
    Gt,
    Lt,
    Eq,
}

impl Cmp {
    fn flipped(self) -> Cmp {
        match self {
            Cmp::Ge => Cmp::Le,
            Cmp::Le => Cmp::Ge,
            Cmp::Gt => Cmp::Lt,
            Cmp::Lt => Cmp::Gt,
            Cmp::Eq => Cmp::Eq,
        }
    }
}

/// What a stylesheet is evaluated against: the mode (`prefers-color-scheme`
/// follows the mode the app is in, so the dark palette sees `dark`), the
/// window's CSS size (`width`, `height`, `orientation`) and the reduced
/// motion preference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Env {
    pub dark: bool,
    pub viewport: Option<(f32, f32)>,
    pub reduce_motion: bool,
    /// The OS colour scheme (`prefers-color-scheme` follows it on the web,
    /// whatever mode the app is in); `None` uses `dark`.
    pub os_dark: Option<bool>,
}

impl Env {
    #[cfg(test)]
    pub fn new(dark: bool) -> Self {
        Self {
            dark,
            viewport: None,
            reduce_motion: false,
            os_dark: None,
        }
    }

    pub fn size(&self) -> (f32, f32) {
        self.viewport.unwrap_or(DEFAULT_VIEWPORT)
    }
}

/// A media condition.
#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    /// `prefers-color-scheme: dark` (`true`) or `light`.
    Scheme(bool),
    /// `width` or `height` compared with a length in CSS pixels
    /// (`min-width: 600px` is `Ge`).
    Dim {
        height: bool,
        cmp: Cmp,
        px: f32,
    },
    /// `orientation: portrait` (`true`) or `landscape`.
    Portrait(bool),
    /// `prefers-reduced-motion: reduce`.
    ReduceMotion,
    /// A feature with a fixed answer on a desktop app (`hover: hover`).
    Const(bool),
    Not(Box<Cond>),
    All(Vec<Cond>),
    Any(Vec<Cond>),
}

impl Cond {
    pub fn matches(&self, env: &Env) -> bool {
        match self {
            Cond::Scheme(dark) => env.os_dark.unwrap_or(env.dark) == *dark,
            Cond::Dim { height, cmp, px } => {
                let (w, h) = env.size();
                let v = if *height { h } else { w };
                match cmp {
                    Cmp::Ge => v >= *px,
                    Cmp::Le => v <= *px,
                    Cmp::Gt => v > *px,
                    Cmp::Lt => v < *px,
                    Cmp::Eq => (v - px).abs() < 0.5,
                }
            }
            Cond::Portrait(portrait) => {
                let (w, h) = env.size();
                (h >= w) == *portrait
            }
            Cond::ReduceMotion => env.reduce_motion,
            Cond::Const(value) => *value,
            Cond::Not(c) => !c.matches(env),
            Cond::All(list) => list.iter().all(|c| c.matches(env)),
            Cond::Any(list) => list.iter().any(|c| c.matches(env)),
        }
    }

    /// The window-size conditions inside this one (what a resize can flip).
    pub fn viewport_leaves(&self, out: &mut Vec<Cond>) {
        match self {
            Cond::Dim { .. } | Cond::Portrait(_) => {
                if !out.contains(self) {
                    out.push(self.clone());
                }
            }
            Cond::Not(c) => c.viewport_leaves(out),
            Cond::All(list) | Cond::Any(list) => {
                for c in list {
                    c.viewport_leaves(out);
                }
            }
            _ => {}
        }
    }
}

/// Which of `leaves` hold for a window of `viewport` CSS pixels.
pub fn viewport_signature(leaves: &[Cond], viewport: (f32, f32)) -> Vec<bool> {
    let env = Env {
        dark: false,
        viewport: Some(viewport),
        reduce_motion: false,
        os_dark: None,
    };
    leaves.iter().map(|c| c.matches(&env)).collect()
}

/// A `@media` prelude (after the `@media`): comma separated queries, any of
/// which may hold. Features it does not know are pushed to `unknown` and
/// make their query false.
pub fn parse_media(prelude: &str, unknown: &mut Vec<String>) -> Cond {
    let queries: Vec<Cond> = split_top(prelude, |c| c == ',')
        .into_iter()
        .map(|q| parse_media_query(q, unknown))
        .collect();
    if queries.is_empty() {
        Cond::Const(true)
    } else {
        Cond::Any(queries)
    }
}

fn parse_media_query(query: &str, unknown: &mut Vec<String>) -> Cond {
    let mut negate = false;
    let mut or = false;
    let mut items: Vec<Cond> = Vec::new();
    for (i, token) in split_top(query, char::is_whitespace)
        .into_iter()
        .enumerate()
    {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "not" if i == 0 => negate = true,
            "only" | "and" | "not" => {}
            "or" => or = true,
            "all" | "screen" => items.push(Cond::Const(true)),
            "print" | "speech" | "tty" | "tv" | "projection" | "handheld" | "braille"
            | "embossed" | "aural" => items.push(Cond::Const(false)),
            _ if token.starts_with('(') && token.ends_with(')') => {
                items.push(media_group(&token[1..token.len() - 1], unknown));
            }
            _ => {
                unknown.push(token.to_string());
                items.push(Cond::Const(false));
            }
        }
    }
    let cond = if items.is_empty() {
        Cond::Const(true)
    } else if or {
        Cond::Any(items)
    } else {
        Cond::All(items)
    };
    if negate {
        Cond::Not(Box::new(cond))
    } else {
        cond
    }
}

/// The inside of one parenthesised group: a feature, a range or a nested
/// condition.
fn media_group(inner: &str, unknown: &mut Vec<String>) -> Cond {
    let inner = inner.trim();
    let lower = inner.to_ascii_lowercase();
    if lower.starts_with('(') || lower.starts_with("not ") {
        return parse_media_query(inner, unknown);
    }
    if lower.contains(['<', '>', '=']) {
        return media_range(&lower, unknown);
    }
    match lower.split_once(':') {
        Some((name, value)) => media_feature(name.trim(), Some(value.trim()), unknown),
        None => media_feature(lower.trim(), None, unknown),
    }
}

fn media_feature(name: &str, value: Option<&str>, unknown: &mut Vec<String>) -> Cond {
    let none = HashMap::new();
    let dim = |height: bool, cmp: Cmp, v: &str| {
        eval_length(v, &none, None).map(|px| Cond::Dim { height, cmp, px })
    };
    let known = match (name, value) {
        ("prefers-color-scheme", Some("dark")) => Some(Cond::Scheme(true)),
        ("prefers-color-scheme", Some("light")) => Some(Cond::Scheme(false)),
        ("width", Some(v)) => dim(false, Cmp::Eq, v),
        ("min-width", Some(v)) => dim(false, Cmp::Ge, v),
        ("max-width", Some(v)) => dim(false, Cmp::Le, v),
        ("height", Some(v)) => dim(true, Cmp::Eq, v),
        ("min-height", Some(v)) => dim(true, Cmp::Ge, v),
        ("max-height", Some(v)) => dim(true, Cmp::Le, v),
        ("orientation", Some("portrait")) => Some(Cond::Portrait(true)),
        ("orientation", Some("landscape")) => Some(Cond::Portrait(false)),
        ("prefers-reduced-motion", Some("reduce")) => Some(Cond::ReduceMotion),
        ("prefers-reduced-motion", Some("no-preference")) => {
            Some(Cond::Not(Box::new(Cond::ReduceMotion)))
        }
        // The app draws nothing the OS asks to reduce; there is no setting.
        ("prefers-reduced-transparency" | "prefers-reduced-data", Some("reduce")) => {
            Some(Cond::Const(false))
        }
        ("prefers-reduced-transparency" | "prefers-reduced-data", Some("no-preference")) => {
            Some(Cond::Const(true))
        }
        ("prefers-contrast", Some("no-preference")) => Some(Cond::Const(true)),
        ("prefers-contrast", Some("more" | "less" | "custom")) => Some(Cond::Const(false)),
        ("forced-colors", Some("none")) | ("inverted-colors", Some("none")) => {
            Some(Cond::Const(true))
        }
        ("forced-colors", Some("active")) | ("inverted-colors", Some("inverted")) => {
            Some(Cond::Const(false))
        }
        ("hover" | "any-hover", Some("hover")) => Some(Cond::Const(true)),
        ("hover" | "any-hover", Some("none")) => Some(Cond::Const(false)),
        ("pointer" | "any-pointer", Some("fine")) => Some(Cond::Const(true)),
        ("pointer" | "any-pointer", Some("coarse" | "none")) => Some(Cond::Const(false)),
        ("color-gamut", Some("srgb"))
        | ("scripting", Some("enabled"))
        | ("update", Some("fast")) => Some(Cond::Const(true)),
        ("color-gamut", Some("p3" | "rec2020")) => Some(Cond::Const(false)),
        // It is a native window, not a browser tab or an installed web app.
        ("display-mode", Some(_)) => Some(Cond::Const(false)),
        (
            "color" | "hover" | "any-hover" | "pointer" | "any-pointer" | "width" | "height",
            None,
        ) => Some(Cond::Const(true)),
        ("monochrome" | "grid", None) => Some(Cond::Const(false)),
        _ => None,
    };
    known.unwrap_or_else(|| {
        unknown.push(match value {
            Some(v) => format!("{name}: {v}"),
            None => name.to_string(),
        });
        Cond::Const(false)
    })
}

/// `width >= 600px`, `400px <= width < 900px`, `height < 700px`.
fn media_range(inner: &str, unknown: &mut Vec<String>) -> Cond {
    let none = HashMap::new();
    let mut operands: Vec<String> = Vec::new();
    let mut ops: Vec<Cmp> = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = inner.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            c @ ('<' | '>' | '=') => {
                let mut cmp = match c {
                    '<' => Cmp::Lt,
                    '>' => Cmp::Gt,
                    _ => Cmp::Eq,
                };
                if c != '=' && chars.get(i + 1) == Some(&'=') {
                    cmp = if c == '<' { Cmp::Le } else { Cmp::Ge };
                    i += 1;
                }
                operands.push(current.trim().to_string());
                current.clear();
                ops.push(cmp);
            }
            c => current.push(c),
        }
        i += 1;
    }
    operands.push(current.trim().to_string());
    let feature = |s: &str| match s {
        "width" => Some(false),
        "height" => Some(true),
        _ => None,
    };
    let mut conds = Vec::new();
    if (1..=2).contains(&ops.len()) && operands.len() == ops.len() + 1 {
        for (k, cmp) in ops.iter().enumerate() {
            let (left, right) = (operands[k].as_str(), operands[k + 1].as_str());
            let cond = match (feature(left), feature(right)) {
                (Some(height), None) => eval_length(right, &none, None).map(|px| Cond::Dim {
                    height,
                    cmp: *cmp,
                    px,
                }),
                (None, Some(height)) => eval_length(left, &none, None).map(|px| Cond::Dim {
                    height,
                    cmp: cmp.flipped(),
                    px,
                }),
                _ => None,
            };
            match cond {
                Some(cond) => conds.push(cond),
                None => {
                    unknown.push(inner.to_string());
                    return Cond::Const(false);
                }
            }
        }
        return Cond::All(conds);
    }
    unknown.push(inner.to_string());
    Cond::Const(false)
}

// ------------------------------------------------------------ Named surfaces

/// An app surface a theme can restyle by selector: the stable class or
/// `data-slot` hooks of the web UI, and the palette colours its
/// `background`, `color` and `border-color` are.
#[derive(Debug)]
pub struct Surface {
    /// The compound selector's simple selectors, quotes removed.
    pub simples: &'static [&'static str],
    pub bg: &'static str,
    pub fg: Option<&'static str>,
    pub border: Option<&'static str>,
}

const fn surface(
    simples: &'static [&'static str],
    bg: &'static str,
    fg: Option<&'static str>,
    border: Option<&'static str>,
) -> Surface {
    Surface {
        simples,
        bg,
        fg,
        border,
    }
}

/// The selectors that map to native surfaces. Each is the `background`
/// the web draws from a `--vrcx-0-*-surface` variable (`globals.css`
/// `.vrcx-0-titlebar { background: var(--vrcx-0-titlebar-surface) }`, ...)
/// or, for `data-slot` cards and dialogs, the shadcn colour.
pub const SURFACES: &[Surface] = &[
    surface(&[".vrcx-0-app-root"], "vrcx-0-app-surface", None, None),
    surface(&[".vrcx-0-titlebar"], "vrcx-0-titlebar-surface", None, None),
    surface(
        &[".vrcx-0-sidebar-surface"],
        "vrcx-0-sidebar-surface",
        Some("sidebar-foreground"),
        Some("sidebar-border"),
    ),
    surface(
        &[".vrcx-0-sidebar-inset"],
        "vrcx-0-sidebar-inset-surface",
        None,
        None,
    ),
    surface(&[".vrcx-0-main-shell"], "vrcx-0-main-surface", None, None),
    surface(
        &[".vrcx-0-main-content"],
        "vrcx-0-main-content-surface",
        None,
        Some("vrcx-0-main-content-edge"),
    ),
    surface(
        &[".vrcx-0-side-panel"],
        "vrcx-0-side-panel-surface",
        None,
        None,
    ),
    surface(
        &[".vrcx-0-statusbar"],
        "vrcx-0-statusbar-surface",
        None,
        None,
    ),
    surface(
        &[".vrcx-0-data-table"],
        "vrcx-0-table-surface",
        None,
        Some("vrcx-0-table-border"),
    ),
    surface(
        &[".vrcx-0-table-header"],
        "vrcx-0-table-header-surface",
        Some("vrcx-0-table-header-foreground"),
        None,
    ),
    surface(
        &[".vrcx-0-toolbar-control"],
        "vrcx-0-toolbar-control-surface",
        None,
        Some("vrcx-0-toolbar-control-border"),
    ),
    surface(&["[data-slot=card]"], "card", Some("card-foreground"), None),
    surface(
        &["[data-slot=dialog-content]"],
        "popover",
        Some("popover-foreground"),
        None,
    ),
    surface(
        &["[data-slot=alert-dialog-content]"],
        "popover",
        Some("popover-foreground"),
        None,
    ),
    surface(
        &["[data-slot=popover-content]"],
        "popover",
        Some("popover-foreground"),
        None,
    ),
];

/// The prefix of the internal variable a surface rule's colour is stored
/// under (`--@surface:card`): kept apart from `--card` so that
/// `[data-slot='card'] { background: color-mix(in oklch, var(--card) 50%,
/// transparent) }` reads the cascaded `--card` instead of itself, and so
/// that colours derived from `--card` are not changed by it.
pub const SURFACE_PREFIX: &str = "--@surface:";
/// The internal variable of a surface's `backdrop-filter`.
pub const FROST_PREFIX: &str = "--@frost:";
/// The internal variable of a `font-family` on a root-like selector.
pub const FONT_VAR: &str = "--@font";

/// The simple selectors (`.class`, `[attr=value]`, `#id`) of one compound
/// selector; `None` for tags, `*`, pseudo-classes and anything else.
fn compound_simples(compound: &str) -> Option<Vec<String>> {
    let bytes = compound.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'.' | b'#' => {
                let start = i;
                i += 1;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
                {
                    i += 1;
                }
                if i == start + 1 {
                    return None;
                }
                out.push(compound[start..i].to_string());
            }
            b'[' => {
                let end = i + compound[i..].find(']')?;
                out.push(compound[i..=end].split_whitespace().collect());
                i = end + 1;
            }
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A rule on a named app surface: where it applies (root-like ancestors may
/// narrow the mode), how specific it is (always above any root-like rule: an
/// element's own declaration beats a variable it inherits) and the surface.
pub fn surface_info(selector: &str) -> Option<(bool, bool, u32, &'static Surface)> {
    let parts = split_top(selector, |c| {
        c.is_whitespace() || matches!(c, '>' | '+' | '~')
    });
    let (target, ancestors) = parts.split_last()?;
    let (mut light, mut dark, mut spec) = (true, true, 0u32);
    for ancestor in ancestors {
        let (l, d, s) = selector_info(ancestor)?;
        light &= l;
        dark &= d;
        spec += s;
    }
    let cleaned: String = target
        .chars()
        .filter(|c| *c != '\'' && *c != '"')
        .collect::<String>()
        .to_ascii_lowercase();
    let mut simples = compound_simples(&cleaned)?;
    simples.sort();
    let surface = SURFACES.iter().find(|s| {
        let mut wanted: Vec<&str> = s.simples.to_vec();
        wanted.sort_unstable();
        wanted.len() == simples.len() && wanted.iter().zip(&simples).all(|(a, b)| *a == b)
    })?;
    spec += 1000 + 100 * simples.len() as u32;
    Some((light, dark, spec, surface))
}

/// Whether a `background` value is something other than a single colour.
fn is_image_value(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("url(") || lower.contains("gradient(") || lower.contains("image-set(")
}

fn colour_value(value: &str) -> String {
    match value.trim() {
        v if v.eq_ignore_ascii_case("none") => "transparent".to_string(),
        v => v.to_string(),
    }
}

/// The internal declarations of `decls` on a named surface (`handled` gets
/// the indexes it took).
fn surface_decls(surface: &Surface, decls: &[Decl], handled: &mut Vec<usize>) -> Vec<Decl> {
    let mut out = Vec::new();
    for (i, d) in decls.iter().enumerate() {
        let palette: &str = match d.name.as_str() {
            "background" | "background-color" if !is_image_value(&d.value) => surface.bg,
            "color" => surface.fg.unwrap_or(""),
            "border-color" => surface.border.unwrap_or(""),
            "backdrop-filter" | "-webkit-backdrop-filter" => {
                // `globals.css` ends with `*, ... { backdrop-filter: none
                // !important }`: only a more specific `!important` rule
                // brings a blur back.
                if d.important {
                    out.push(Decl {
                        name: format!("{FROST_PREFIX}{}", surface.bg),
                        value: d.value.clone(),
                        important: true,
                    });
                }
                handled.push(i);
                continue;
            }
            _ => continue,
        };
        if palette.is_empty() {
            continue;
        }
        out.push(Decl {
            name: format!("{SURFACE_PREFIX}{palette}"),
            value: colour_value(&d.value),
            important: d.important,
        });
        handled.push(i);
    }
    out
}

/// The declarations of a root-like rule that are not custom properties but
/// still mean something: the page colours and the UI font.
fn root_decl(d: &Decl) -> Option<Decl> {
    let (name, value) = match d.name.as_str() {
        "background" | "background-color" if !is_image_value(&d.value) => (
            format!("{SURFACE_PREFIX}background"),
            colour_value(&d.value),
        ),
        "color" => (format!("{SURFACE_PREFIX}foreground"), d.value.clone()),
        "font-family" => (FONT_VAR.to_string(), d.value.clone()),
        _ => return None,
    };
    Some(Decl {
        name,
        value,
        important: d.important,
    })
}

// ------------------------------------------------------------ Rules

/// One declaration of a rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Decl {
    pub name: String,
    pub value: String,
    pub important: bool,
}

/// A rule of root-like selectors (or of a named surface, whose declarations
/// are the internal `--@...` variables): which modes it covers, its
/// specificity (ids, classes, types as `100 * classes + types`), the media
/// conditions around it and what it sets.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub light: bool,
    pub dark: bool,
    pub spec: u32,
    /// Every one must hold (`@media` blocks nest).
    pub media: Vec<Cond>,
    pub decls: Vec<Decl>,
    /// Inside an `@layer` block: unlayered rules beat it whatever their
    /// specificity (and its `!important` beats theirs).
    pub layered: bool,
}

impl Rule {
    pub fn new(light: bool, dark: bool, spec: u32, decls: Vec<Decl>) -> Self {
        Self {
            light,
            dark,
            spec,
            media: Vec::new(),
            decls,
            layered: false,
        }
    }

    /// Whether the rule is in force in `env`.
    pub fn applies(&self, env: &Env) -> bool {
        (if env.dark { self.dark } else { self.light }) && self.media.iter().all(|c| c.matches(env))
    }
}

/// What a stylesheet had that could not be mapped.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CssReport {
    /// Selectors (or at-rules) that do not match the document root or a
    /// named surface.
    pub ignored_selectors: Vec<String>,
    /// Declarations that are not custom properties and are not mapped
    /// (`margin`, `border`, ...).
    pub ignored_properties: usize,
    /// Custom properties that are not palette colours (set aside by the
    /// caller after evaluation).
    pub ignored_vars: Vec<String>,
}

impl CssReport {
    fn ignore_selector(&mut self, selector: &str) {
        let selector: String = selector.split_whitespace().collect::<Vec<_>>().join(" ");
        if !selector.is_empty()
            && self.ignored_selectors.len() < 50
            && !self.ignored_selectors.contains(&selector)
        {
            self.ignored_selectors.push(selector);
        }
    }

    /// Notes a variable (or a mapped property) whose value cannot be used.
    pub fn ignore_var(&mut self, note: String) {
        if self.ignored_vars.len() < 50 && !self.ignored_vars.contains(&note) {
            self.ignored_vars.push(note);
        }
    }

    pub fn merge(&mut self, other: CssReport) {
        for selector in other.ignored_selectors {
            self.ignore_selector(&selector);
        }
        self.ignored_properties += other.ignored_properties;
        for var in other.ignored_vars {
            if !self.ignored_vars.contains(&var) {
                self.ignored_vars.push(var);
            }
        }
    }
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// The index of the `}` that closes the block whose body starts at `from`.
fn block_end(css: &str, from: usize) -> Option<usize> {
    let mut depth = 1;
    let mut quote: Option<char> = None;
    for (i, c) in css[from..].char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(from + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Where a selector applies and how specific it is: `None` when it is not
/// about the document root. Each `.dark`-like part narrows the mode.
pub fn selector_info(selector: &str) -> Option<(bool, bool, u32)> {
    let s: String = selector
        .trim()
        .chars()
        .filter(|c| *c != '\'' && *c != '"')
        .collect();
    if s.is_empty() || s.contains(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~')) {
        return None;
    }
    let s = s.to_ascii_lowercase();
    let mut rest = s;
    let (mut light, mut dark, mut spec) = (true, true, 0u32);
    const MODE_TOKENS: [(&str, bool, bool); 8] = [
        (":not(.dark)", true, false),
        (":not([data-theme=dark])", true, false),
        (":not(.light)", false, true),
        (":not([data-theme=light])", false, true),
        ("[data-theme=dark]", false, true),
        ("[data-theme=light]", true, false),
        (".dark", false, true),
        (".light", true, false),
    ];
    for (token, l, d) in MODE_TOKENS {
        if rest.contains(token) {
            rest = rest.replacen(token, "", 1);
            light &= l;
            dark &= d;
            spec += 100;
        }
    }
    let mut r = rest.as_str();
    while !r.is_empty() {
        if let Some(x) = r.strip_prefix(":root") {
            spec += 100;
            r = x;
        } else if let Some(x) = r.strip_prefix("html") {
            spec += 1;
            r = x;
        } else if let Some(x) = r.strip_prefix("body") {
            spec += 1;
            r = x;
        } else {
            let x = r.strip_prefix('*')?;
            r = x;
        }
    }
    Some((light, dark, spec))
}

/// Every declaration of a block, in order (custom properties and standard
/// ones; nested blocks are reported and dropped).
fn parse_decls(body: &str, report: &mut CssReport) -> Vec<Decl> {
    let mut decls = Vec::new();
    let mut pieces = Vec::new();
    // Split at top-level `;`, keeping nested blocks inside one piece.
    let (mut depth, mut start) = (0i32, 0usize);
    let mut quote: Option<char> = None;
    for (i, c) in body.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth -= 1,
            ';' if depth == 0 => {
                pieces.push(&body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    pieces.push(&body[start..]);
    for piece in pieces {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        if piece.contains('{') {
            // CSS nesting is not followed.
            report.ignore_selector(piece.split('{').next().unwrap_or(piece));
            continue;
        }
        let Some((name, value)) = piece.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let name = if name.starts_with("--") {
            name.to_string()
        } else {
            name.to_ascii_lowercase()
        };
        let mut value = value.trim().to_string();
        let mut important = false;
        let lowered = value.to_ascii_lowercase();
        if let Some(at) = lowered.rfind("!important") {
            if lowered[at..].trim_end() == "!important" {
                value.truncate(at);
                important = true;
            }
        }
        decls.push(Decl {
            name,
            value: value.trim().to_string(),
            important,
        });
    }
    decls
}

fn parse_into(css: &str, media: &[Cond], rules: &mut Vec<Rule>, report: &mut CssReport) {
    let mut at = 0usize;
    while at < css.len() {
        let Some(open) = css[at..].find('{').map(|i| at + i) else {
            break;
        };
        // A prelude may follow statements such as `@import ...;`.
        let mut prelude = &css[at..open];
        if let Some(semi) = prelude.rfind(';') {
            prelude = &prelude[semi + 1..];
        }
        let prelude = prelude.trim();
        let Some(close) = block_end(css, open + 1) else {
            break;
        };
        let body = &css[open + 1..close];
        at = close + 1;
        if let Some(at_rule) = prelude.strip_prefix('@') {
            let keyword_end = at_rule
                .find(|c: char| c.is_whitespace() || c == '(')
                .unwrap_or(at_rule.len());
            let (keyword, rest) = (&at_rule[..keyword_end], at_rule[keyword_end..].trim_start());
            match keyword.to_ascii_lowercase().as_str() {
                "layer" => {
                    let first = rules.len();
                    parse_into(body, media, rules, report);
                    for rule in &mut rules[first..] {
                        rule.layered = true;
                    }
                }
                "media" => {
                    let mut unknown = Vec::new();
                    let cond = parse_media(rest, &mut unknown);
                    for feature in unknown {
                        report.ignore_selector(&format!("@media ({feature})"));
                    }
                    let mut inner = media.to_vec();
                    inner.push(cond);
                    parse_into(body, &inner, rules, report);
                }
                // The engine understands every function it is asked to
                // evaluate, so a (non-negated) `@supports` block holds.
                "supports" if !rest.to_ascii_lowercase().starts_with("not") => {
                    parse_into(body, media, rules, report);
                }
                _ => report.ignore_selector(prelude),
            }
            continue;
        }
        let decls = parse_decls(body, report);
        let mut handled: Vec<usize> = Vec::new();
        for selector in split_top(prelude, |c| c == ',') {
            if let Some((light, dark, spec)) = selector_info(selector) {
                let mut out = Vec::new();
                for (i, d) in decls.iter().enumerate() {
                    if d.name.starts_with("--") {
                        out.push(d.clone());
                    } else if let Some(mapped) = root_decl(d) {
                        out.push(mapped);
                        handled.push(i);
                    }
                }
                let mut rule = Rule::new(light, dark, spec, out);
                rule.media = media.to_vec();
                rules.push(rule);
            } else if let Some((light, dark, spec, surface)) = surface_info(selector) {
                let out = surface_decls(surface, &decls, &mut handled);
                let mut rule = Rule::new(light, dark, spec, out);
                rule.media = media.to_vec();
                rules.push(rule);
            } else {
                report.ignore_selector(selector);
            }
        }
        report.ignored_properties += decls
            .iter()
            .enumerate()
            .filter(|(i, d)| !d.name.starts_with("--") && !handled.contains(i))
            .count();
    }
}

/// The rules of a stylesheet that apply to the root or to a named surface,
/// and what had to be left out.
pub fn parse_rules(css: &str) -> (Vec<Rule>, CssReport) {
    let mut rules = Vec::new();
    let mut report = CssReport::default();
    parse_into(&strip_comments(css), &[], &mut rules, &mut report);
    (rules, report)
}

/// The custom properties in force in `env`: later declarations win over
/// earlier ones of the same specificity, and `!important` over all.
pub fn cascade_in(rules: &[Rule], env: &Env) -> HashMap<String, String> {
    // Cascade order: importance, then layers (normal declarations: unlayered
    // over layered; `!important` ones: layered over unlayered), then
    // specificity, then source order.
    let mut decls: Vec<(bool, bool, u32, usize, &Decl)> = Vec::new();
    for rule in rules {
        if !rule.applies(env) {
            continue;
        }
        for decl in &rule.decls {
            let layer_wins = rule.layered == decl.important;
            decls.push((decl.important, layer_wins, rule.spec, decls.len(), decl));
        }
    }
    decls.sort_by_key(|(important, layer, spec, order, _)| (*important, *layer, *spec, *order));
    decls
        .into_iter()
        .map(|(_, _, _, _, decl)| (decl.name.clone(), decl.value.clone()))
        .collect()
}

/// [`cascade_in`] for the light or dark mode at the default window size.
#[cfg(test)]
pub fn cascade(rules: &[Rule], dark: bool) -> HashMap<String, String> {
    cascade_in(rules, &Env::new(dark))
}

/// The colour of `--name` in a cascade, or of the named surface's own rule
/// when one set it.
pub fn eval_var(vars: &HashMap<String, String>, name: &str) -> Option<Col> {
    if let Some(raw) = vars.get(&format!("{SURFACE_PREFIX}{name}")) {
        if let Some(col) = color_at(raw, vars, 0) {
            return Some(col);
        }
    }
    color_at(vars.get(&format!("--{name}"))?, vars, 0)
}

/// Whether a surface rule set `name` to something that is not a colour.
pub fn surface_unsupported(vars: &HashMap<String, String>, name: &str) -> bool {
    vars.get(&format!("{SURFACE_PREFIX}{name}"))
        .is_some_and(|raw| color_at(raw, vars, 0).is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn rgb(col: Col) -> (u8, u8, u8, u8) {
        let c = gpui::Rgba::from(col.to_hsla());
        let byte = |v: f32| (v * 255.).round() as u8;
        (byte(c.r), byte(c.g), byte(c.b), byte(c.a))
    }

    #[test]
    fn parses_the_colour_syntaxes() {
        let none = HashMap::new();
        assert_eq!(
            rgb(parse_color("#155dfc", &none).unwrap()),
            (21, 93, 252, 255)
        );
        assert_eq!(
            rgb(parse_color("#fff", &none).unwrap()),
            (255, 255, 255, 255)
        );
        assert_eq!(
            rgb(parse_color("#ff000080", &none).unwrap()),
            (255, 0, 0, 128)
        );
        assert_eq!(
            rgb(parse_color("rgb(10, 20, 30)", &none).unwrap()),
            (10, 20, 30, 255)
        );
        assert_eq!(
            rgb(parse_color("rgb(0 0 0 / 50%)", &none).unwrap()),
            (0, 0, 0, 128)
        );
        assert_eq!(
            rgb(parse_color("hsl(0 100% 50%)", &none).unwrap()),
            (255, 0, 0, 255)
        );
        assert_eq!(
            rgb(parse_color("oklch(1 0 0)", &none).unwrap()),
            (255, 255, 255, 255)
        );
        // Tailwind's neutral-950 is oklch(0.145 0 0) = #0a0a0a.
        assert_eq!(
            rgb(parse_color("oklch(0.145 0 0)", &none).unwrap()),
            (10, 10, 10, 255)
        );
        assert_eq!(parse_color("transparent", &none).unwrap().alpha, 0.);
        assert!(parse_color("not a colour", &none).is_none());
        assert!(parse_color("12px", &none).is_none());
    }

    #[test]
    fn var_resolves_with_fallback_and_chains() {
        let v = vars(&[("--a", "var(--b)"), ("--b", "#000000")]);
        assert_eq!(rgb(parse_color("var(--a)", &v).unwrap()), (0, 0, 0, 255));
        assert_eq!(
            rgb(parse_color("var(--missing, #ffffff)", &v).unwrap()),
            (255, 255, 255, 255)
        );
        assert!(parse_color("var(--missing)", &v).is_none());
        // A cycle ends instead of looping.
        let cyc = vars(&[("--x", "var(--y)"), ("--y", "var(--x)")]);
        assert!(parse_color("var(--x)", &cyc).is_none());
    }

    #[test]
    fn color_mix_with_transparent_keeps_the_colour_and_scales_alpha() {
        let v = vars(&[("--fg", "#ffffff")]);
        let mixed = parse_color("color-mix(in oklch, var(--fg) 10%, transparent)", &v).unwrap();
        assert!((mixed.alpha - 0.1).abs() < 1e-4);
        assert_eq!(rgb(Col { alpha: 1., ..mixed }), (255, 255, 255, 255));
    }

    #[test]
    fn color_mix_of_greys_is_between_them() {
        let none = HashMap::new();
        let mixed = parse_color("color-mix(in oklch, #ffffff 50%, #000000)", &none).unwrap();
        assert!(mixed.l > 0.45 && mixed.l < 0.55, "{}", mixed.l);
        // No percentages mix evenly; one percentage implies the other.
        let a = parse_color("color-mix(in oklab, #ffffff, #000000)", &none).unwrap();
        let b = parse_color("color-mix(in oklab, #ffffff 50%, #000000 50%)", &none).unwrap();
        let c = parse_color("color-mix(in oklab, #ffffff 50%, #000000)", &none).unwrap();
        assert!(a.distance(b) < 1e-5 && a.distance(c) < 1e-5);
    }

    #[test]
    fn oklch_mix_takes_the_hue_of_the_coloured_side() {
        let none = HashMap::new();
        let mixed = parse_color("color-mix(in oklch, #888888 50%, #ff0000)", &none).unwrap();
        let red = parse_color("#ff0000", &none).unwrap();
        // A grey end does not drag the hue.
        assert!((mixed.hue() - red.hue()).abs() < 1.);
    }

    #[test]
    fn url_values() {
        assert_eq!(parse_url("url(\"a.png\")").as_deref(), Some("a.png"));
        assert_eq!(parse_url("url( 'a b.png' )").as_deref(), Some("a b.png"));
        assert_eq!(
            parse_url("url(\"C:\\\\Users\\\\x.png\")").as_deref(),
            Some("C:\\Users\\x.png")
        );
        assert_eq!(
            parse_url("url(https://x/y.jpg)").as_deref(),
            Some("https://x/y.jpg")
        );
        assert_eq!(parse_url("none"), None);
    }

    #[test]
    fn selectors_map_to_modes_and_specificity() {
        assert_eq!(selector_info(":root"), Some((true, true, 100)));
        assert_eq!(selector_info("html"), Some((true, true, 1)));
        assert_eq!(selector_info(".dark"), Some((false, true, 100)));
        assert_eq!(selector_info(":root.dark"), Some((false, true, 200)));
        assert_eq!(selector_info("html.dark"), Some((false, true, 101)));
        assert_eq!(selector_info(":root:not(.dark)"), Some((true, false, 200)));
        assert_eq!(
            selector_info(":root[data-theme='light']"),
            Some((true, false, 200))
        );
        assert_eq!(selector_info(".sidebar"), None);
        assert_eq!(selector_info(".dark .card"), None);
        assert_eq!(selector_info("[data-slot='card']"), None);
    }

    #[test]
    fn unlayered_rules_beat_layered_ones_whatever_their_specificity() {
        let (rules, _) = parse_rules(
            "@layer base { body { --a: #111111; } } * { --a: #222222; }              @layer base { :root { --b: #333333 !important; } } :root { --b: #444444 !important; }",
        );
        let vars = cascade(&rules, true);
        assert_eq!(vars["--a"], "#222222");
        assert_eq!(vars["--b"], "#333333");
    }

    #[test]
    fn parses_rules_comments_layers_and_reports_the_rest() {
        let css = r#"
            /* a comment { with a brace */
            @import url("x.css");
            :root { --a: #111111; margin: 0; }
            .dark, :root.dark { --a: #222222 !important; --b: #333333 }
            .card { --c: #444444; }
            @media (prefers-color-scheme: dark) { :root { --a: #999999; } }
            @layer theme { :root { --d: #555555; } }
        "#;
        let (rules, report) = parse_rules(css);
        assert_eq!(rules.len(), 5);
        assert_eq!(report.ignored_properties, 1);
        assert!(report.ignored_selectors.contains(&".card".to_string()));
        // A media block that can be evaluated is not an unsupported one.
        assert!(!report
            .ignored_selectors
            .iter()
            .any(|s| s.starts_with("@media")));
        let light = cascade(&rules, false);
        assert_eq!(light["--a"], "#111111");
        assert_eq!(light["--d"], "#555555");
        assert!(!light.contains_key("--b"));
        let dark = cascade(&rules, true);
        assert_eq!(dark["--a"], "#222222");
        assert_eq!(dark["--b"], "#333333");
    }

    // ---- calc(), lengths, numbers

    fn len(value: &str, pairs: &[(&str, &str)]) -> Option<f32> {
        eval_length(value, &vars(pairs), None)
    }

    #[test]
    fn calc_does_arithmetic_with_units_and_precedence() {
        assert_eq!(len("10px", &[]), Some(10.));
        assert_eq!(len("0.625rem", &[]), Some(10.));
        assert_eq!(len("calc(1rem + 4px)", &[]), Some(20.));
        assert_eq!(len("calc(2px + 3px * 2)", &[]), Some(8.));
        assert_eq!(len("calc((2px + 3px) * 2)", &[]), Some(10.));
        assert_eq!(len("calc(10px / 4)", &[]), Some(2.5));
        assert_eq!(len("calc(2 * 3px)", &[]), Some(6.));
        assert_eq!(len("calc(-1 * 4px)", &[]), Some(-4.));
        assert_eq!(len("calc(100px - -4px)", &[]), Some(104.));
        assert_eq!(len("0", &[]), Some(0.));
        assert_eq!(len("1.5e1px", &[]), Some(15.));
        // Different kinds do not mix; no division by zero or by a length.
        assert_eq!(len("calc(1px + 2)", &[]), None);
        assert_eq!(len("calc(1px + 50%)", &[]), None);
        assert_eq!(len("calc(4px / 0)", &[]), None);
        assert_eq!(len("calc(4px / 2px)", &[]), None);
        assert_eq!(len("calc(4px * 2px)", &[]), None);
        assert_eq!(len("calc(1px", &[]), None);
        assert_eq!(len("10px garbage", &[]), None);
        assert_eq!(len("5", &[]), None);
    }

    #[test]
    fn calc_reads_variables_nested_and_with_fallbacks() {
        let v = [
            ("--radius", "0.625rem"),
            ("--gap", "calc(var(--radius) * 2)"),
        ];
        // Tailwind's `--radius-md` and `--radius-2xl`.
        assert_eq!(len("calc(var(--radius) - 2px)", &v), Some(8.));
        assert!((len("calc(var(--radius) * 1.8)", &v).unwrap() - 18.).abs() < 1e-3);
        assert_eq!(len("var(--gap)", &v), Some(20.));
        assert_eq!(len("calc(var(--gap) + var(--radius))", &v), Some(30.));
        assert_eq!(len("calc(var(--missing, 3px) + 1px)", &v), Some(4.));
        assert_eq!(len("var(--missing)", &v), None);
        let cyc = [("--a", "var(--b)"), ("--b", "var(--a)")];
        assert_eq!(len("var(--a)", &cyc), None);
    }

    #[test]
    fn calc_functions_units_and_angles() {
        assert_eq!(len("min(10px, 2rem, 50px)", &[]), Some(10.));
        assert_eq!(len("max(10px, 2rem)", &[]), Some(32.));
        assert_eq!(len("clamp(8px, 1px, 20px)", &[]), Some(8.));
        assert_eq!(len("clamp(8px, 100px, 20px)", &[]), Some(20.));
        assert_eq!(len("clamp(8px, 12px, 20px)", &[]), Some(12.));
        assert_eq!(len("1pt", &[]), Some(4. / 3.));
        assert_eq!(
            eval_length("calc(10vw + 1px)", &HashMap::new(), Some((800., 600.))),
            Some(81.)
        );
        assert_eq!(eval_number("0.25turn", &HashMap::new()), Some(90.));
        assert_eq!(eval_number("calc(1 + 2 * 3)", &HashMap::new()), Some(7.));
        assert_eq!(
            eval_number("calc(pi * 2)", &HashMap::new()),
            Some(std::f32::consts::TAU)
        );
        assert_eq!(eval_fraction("50%", &HashMap::new()), Some(0.5));
        assert_eq!(
            eval_fraction("calc(0.25 + 0.25)", &HashMap::new()),
            Some(0.5)
        );
        assert_eq!(eval_fraction("4px", &HashMap::new()), None);
    }

    #[test]
    fn calc_inside_colour_components() {
        let v = vars(&[("--l", "0.5"), ("--a", "40%")]);
        let a = parse_color("oklch(calc(var(--l) + 0.25) 0 0)", &v).unwrap();
        let b = parse_color("oklch(0.75 0 0)", &v).unwrap();
        assert!(a.distance(b) < 1e-5);
        let c = parse_color("rgb(0 0 0 / var(--a))", &v).unwrap();
        assert!((c.alpha - 0.4).abs() < 1e-4);
        let d = parse_color("hsl(calc(60 * 2) 100% 50%)", &v).unwrap();
        assert_eq!(rgb(d), (0, 255, 0, 255));
    }

    #[test]
    fn substitutes_var_in_text_values() {
        let v = vars(&[("--f", "'Inter', sans-serif"), ("--b", "blur(4px)")]);
        assert_eq!(
            substitute_vars("var(--f), system-ui", &v).as_deref(),
            Some("'Inter', sans-serif, system-ui")
        );
        assert_eq!(
            substitute_vars("var(--nope, monospace)", &v).as_deref(),
            Some("monospace")
        );
        assert_eq!(
            substitute_vars("var(--b) saturate(1.1)", &v).as_deref(),
            Some("blur(4px) saturate(1.1)")
        );
        assert_eq!(substitute_vars("var(--nope)", &v), None);
        assert_eq!(substitute_vars("plain", &v).as_deref(), Some("plain"));
    }

    // ---- @media

    fn media(prelude: &str) -> Cond {
        let mut unknown = Vec::new();
        let cond = parse_media(prelude, &mut unknown);
        assert!(unknown.is_empty(), "{unknown:?}");
        cond
    }

    fn env(dark: bool, w: f32, h: f32) -> Env {
        Env {
            dark,
            viewport: Some((w, h)),
            reduce_motion: false,
            os_dark: None,
        }
    }

    #[test]
    fn media_prefers_color_scheme_follows_the_mode() {
        let dark = media("(prefers-color-scheme: dark)");
        assert!(dark.matches(&env(true, 1000., 700.)));
        assert!(!dark.matches(&env(false, 1000., 700.)));
        let light = media("(prefers-color-scheme: light)");
        assert!(light.matches(&env(false, 1000., 700.)));
        assert!(media("not (prefers-color-scheme: dark)").matches(&env(false, 1., 1.)));
    }

    #[test]
    fn media_width_and_height_queries() {
        let q = media("(min-width: 600px) and (max-width: 900px)");
        assert!(q.matches(&env(true, 600., 500.)));
        assert!(q.matches(&env(true, 900., 500.)));
        assert!(!q.matches(&env(true, 599., 500.)));
        assert!(!q.matches(&env(true, 901., 500.)));
        let range = media("(400px <= width < 800px)");
        assert!(range.matches(&env(true, 400., 1.)));
        assert!(!range.matches(&env(true, 800., 1.)));
        assert!(media("(width >= 40em)").matches(&env(true, 640., 1.)));
        assert!(!media("(width >= 40em)").matches(&env(true, 639., 1.)));
        assert!(media("(600px < height)").matches(&env(true, 1., 601.)));
        assert!(media("(max-height: 700px)").matches(&env(true, 1., 700.)));
        assert!(media("(orientation: portrait)").matches(&env(true, 500., 800.)));
        assert!(media("(orientation: landscape)").matches(&env(true, 800., 500.)));
        // Comma separated queries are alternatives; `or` inside a group too.
        let either = media("(max-width: 500px), (min-width: 1500px)");
        assert!(either.matches(&env(true, 400., 1.)));
        assert!(either.matches(&env(true, 1600., 1.)));
        assert!(!either.matches(&env(true, 1000., 1.)));
        assert!(media("screen and (min-width: 1px)").matches(&env(true, 5., 1.)));
        assert!(!media("print").matches(&env(true, 5., 1.)));
        assert!(media("not print").matches(&env(true, 5., 1.)));
        assert!(media("((max-width: 100px) or (min-width: 900px))").matches(&env(true, 950., 1.)));
    }

    #[test]
    fn media_fixed_features_and_unknown_ones() {
        assert!(media("(hover: hover)").matches(&env(true, 1., 1.)));
        assert!(media("(pointer: fine)").matches(&env(true, 1., 1.)));
        assert!(!media("(pointer: coarse)").matches(&env(true, 1., 1.)));
        assert!(media("(prefers-reduced-motion: no-preference)").matches(&env(true, 1., 1.)));
        let mut reduced = env(true, 1., 1.);
        reduced.reduce_motion = true;
        assert!(media("(prefers-reduced-motion: reduce)").matches(&reduced));
        assert!(!media("(prefers-reduced-transparency: reduce)").matches(&reduced));
        let mut unknown = Vec::new();
        let cond = parse_media("(some-future-feature: yes)", &mut unknown);
        assert!(!cond.matches(&env(true, 1., 1.)));
        assert_eq!(unknown, vec!["some-future-feature: yes".to_string()]);
    }

    #[test]
    fn media_blocks_apply_per_environment() {
        let css = r#"
            :root { --a: #111111; --b: #111111; }
            @media (prefers-color-scheme: dark) { :root { --a: #222222; } }
            @media (max-width: 800px) {
                :root { --b: #333333; }
                @media (min-width: 500px) { :root { --c: #444444; } }
            }
            @supports (color: oklch(0 0 0)) { :root { --d: #555555; } }
            @keyframes spin { from { --e: #666666 } }
        "#;
        let (rules, report) = parse_rules(css);
        let get = |dark, w| cascade_in(&rules, &env(dark, w, 600.));
        assert_eq!(get(false, 1000.)["--a"], "#111111");
        assert_eq!(get(true, 1000.)["--a"], "#222222");
        assert_eq!(get(true, 1000.)["--b"], "#111111");
        assert_eq!(get(true, 700.)["--b"], "#333333");
        assert!(!get(true, 400.).contains_key("--c"));
        assert_eq!(get(true, 700.)["--c"], "#444444");
        assert_eq!(get(true, 700.)["--d"], "#555555");
        // Only the block that is not CSS at all is reported.
        assert_eq!(
            report.ignored_selectors,
            vec!["@keyframes spin".to_string()]
        );
    }

    #[test]
    fn viewport_signature_tracks_what_a_resize_flips() {
        let (rules, _) = parse_rules(
            "@media (max-width: 800px) { :root { --a: #111111 } } @media (prefers-color-scheme: dark) { :root { --b: #222222 } }",
        );
        let mut leaves = Vec::new();
        for rule in &rules {
            for cond in &rule.media {
                cond.viewport_leaves(&mut leaves);
            }
        }
        // Only the width condition depends on the window.
        assert_eq!(leaves.len(), 1);
        assert_eq!(viewport_signature(&leaves, (700., 500.)), vec![true]);
        assert_eq!(viewport_signature(&leaves, (900., 500.)), vec![false]);
    }

    // ---- named surfaces

    #[test]
    fn surface_selectors_are_recognised() {
        let info = |s: &str| surface_info(s).map(|(l, d, spec, surface)| (l, d, spec, surface.bg));
        assert_eq!(
            info(".vrcx-0-titlebar"),
            Some((true, true, 1100, "vrcx-0-titlebar-surface"))
        );
        assert_eq!(info("[data-slot='card']"), Some((true, true, 1100, "card")));
        assert_eq!(
            info(".dark .vrcx-0-sidebar-surface"),
            Some((false, true, 1200, "vrcx-0-sidebar-surface"))
        );
        assert_eq!(
            info("html.dark body .vrcx-0-statusbar"),
            Some((false, true, 1202, "vrcx-0-statusbar-surface"))
        );
        assert_eq!(
            info("[data-slot=dialog-content]").map(|i| i.3),
            Some("popover")
        );
        // Unknown classes, tags, pseudo-classes, non-root ancestors.
        assert_eq!(info(".sidebar"), None);
        assert_eq!(info("div.vrcx-0-titlebar"), None);
        assert_eq!(info(".vrcx-0-titlebar:hover"), None);
        assert_eq!(info(".card .vrcx-0-titlebar"), None);
        assert_eq!(info(".vrcx-0-titlebar.extra"), None);
    }

    #[test]
    fn surface_rules_override_one_palette_colour_and_may_read_it() {
        let css = r#"
            :root { --card: #112233; --derived: var(--card); }
            [data-slot='card'] {
                background: color-mix(in oklch, var(--card) 50%, transparent);
                color: #ffffff;
                margin: 4px;
            }
            .vrcx-0-titlebar { background: none; }
            .vrcx-0-main-content { background: url(x.png); }
        "#;
        let (rules, report) = parse_rules(css);
        // `margin` and the image background are not mapped.
        assert_eq!(report.ignored_properties, 2);
        let vars = cascade(&rules, true);
        // The card colour reads the cascaded `--card`, not itself.
        let card = eval_var(&vars, "card").unwrap();
        assert!((card.alpha - 0.5).abs() < 1e-4);
        let (r, g, b, _) = rgb(Col { alpha: 1., ..card });
        assert!(r.abs_diff(0x11) <= 1 && g.abs_diff(0x22) <= 1 && b.abs_diff(0x33) <= 1);
        // What derives from `--card` keeps the plain colour.
        assert_eq!(
            rgb(eval_var(&vars, "derived").unwrap()),
            (0x11, 0x22, 0x33, 255)
        );
        assert_eq!(
            rgb(eval_var(&vars, "card-foreground").unwrap()),
            (255, 255, 255, 255)
        );
        assert_eq!(
            eval_var(&vars, "vrcx-0-titlebar-surface").unwrap().alpha,
            0.
        );
        assert!(!surface_unsupported(&vars, "card"));
    }

    #[test]
    fn a_surface_rule_beats_a_root_variable_whatever_the_order() {
        let (rules, _) = parse_rules(
            ".vrcx-0-titlebar { background: #111111 } :root { --vrcx-0-titlebar-surface: #222222 }",
        );
        let vars = cascade(&rules, false);
        assert_eq!(
            rgb(eval_var(&vars, "vrcx-0-titlebar-surface").unwrap()),
            (0x11, 0x11, 0x11, 255)
        );
        // `:root` of the other mode only: no surface in light.
        let (rules, _) = parse_rules(".dark .vrcx-0-titlebar { background: #111111 }");
        assert!(!cascade(&rules, false).contains_key("--@surface:vrcx-0-titlebar-surface"));
        assert!(cascade(&rules, true).contains_key("--@surface:vrcx-0-titlebar-surface"));
    }

    #[test]
    fn unparseable_surface_colours_are_flagged() {
        let (rules, _) = parse_rules("[data-slot='card'] { background: not-a-colour }");
        let vars = cascade(&rules, true);
        assert!(surface_unsupported(&vars, "card"));
        // The plain variable is what is evaluated then.
        assert!(eval_var(&vars, "card").is_none());
    }

    #[test]
    fn backdrop_filter_needs_important_like_the_global_reset() {
        let (rules, report) = parse_rules(
            ".vrcx-0-sidebar-surface { backdrop-filter: blur(8px) } .vrcx-0-statusbar { backdrop-filter: blur(12px) !important }",
        );
        let vars = cascade(&rules, true);
        assert!(!vars.contains_key("--@frost:vrcx-0-sidebar-surface"));
        assert_eq!(vars["--@frost:vrcx-0-statusbar-surface"], "blur(12px)");
        assert_eq!(report.ignored_properties, 0);
    }

    #[test]
    fn root_rules_set_page_colours_and_the_font() {
        let (rules, report) = parse_rules(
            "body { background: #101010; color: #eeeeee; font-family: 'Inter', sans-serif } html { background-image: url(a.png) }",
        );
        assert_eq!(report.ignored_properties, 1);
        let vars = cascade(&rules, true);
        assert_eq!(
            rgb(eval_var(&vars, "background").unwrap()),
            (0x10, 0x10, 0x10, 255)
        );
        assert_eq!(
            rgb(eval_var(&vars, "foreground").unwrap()),
            (0xee, 0xee, 0xee, 255)
        );
        assert_eq!(vars[FONT_VAR], "'Inter', sans-serif");
    }

    #[test]
    fn cascade_orders_by_specificity_then_source() {
        // `.dark` and `:root` tie on specificity, so the later one wins.
        let (rules, _) = parse_rules(".dark { --a: #111111 } :root { --a: #222222 }");
        assert_eq!(cascade(&rules, true)["--a"], "#222222");
        // `:root.dark` beats a later `:root`.
        let (rules, _) = parse_rules(":root.dark { --a: #111111 } :root { --a: #222222 }");
        assert_eq!(cascade(&rules, true)["--a"], "#111111");
        assert_eq!(cascade(&rules, false)["--a"], "#222222");
    }

    #[test]
    fn important_beats_specificity() {
        let (rules, _) =
            parse_rules(":root { --a: #111111 !important } :root.dark { --a: #222222 }");
        assert_eq!(cascade(&rules, true)["--a"], "#111111");
    }

    #[test]
    fn eval_var_follows_references() {
        let (rules, _) = parse_rules(":root { --background: #ffffff; --card: var(--background); }");
        let vars = cascade(&rules, false);
        assert_eq!(rgb(eval_var(&vars, "card").unwrap()), (255, 255, 255, 255));
        assert!(eval_var(&vars, "nothing").is_none());
    }
}
