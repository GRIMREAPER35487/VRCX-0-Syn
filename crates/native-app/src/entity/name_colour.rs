//! `getNameColour` (`shared/utils/entityMedia.ts`) with
//! `getColourFromUserID` (`shared/utils/colour.ts`): the colour a user's
//! name takes from their id when "random user colours" is on.

use gpui::Hsla;

const S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

/// `K[i] = floor(2^32 * abs(sin(i + 1)))`.
fn k(i: usize) -> u32 {
    ((i as f64 + 1.).sin().abs() * 4_294_967_296.0) as u32
}

/// `md5`.
fn md5(input: &str) -> [u8; 16] {
    let msg = input.as_bytes();
    let bit_len = (msg.len() as u64).wrapping_mul(8);
    let mut buf = msg.to_vec();
    buf.push(0x80);
    while buf.len() % 64 != 56 {
        buf.push(0);
    }
    buf.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0) = (
        0x6745_2301u32,
        0xefcd_ab89u32,
        0x98ba_dcfeu32,
        0x1032_5476u32,
    );
    for chunk in buf.chunks(64) {
        let mut m = [0u32; 16];
        for (j, word) in m.iter_mut().enumerate() {
            *word = u32::from_le_bytes([
                chunk[j * 4],
                chunk[j * 4 + 1],
                chunk[j * 4 + 2],
                chunk[j * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for (i, &shift) in S.iter().enumerate() {
            let (mut f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            f = f.wrapping_add(a).wrapping_add(k(i)).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(shift));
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

/// `getColourFromUserID`: two bytes of the id's md5, 0 to 65535.
fn colour_from_user_id(user_id: &str) -> u32 {
    let hash = md5(user_id);
    ((hash[3] as u32) << 8) | hash[4] as u32
}

/// `hsvToRgb`.
fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [u8; 3] {
    let i = (h * 6.).floor();
    let f = h * 6. - i;
    let p = v * (1. - s);
    let q = v * (1. - f * s);
    let t = v * (1. - (1. - f) * s);
    let (r, g, b) = match (i as i64).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [
        (r * 255.).round() as u8,
        (g * 255.).round() as u8,
        (b * 255.).round() as u8,
    ]
}

/// `hueToHex`.
fn hue_to_rgb(hue: u32, dark: bool) -> [u8; 3] {
    let hue = hue as f64 / 65535.;
    if dark {
        hsv_to_rgb(hue, 0.6, 1.)
    } else {
        hsv_to_rgb(hue, 1., 0.7)
    }
}

type OklchStyle = (f64, f64, (f64, f64), (f64, f64));

/// `OKLCH_NAME_COLOUR_STYLES`: hue start and span, then the dark and light
/// lightness and chroma.
fn oklch_style(style: &str) -> Option<OklchStyle> {
    match style {
        "pastel" => Some((0., 360., (0.84, 0.09), (0.56, 0.1))),
        "warm" => Some((345., 115., (0.78, 0.14), (0.55, 0.15))),
        "cool" => Some((180., 130., (0.76, 0.12), (0.52, 0.13))),
        _ => None,
    }
}

/// `oklchToLinearSrgb`.
fn oklch_to_linear_srgb(lightness: f64, chroma: f64, hue: f64) -> [f64; 3] {
    let radians = hue.to_radians();
    let a = chroma * radians.cos();
    let b = chroma * radians.sin();
    let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (lightness - 0.0894841775 * a - 1.291485548 * b).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ]
}

/// `isInSrgbGamut`.
fn in_gamut(channels: &[f64; 3]) -> bool {
    channels.iter().all(|v| *v >= -1e-4 && *v <= 1. + 1e-4)
}

/// `linearToSrgbByte`.
fn linear_to_byte(value: f64) -> u8 {
    let clamped = value.clamp(0., 1.);
    let encoded = if clamped <= 0.0031308 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1. / 2.4) - 0.055
    };
    (encoded * 255.).round() as u8
}

/// `oklchToHex`: a colour out of gamut loses chroma until it fits.
fn oklch_to_rgb(lightness: f64, chroma: f64, hue: f64) -> [u8; 3] {
    let mut channels = oklch_to_linear_srgb(lightness, chroma, hue);
    if !in_gamut(&channels) {
        let (mut low, mut high) = (0., chroma);
        for _ in 0..16 {
            let mid = (low + high) / 2.;
            if in_gamut(&oklch_to_linear_srgb(lightness, mid, hue)) {
                low = mid;
            } else {
                high = mid;
            }
        }
        channels = oklch_to_linear_srgb(lightness, low, hue);
    }
    [
        linear_to_byte(channels[0]),
        linear_to_byte(channels[1]),
        linear_to_byte(channels[2]),
    ]
}

/// `getNameColour(userId, isDarkMode, style)`.
pub fn name_colour(user_id: &str, dark: bool, style: &str) -> Hsla {
    let hash = colour_from_user_id(user_id);
    let rgb = match oklch_style(style) {
        None => hue_to_rgb(hash, dark),
        Some((hue_start, hue_span, dark_look, light_look)) => {
            let (lightness, chroma) = if dark { dark_look } else { light_look };
            let hue = (hue_start + (hash as f64 / 65536.) * hue_span) % 360.;
            oklch_to_rgb(lightness, chroma, hue)
        }
    };
    gpui::rgb(((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: [u8; 16]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn md5_matches_the_reference_digests() {
        assert_eq!(hex(md5("")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(md5("abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hex(md5(
                "12345678901234567890123456789012345678901234567890123456789012345678901234567890"
            )),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
    }

    #[test]
    fn the_hash_is_two_bytes() {
        assert!(colour_from_user_id("usr_00000000-0000-0000-0000-000000000000") <= 65535);
    }

    #[test]
    fn hsv_primaries() {
        assert_eq!(hsv_to_rgb(0., 1., 1.), [255, 0, 0]);
        assert_eq!(hsv_to_rgb(1. / 3., 1., 1.), [0, 255, 0]);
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
