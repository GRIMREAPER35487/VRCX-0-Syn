//! `getNameColour` (`shared/utils/entityMedia.ts` with `colour.ts`): the
//! random name colour of a user id, in the classic HSV style or one of the
//! OKLCH styles.

use gpui::Hsla;

const S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

/// MD5's sine table: `floor(2^32 * abs(sin(i + 1)))`.
fn k(i: usize) -> u32 {
    ((i as f64 + 1.).sin().abs() * 4_294_967_296.0).floor() as u32
}

/// MD5 of `input` (RFC 1321).
fn md5(input: &[u8]) -> [u8; 16] {
    let mut message = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) = (
        0x6745_2301u32,
        0xefcd_ab89u32,
        0x98ba_dcfeu32,
        0x1032_5476u32,
    );
    for chunk in message.chunks(64) {
        let m: Vec<u32> = chunk
            .chunks(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        #[allow(clippy::needless_range_loop)]
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k(i)).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

/// `getColourFromUserID`.
fn colour_from_user_id(user_id: &str) -> f64 {
    let hash = md5(user_id.as_bytes());
    (((hash[3] as u32) << 8) | hash[4] as u32) as f64
}

/// `hsvToRgb`.
fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    let i = (h * 6.).floor();
    let f = h * 6. - i;
    let p = v * (1. - s);
    let q = v * (1. - f * s);
    let t = v * (1. - (1. - f) * s);
    match (i as i64).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// `oklchToLinearSrgb`.
fn oklch_to_linear(l: f64, c: f64, hue: f64) -> [f64; 3] {
    let r = hue.to_radians();
    let (a, b) = (c * r.cos(), c * r.sin());
    let lc = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let mc = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let sc = (l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * lc - 3.307_711_591_3 * mc + 0.230_969_929_2 * sc,
        -1.268_438_004_6 * lc + 2.609_757_401_1 * mc - 0.341_319_396_5 * sc,
        -0.004_196_086_3 * lc - 0.703_418_614_7 * mc + 1.707_614_701 * sc,
    ]
}

fn in_gamut(channels: &[f64; 3]) -> bool {
    channels.iter().all(|v| *v >= -1e-4 && *v <= 1. + 1e-4)
}

fn linear_to_byte(value: f64) -> f64 {
    let clamped = value.clamp(0., 1.);
    let encoded = if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1. / 2.4) - 0.055
    };
    (encoded * 255.).round()
}

/// `oklchToHex`, as RGB bytes.
fn oklch_to_rgb(l: f64, c: f64, hue: f64) -> (f64, f64, f64) {
    let mut channels = oklch_to_linear(l, c, hue);
    if !in_gamut(&channels) {
        let (mut low, mut high) = (0., c);
        for _ in 0..16 {
            let mid = (low + high) / 2.;
            if in_gamut(&oklch_to_linear(l, mid, hue)) {
                low = mid;
            } else {
                high = mid;
            }
        }
        channels = oklch_to_linear(l, low, hue);
    }
    (
        linear_to_byte(channels[0]),
        linear_to_byte(channels[1]),
        linear_to_byte(channels[2]),
    )
}

fn rgb(r: f64, g: f64, b: f64) -> Hsla {
    gpui::rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32).into()
}

/// Hue start, hue span, (dark, light) OKLCH lightness/chroma pairs.
type Styled = (f64, f64, (f64, f64), (f64, f64));

/// `getNameColour(userId, isDarkMode, style)`.
pub fn name_colour(user_id: &str, dark: bool, style: &str) -> Hsla {
    let hash = colour_from_user_id(user_id);
    let styled: Option<Styled> = match style {
        "pastel" => Some((0., 360., (0.84, 0.09), (0.56, 0.1))),
        "warm" => Some((345., 115., (0.78, 0.14), (0.55, 0.15))),
        "cool" => Some((180., 130., (0.76, 0.12), (0.52, 0.13))),
        _ => None,
    };
    match styled {
        None => {
            let (r, g, b) = if dark {
                hsv_to_rgb(hash / 65535., 0.6, 1.)
            } else {
                hsv_to_rgb(hash / 65535., 1., 0.7)
            };
            rgb((r * 255.).round(), (g * 255.).round(), (b * 255.).round())
        }
        Some((start, span, darks, lights)) => {
            let (l, c) = if dark { darks } else { lights };
            let hue = (start + (hash / 65536.) * span) % 360.;
            let (r, g, b) = oklch_to_rgb(l, c, hue);
            rgb(r, g, b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: [u8; 16]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn md5_matches_the_reference_digests() {
        assert_eq!(hex(md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hex(md5(b"The quick brown fox jumps over the lazy dog")),
            "9e107d9d372bb6826bd81d3542a419d6"
        );
    }

    #[test]
    fn colours_are_stable_per_id() {
        let a = name_colour("usr_a", true, "classic");
        assert_eq!(a, name_colour("usr_a", true, "classic"));
        assert_ne!(
            name_colour("usr_a", true, "pastel"),
            name_colour("usr_b", true, "pastel")
        );
    }
}
