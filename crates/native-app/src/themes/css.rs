//! A small CSS custom-property engine: enough of CSS to evaluate VRCX-0's
//! `globals.css` colour variables and the `--var: value` declarations of
//! community themes and the user's custom CSS, so a theme can repaint the
//! native palette.
//!
//! Supported: rules whose selectors are root-like (`:root`, `html`, `body`,
//! `*`, with `.dark` / `.light` / `[data-theme=...]` / `:not(...)` of those),
//! `@layer` blocks, custom property declarations, and these values: `#hex`,
//! `rgb()`, `hsl()`, `oklch()`, `oklab()`, `color-mix()`, `var()` (with
//! fallback), `transparent`, `black`, `white`. Anything else is counted in
//! the [`CssReport`] and left out.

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
    let args = split_top(inner, |c| c == ',' || c == '/' || c.is_whitespace());
    match name.to_ascii_lowercase().as_str() {
        "var" => {
            let var = inner.split(',').next()?.trim();
            if let Some(raw) = vars.get(var) {
                return color_at(raw, vars, depth + 1);
            }
            let fallback = inner.split_once(',')?.1;
            color_at(fallback, vars, depth + 1)
        }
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
        "color-mix" => color_mix(inner, vars, depth),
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

/// A bare number value such as `--vrcx-0-wallpaper-opacity: 0.8`.
pub fn parse_number(value: &str) -> Option<f32> {
    number(value, 1.)
}

// ------------------------------------------------------------ Rules

/// One declaration of a rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Decl {
    pub name: String,
    pub value: String,
    pub important: bool,
}

/// A rule of root-like selectors: which modes it covers, its specificity
/// (ids, classes, types as `100 * classes + types`) and what it sets.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub light: bool,
    pub dark: bool,
    pub spec: u32,
    pub decls: Vec<Decl>,
}

/// What a stylesheet had that could not be mapped.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CssReport {
    /// Selectors (or at-rules) that do not match the document root.
    pub ignored_selectors: Vec<String>,
    /// Declarations that are not custom properties (`background`, ...).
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
        if !name.starts_with("--") {
            report.ignored_properties += 1;
            continue;
        }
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
            name: name.to_string(),
            value: value.trim().to_string(),
            important,
        });
    }
    decls
}

fn parse_into(css: &str, rules: &mut Vec<Rule>, report: &mut CssReport) {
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
            if at_rule.starts_with("layer") {
                parse_into(body, rules, report);
            } else {
                report.ignore_selector(prelude);
            }
            continue;
        }
        let decls = parse_decls(body, report);
        for selector in split_top(prelude, |c| c == ',') {
            match selector_info(selector) {
                Some((light, dark, spec)) => rules.push(Rule {
                    light,
                    dark,
                    spec,
                    decls: decls.clone(),
                }),
                None => report.ignore_selector(selector),
            }
        }
    }
}

/// The root-like rules of a stylesheet, and what had to be left out.
pub fn parse_rules(css: &str) -> (Vec<Rule>, CssReport) {
    let mut rules = Vec::new();
    let mut report = CssReport::default();
    parse_into(&strip_comments(css), &mut rules, &mut report);
    (rules, report)
}

/// The custom properties in force in light or dark mode: later declarations
/// win over earlier ones of the same specificity, and `!important` over all.
pub fn cascade(rules: &[Rule], dark: bool) -> HashMap<String, String> {
    let mut decls: Vec<(bool, u32, usize, &Decl)> = Vec::new();
    for rule in rules {
        if (dark && !rule.dark) || (!dark && !rule.light) {
            continue;
        }
        for decl in &rule.decls {
            decls.push((decl.important, rule.spec, decls.len(), decl));
        }
    }
    decls.sort_by_key(|(important, spec, order, _)| (*important, *spec, *order));
    decls
        .into_iter()
        .map(|(_, _, _, decl)| (decl.name.clone(), decl.value.clone()))
        .collect()
}

/// The colour of `--name` in a cascade.
pub fn eval_var(vars: &HashMap<String, String>, name: &str) -> Option<Col> {
    color_at(vars.get(&format!("--{name}"))?, vars, 0)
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
    fn parses_rules_comments_layers_and_reports_the_rest() {
        let css = r#"
            /* a comment { with a brace */
            @import url("x.css");
            :root { --a: #111111; color: red; }
            .dark, :root.dark { --a: #222222 !important; --b: #333333 }
            .card { --c: #444444; }
            @media (prefers-color-scheme: dark) { :root { --a: #999999; } }
            @layer theme { :root { --d: #555555; } }
        "#;
        let (rules, report) = parse_rules(css);
        assert_eq!(rules.len(), 4);
        assert_eq!(report.ignored_properties, 1);
        assert!(report.ignored_selectors.contains(&".card".to_string()));
        assert!(report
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
