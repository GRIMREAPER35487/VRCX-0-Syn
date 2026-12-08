//! QR codes: a small encoder (`QRCodeSVG` in `DeviceLoginQrCode`): byte mode,
//! error correction level L (the component's default), versions 1 to 10,
//! the mask with the lowest penalty. The native app has no QR crate, and
//! the device verification URL is short. `qr_view` draws a symbol.

use crate::scale::px;
use gpui::{canvas, div, point, prelude::*, size, Bounds, IntoElement};

use crate::theme::radius_lg;

/// `QRCodeSVG` in a `rounded-lg bg-white p-2.5` box: `size_px` is the symbol
/// edge (the box adds 10px padding on each side).
pub fn qr_view(code: &QrCode, size_px: f32) -> impl IntoElement {
    let code = code.clone();
    div()
        .flex_none()
        .rounded(radius_lg())
        .bg(gpui::white())
        .p(px(10.))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<gpui::Pixels>, _, window, _| {
                    let cell = f32::from(bounds.size.width) / code.size as f32;
                    for y in 0..code.size {
                        let mut x = 0;
                        while x < code.size {
                            if !code.dark(x, y) {
                                x += 1;
                                continue;
                            }
                            let start = x;
                            while x < code.size && code.dark(x, y) {
                                x += 1;
                            }
                            let origin = point(
                                bounds.origin.x + px(start as f32 * cell),
                                bounds.origin.y + px(y as f32 * cell),
                            );
                            // A hair over so neighbouring rows do not show seams.
                            let run = size(px((x - start) as f32 * cell), px(cell + 0.5));
                            window.paint_quad(gpui::fill(Bounds::new(origin, run), gpui::black()));
                        }
                    }
                },
            )
            .size(px(size_px)),
        )
}

/// Error correction codewords per block, by version (index 0 unused).
const EC_PER_BLOCK: [usize; 11] = [0, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18];
/// Blocks by version: (count, data codewords) of the first group, then of
/// the second.
const BLOCKS: [(usize, usize, usize, usize); 11] = [
    (0, 0, 0, 0),
    (1, 19, 0, 0),
    (1, 34, 0, 0),
    (1, 55, 0, 0),
    (1, 80, 0, 0),
    (1, 108, 0, 0),
    (2, 68, 0, 0),
    (2, 78, 0, 0),
    (2, 97, 0, 0),
    (2, 116, 0, 0),
    (2, 68, 2, 69),
];
/// Alignment pattern centres by version.
const ALIGNMENT: [&[usize]; 11] = [
    &[],
    &[],
    &[6, 18],
    &[6, 22],
    &[6, 26],
    &[6, 30],
    &[6, 34],
    &[6, 22, 38],
    &[6, 24, 42],
    &[6, 26, 46],
    &[6, 28, 50],
];
const MAX_VERSION: usize = 10;

/// An encoded symbol: `size` x `size` modules, `true` dark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrCode {
    pub size: usize,
    modules: Vec<bool>,
}

impl QrCode {
    pub fn dark(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }
}

fn data_capacity(version: usize) -> usize {
    let (n1, d1, n2, d2) = BLOCKS[version];
    n1 * d1 + n2 * d2
}

/// The smallest version that holds `len` bytes in byte mode.
fn pick_version(len: usize) -> Option<usize> {
    (1..=MAX_VERSION).find(|&v| {
        let count_bits = if v <= 9 { 8 } else { 16 };
        4 + count_bits + 8 * len <= 8 * data_capacity(v)
    })
}

// ------------------------------------------------------------ Reed-Solomon

fn gf_tables() -> ([u8; 256], [u8; 256]) {
    let (mut exp, mut log) = ([0u8; 256], [0u8; 256]);
    let mut x: u16 = 1;
    #[allow(clippy::needless_range_loop)]
    for i in 0..255 {
        exp[i] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11D;
        }
    }
    exp[255] = exp[0];
    (exp, log)
}

fn gf_mul(a: u8, b: u8, exp: &[u8; 256], log: &[u8; 256]) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        exp[(log[a as usize] as usize + log[b as usize] as usize) % 255]
    }
}

/// The `degree` error correction codewords of `data`.
pub fn reed_solomon(data: &[u8], degree: usize) -> Vec<u8> {
    let (exp, log) = gf_tables();
    // The generator polynomial: (x - a^0)(x - a^1)...
    let mut generator = vec![1u8];
    for i in 0..degree {
        let mut next = vec![0u8; generator.len() + 1];
        for (j, &coefficient) in generator.iter().enumerate() {
            next[j] ^= coefficient;
            next[j + 1] ^= gf_mul(coefficient, exp[i], &exp, &log);
        }
        generator = next;
    }
    let mut remainder = vec![0u8; degree];
    for &byte in data {
        let factor = byte ^ remainder[0];
        remainder.remove(0);
        remainder.push(0);
        for (r, &g) in remainder.iter_mut().zip(generator.iter().skip(1)) {
            *r ^= gf_mul(g, factor, &exp, &log);
        }
    }
    remainder
}

// ------------------------------------------------------------ Codewords

/// The data codewords: mode, length, the bytes, terminator and padding.
fn data_codewords(bytes: &[u8], version: usize) -> Vec<u8> {
    let mut bits: Vec<bool> = Vec::new();
    let mut push = |value: usize, count: usize| {
        for i in (0..count).rev() {
            bits.push((value >> i) & 1 == 1);
        }
    };
    push(0b0100, 4);
    push(bytes.len(), if version <= 9 { 8 } else { 16 });
    for &b in bytes {
        push(b as usize, 8);
    }
    let capacity_bits = 8 * data_capacity(version);
    let terminator = (capacity_bits - bits.len()).min(4);
    bits.extend(std::iter::repeat_n(false, terminator));
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut codewords: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |acc, &b| (acc << 1) | b as u8))
        .collect();
    let mut pad = [0xECu8, 0x11].into_iter().cycle();
    while codewords.len() < data_capacity(version) {
        codewords.extend(pad.next());
    }
    codewords
}

/// The data and error correction codewords, interleaved over the blocks.
fn interleaved(data: &[u8], version: usize) -> Vec<u8> {
    let (n1, d1, n2, d2) = BLOCKS[version];
    let ec = EC_PER_BLOCK[version];
    let mut blocks: Vec<&[u8]> = Vec::new();
    let mut at = 0;
    for _ in 0..n1 {
        blocks.push(&data[at..at + d1]);
        at += d1;
    }
    for _ in 0..n2 {
        blocks.push(&data[at..at + d2]);
        at += d2;
    }
    let checks: Vec<Vec<u8>> = blocks.iter().map(|b| reed_solomon(b, ec)).collect();
    let longest = blocks.iter().map(|b| b.len()).max().unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..longest {
        for block in &blocks {
            if let Some(&byte) = block.get(i) {
                out.push(byte);
            }
        }
    }
    for i in 0..ec {
        for check in &checks {
            out.push(check[i]);
        }
    }
    out
}

// ------------------------------------------------------------ Matrix

struct Matrix {
    size: usize,
    modules: Vec<bool>,
    function: Vec<bool>,
}

impl Matrix {
    fn new(version: usize) -> Self {
        let size = 17 + 4 * version;
        Self {
            size,
            modules: vec![false; size * size],
            function: vec![false; size * size],
        }
    }

    fn set(&mut self, x: usize, y: usize, dark: bool) {
        let i = y * self.size + x;
        self.modules[i] = dark;
        self.function[i] = true;
    }

    fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }

    fn finder(&mut self, cx: isize, cy: isize) {
        for dy in -4..=4isize {
            for dx in -4..=4isize {
                let (x, y) = (cx + dx, cy + dy);
                if x < 0 || y < 0 || x >= self.size as isize || y >= self.size as isize {
                    continue;
                }
                let distance = dx.abs().max(dy.abs());
                self.set(x as usize, y as usize, distance != 2 && distance != 4);
            }
        }
    }

    fn alignment(&mut self, cx: usize, cy: usize) {
        for dy in -2..=2isize {
            for dx in -2..=2isize {
                let distance = dx.abs().max(dy.abs());
                self.set(
                    (cx as isize + dx) as usize,
                    (cy as isize + dy) as usize,
                    distance != 1,
                );
            }
        }
    }

    fn function_patterns(&mut self, version: usize) {
        let size = self.size;
        for i in 0..size {
            self.set(6, i, i % 2 == 0);
            self.set(i, 6, i % 2 == 0);
        }
        self.finder(3, 3);
        self.finder(size as isize - 4, 3);
        self.finder(3, size as isize - 4);
        let centres = ALIGNMENT[version];
        let last = centres.len();
        for (i, &cy) in centres.iter().enumerate() {
            for (j, &cx) in centres.iter().enumerate() {
                let on_finder =
                    (i == 0 && j == 0) || (i == 0 && j + 1 == last) || (i + 1 == last && j == 0);
                if !on_finder {
                    self.alignment(cx, cy);
                }
            }
        }
        self.format_bits(0);
        self.version_bits(version);
    }

    /// Both copies of the format information (level L, `mask`).
    fn format_bits(&mut self, mask: usize) {
        let bits = format_bits(mask);
        let bit = |i: usize| (bits >> i) & 1 == 1;
        let size = self.size;
        for i in 0..=5 {
            self.set(8, i, bit(i));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for i in 9..15 {
            self.set(14 - i, 8, bit(i));
        }
        for i in 0..8 {
            self.set(size - 1 - i, 8, bit(i));
        }
        for i in 8..15 {
            self.set(8, size - 15 + i, bit(i));
        }
        // The dark module.
        self.set(8, size - 8, true);
    }

    fn version_bits(&mut self, version: usize) {
        if version < 7 {
            return;
        }
        let bits = version_info(version);
        let size = self.size;
        for i in 0..18 {
            let dark = (bits >> i) & 1 == 1;
            let (a, b) = (size - 11 + i % 3, i / 3);
            self.set(a, b, dark);
            self.set(b, a, dark);
        }
    }

    /// Places the codeword bits in the zigzag over the free modules.
    fn place(&mut self, codewords: &[u8]) {
        let size = self.size;
        let mut bit = 0usize;
        let total = codewords.len() * 8;
        let mut right = size as isize - 1;
        let mut upward = true;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for step in 0..size {
                let y = if upward { size - 1 - step } else { step };
                for dx in 0..2 {
                    let x = (right - dx) as usize;
                    let i = y * size + x;
                    if self.function[i] {
                        continue;
                    }
                    let dark = bit < total && (codewords[bit / 8] >> (7 - bit % 8)) & 1 == 1;
                    self.modules[i] = dark;
                    bit += 1;
                }
            }
            upward = !upward;
            right -= 2;
        }
    }

    fn apply_mask(&mut self, mask: usize) {
        for y in 0..self.size {
            for x in 0..self.size {
                let i = y * self.size + x;
                if !self.function[i] && mask_flips(mask, x, y) {
                    self.modules[i] = !self.modules[i];
                }
            }
        }
    }

    /// The four penalty rules of the standard.
    fn penalty(&self) -> usize {
        let size = self.size;
        let mut total = 0usize;
        let line = |get: &dyn Fn(usize) -> bool| -> usize {
            let mut score = 0;
            let (mut run, mut previous) = (0usize, false);
            let mut history: u32 = 0;
            for i in 0..size {
                let dark = get(i);
                if i > 0 && dark == previous {
                    run += 1;
                    if run == 5 {
                        score += 3;
                    } else if run > 5 {
                        score += 1;
                    }
                } else {
                    run = 1;
                }
                previous = dark;
                history = ((history << 1) | dark as u32) & 0x7FF;
                if i >= 10 && (history & 0x7F == 0b1011101) && (history >> 7) & 0xF == 0 {
                    score += 40;
                }
                if i >= 10 && (history >> 4 == 0b1011101) && history & 0xF == 0 {
                    score += 40;
                }
            }
            score
        };
        for i in 0..size {
            total += line(&|x| self.get(x, i));
            total += line(&|y| self.get(i, y));
        }
        for y in 0..size - 1 {
            for x in 0..size - 1 {
                let c = self.get(x, y);
                if c == self.get(x + 1, y) && c == self.get(x, y + 1) && c == self.get(x + 1, y + 1)
                {
                    total += 3;
                }
            }
        }
        let dark = self.modules.iter().filter(|&&d| d).count();
        let all = size * size;
        total += ((dark * 20).abs_diff(all * 10).div_ceil(all)).saturating_sub(1) * 10;
        total
    }
}

fn mask_flips(mask: usize, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => (x / 3 + y / 2).is_multiple_of(2),
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3).is_multiple_of(2),
        _ => ((x + y) % 2 + x * y % 3).is_multiple_of(2),
    }
}

/// The 15 format bits for level L and `mask` (BCH(15,5), masked).
pub fn format_bits(mask: usize) -> u32 {
    let data = (0b01u32 << 3) | mask as u32;
    let mut rem = data;
    for _ in 0..10 {
        rem = (rem << 1) ^ ((rem >> 9) * 0x537);
    }
    ((data << 10) | rem) ^ 0x5412
}

/// The 18 version information bits (BCH(18,6)).
pub fn version_info(version: usize) -> u32 {
    let mut rem = version as u32;
    for _ in 0..12 {
        rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
    }
    ((version as u32) << 12) | rem
}

/// Encodes `text` as a QR code; `None` when it is longer than version 10
/// holds.
pub fn encode(text: &str) -> Option<QrCode> {
    let bytes = text.as_bytes();
    let version = pick_version(bytes.len())?;
    let codewords = interleaved(&data_codewords(bytes, version), version);
    let mut matrix = Matrix::new(version);
    matrix.function_patterns(version);
    matrix.place(&codewords);
    let mut best: Option<(usize, Vec<bool>)> = None;
    for mask in 0..8 {
        let mut candidate = Matrix {
            size: matrix.size,
            modules: matrix.modules.clone(),
            function: matrix.function.clone(),
        };
        candidate.apply_mask(mask);
        candidate.format_bits(mask);
        let penalty = candidate.penalty();
        if best.as_ref().is_none_or(|(p, _)| penalty < *p) {
            best = Some((penalty, candidate.modules));
        }
    }
    best.map(|(_, modules)| QrCode {
        size: matrix.size,
        modules,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reed_solomon_matches_the_published_hello_world_vector() {
        let data = [
            32u8, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17,
        ];
        assert_eq!(
            reed_solomon(&data, 10),
            vec![196u8, 35, 39, 119, 235, 215, 231, 226, 93, 23]
        );
    }

    #[test]
    fn format_and_version_bits_match_the_tables() {
        assert_eq!(format_bits(0), 0b111011111000100);
        assert_eq!(format_bits(1), 0b111001011110011);
        assert_eq!(version_info(7), 0b000111110010010100);
    }

    #[test]
    fn versions_grow_with_the_text() {
        assert_eq!(pick_version(17), Some(1));
        assert_eq!(pick_version(18), Some(2));
        assert_eq!(pick_version(271), Some(10));
        assert_eq!(pick_version(272), None);
    }

    #[test]
    fn the_symbol_has_finders_timing_and_the_dark_module() {
        let code = encode("https://vrchat.com/device?code=ABCD-EFGH").unwrap();
        // 40 bytes: version 3.
        assert_eq!(code.size, 29);
        for (cx, cy) in [(0, 0), (code.size - 7, 0), (0, code.size - 7)] {
            assert!(code.dark(cx, cy));
            assert!(code.dark(cx + 6, cy + 6));
            assert!(!code.dark(cx + 1, cy + 1));
            assert!(code.dark(cx + 3, cy + 3));
        }
        assert!(code.dark(8, code.size - 8));
        for i in 8..code.size - 8 {
            assert_eq!(code.dark(i, 6), i % 2 == 0);
            assert_eq!(code.dark(6, i), i % 2 == 0);
        }
    }

    /// Reads the data modules back (unmasking with the mask the format bits
    /// name) and compares them with the codewords that went in.
    #[test]
    fn the_codewords_read_back_through_the_mask() {
        let text = "https://vrchat.com/device?code=ABCD-EFGH";
        let code = encode(text).unwrap();
        let size = code.size;
        // Format bits (first copy), unmasked back to the mask number.
        let mut bits = 0u32;
        let positions: Vec<(usize, usize)> = (0..=5)
            .map(|i| (8, i))
            .chain([(8, 7), (8, 8), (7, 8)])
            .chain((9..15).map(|i| (14 - i, 8)))
            .collect();
        for (i, (x, y)) in positions.into_iter().enumerate() {
            bits |= (code.dark(x, y) as u32) << i;
        }
        let mask = (0..8).find(|&m| format_bits(m) == bits).unwrap();
        // The second copy agrees.
        let mut second = 0u32;
        for i in 0..8 {
            second |= (code.dark(size - 1 - i, 8) as u32) << i;
        }
        for i in 8..15 {
            second |= (code.dark(8, size - 15 + i) as u32) << i;
        }
        assert_eq!(second, bits);

        let version = (size - 17) / 4;
        let mut matrix = Matrix::new(version);
        matrix.function_patterns(version);
        let mut out = Vec::new();
        let mut byte = 0u8;
        let mut count = 0;
        let mut right = size as isize - 1;
        let mut upward = true;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for step in 0..size {
                let y = if upward { size - 1 - step } else { step };
                for dx in 0..2 {
                    let x = (right - dx) as usize;
                    if matrix.function[y * size + x] {
                        continue;
                    }
                    let dark = code.dark(x, y) ^ mask_flips(mask, x, y);
                    byte = (byte << 1) | dark as u8;
                    count += 1;
                    if count == 8 {
                        out.push(byte);
                        byte = 0;
                        count = 0;
                    }
                }
            }
            upward = !upward;
            right -= 2;
        }
        let expected = interleaved(&data_codewords(text.as_bytes(), version), version);
        assert_eq!(&out[..expected.len()], &expected[..]);
        // The mode and length lead the stream.
        assert_eq!(out[0] >> 4, 0b0100);
    }
}
