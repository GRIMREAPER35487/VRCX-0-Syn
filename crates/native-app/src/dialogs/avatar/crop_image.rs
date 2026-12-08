//! The crop dialog's pixels (`imageCropUtils.ts`' `prepareImage` and
//! `cropImage`, which the web does on a canvas): decoding through GPUI,
//! the preview downscale, the rotated and flipped sampler, and the
//! encoders for the stage (a BMP GPUI decodes again) and the upload (a PNG
//! and its base64).

use gpui::{Image, ImageFormat, SvgRenderer};

/// `MAX_PREVIEW_SIZE`.
pub const MAX_PREVIEW_SIZE: u32 = 800;
/// The upload's longest side: the host shrinks anything larger anyway
/// (`resize_image_to_fit_limits`).
pub const MAX_OUTPUT_SIDE: f64 = 2000.;

/// 8-bit BGRA pixels, row by row (GPUI's decode order).
#[derive(Clone)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// The format named by the file's first bytes.
pub fn sniff_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else if bytes.starts_with(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if bytes.starts_with(b"BM") {
        Some(ImageFormat::Bmp)
    } else {
        None
    }
}

/// Decodes a PNG, JPEG, WebP, GIF (first frame) or BMP file.
pub fn decode(bytes: &[u8], renderer: SvgRenderer) -> Result<Bitmap, String> {
    let format = sniff_format(bytes).ok_or("Failed to decode image.")?;
    let image = Image::from_bytes(format, bytes.to_vec())
        .to_image_data(renderer)
        .map_err(|_| "Failed to decode image.".to_string())?;
    let size = image.size(0);
    let pixels = image.as_bytes(0).ok_or("Failed to decode image.")?.to_vec();
    let (width, height) = (size.width.0.max(0) as u32, size.height.0.max(0) as u32);
    if width == 0 || height == 0 || pixels.len() != (width * height * 4) as usize {
        return Err("Failed to decode image.".into());
    }
    Ok(Bitmap {
        width,
        height,
        bgra: pixels,
    })
}

/// `prepareImage`'s preview: the image at most [`MAX_PREVIEW_SIZE`] a
/// side (area-averaged), and its scale (1 when it already fits).
pub fn preview(original: &Bitmap) -> (Bitmap, f64) {
    let (w, h) = (original.width, original.height);
    if w <= MAX_PREVIEW_SIZE && h <= MAX_PREVIEW_SIZE {
        return (original.clone(), 1.);
    }
    let scale = (MAX_PREVIEW_SIZE as f64 / w as f64).min(MAX_PREVIEW_SIZE as f64 / h as f64);
    let (nw, nh) = (
        ((w as f64 * scale).round() as u32).max(1),
        ((h as f64 * scale).round() as u32).max(1),
    );
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for dy in 0..nh {
        let y0 = (dy as f64 / scale).floor() as u32;
        let y1 = (((dy + 1) as f64 / scale).ceil() as u32).clamp(y0 + 1, h);
        for dx in 0..nw {
            let x0 = (dx as f64 / scale).floor() as u32;
            let x1 = (((dx + 1) as f64 / scale).ceil() as u32).clamp(x0 + 1, w);
            let mut sum = [0u32; 4];
            for y in y0.min(h - 1)..y1 {
                for x in x0.min(w - 1)..x1 {
                    let i = ((y * w + x) * 4) as usize;
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += original.bgra[i + c] as u32;
                    }
                }
            }
            let count = ((y1 - y0.min(h - 1)) * (x1 - x0.min(w - 1))).max(1);
            let o = ((dy * nw + dx) * 4) as usize;
            for (c, s) in sum.iter().enumerate() {
                out[o + c] = (s / count) as u8;
            }
        }
    }
    (
        Bitmap {
            width: nw,
            height: nh,
            bgra: out,
        },
        scale,
    )
}

// ------------------------------------------------------------ Placement

/// Where the image sits on the stage (the cropper's media `transform`:
/// `translate(pan) rotateZ(rotation) rotateY/X(flips) scale(zoom)`), as
/// a map between source and stage pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The crop frame's centre: where the image's centre sits at zero pan.
    pub center: (f64, f64),
    pub pan: (f64, f64),
    /// Degrees, clockwise.
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    /// Stage pixels per source pixel.
    pub scale: f64,
}

impl Placement {
    /// A stage point's place in a `width` by `height` source.
    pub fn to_source(self, stage: (f64, f64), width: f64, height: f64) -> (f64, f64) {
        let mut x = (stage.0 - self.center.0 - self.pan.0) / self.scale;
        let mut y = (stage.1 - self.center.1 - self.pan.1) / self.scale;
        let angle = -self.rotation.to_radians();
        let (sin, cos) = angle.sin_cos();
        (x, y) = (x * cos - y * sin, x * sin + y * cos);
        if self.flip_h {
            x = -x;
        }
        if self.flip_v {
            y = -y;
        }
        (x + width / 2., y + height / 2.)
    }

    /// A source point's place on the stage.
    #[cfg(test)]
    pub fn to_stage(self, source: (f64, f64), width: f64, height: f64) -> (f64, f64) {
        let mut x = source.0 - width / 2.;
        let mut y = source.1 - height / 2.;
        if self.flip_h {
            x = -x;
        }
        if self.flip_v {
            y = -y;
        }
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        (x, y) = (x * cos - y * sin, x * sin + y * cos);
        (
            self.center.0 + self.pan.0 + x * self.scale,
            self.center.1 + self.pan.1 + y * self.scale,
        )
    }
}

/// A bilinear sample at source coordinates (pixel `i` spans `i..i+1`);
/// `None` outside the image.
fn sample(src: &Bitmap, sx: f64, sy: f64) -> Option<[f64; 4]> {
    let (w, h) = (src.width as f64, src.height as f64);
    if sx < 0. || sy < 0. || sx >= w || sy >= h {
        return None;
    }
    let (fx, fy) = (sx - 0.5, sy - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let at = |x: f64, y: f64| -> [f64; 4] {
        let x = (x.max(0.) as u32).min(src.width - 1);
        let y = (y.max(0.) as u32).min(src.height - 1);
        let i = ((y * src.width + x) * 4) as usize;
        [
            src.bgra[i] as f64,
            src.bgra[i + 1] as f64,
            src.bgra[i + 2] as f64,
            src.bgra[i + 3] as f64,
        ]
    };
    let (a, b, c, d) = (
        at(x0, y0),
        at(x0 + 1., y0),
        at(x0, y0 + 1.),
        at(x0 + 1., y0 + 1.),
    );
    let mut out = [0.; 4];
    for i in 0..4 {
        let top = a[i] + (b[i] - a[i]) * tx;
        let bottom = c[i] + (d[i] - c[i]) * tx;
        out[i] = top + (bottom - top) * ty;
    }
    Some(out)
}

/// Draws `src` through `placement` into a `width` by `height` BGRA buffer
/// whose pixel `(x, y)` is stage point `origin + (x + .5, y + .5) * step`.
/// Outside the image the pixel is `background` (an opaque colour), or
/// transparent when there is none.
pub fn render(
    src: &Bitmap,
    placement: &Placement,
    width: u32,
    height: u32,
    origin: (f64, f64),
    step: (f64, f64),
    background: Option<[u8; 3]>,
) -> Vec<u8> {
    let mut out = vec![0u8; (width * height * 4) as usize];
    let (sw, sh) = (src.width as f64, src.height as f64);
    for y in 0..height {
        let stage_y = origin.1 + (y as f64 + 0.5) * step.1;
        for x in 0..width {
            let stage_x = origin.0 + (x as f64 + 0.5) * step.0;
            let (sx, sy) = placement.to_source((stage_x, stage_y), sw, sh);
            let o = ((y * width + x) * 4) as usize;
            match (sample(src, sx, sy), background) {
                (Some(p), None) => {
                    for i in 0..4 {
                        out[o + i] = p[i].round().clamp(0., 255.) as u8;
                    }
                }
                (Some(p), Some(bg)) => {
                    let a = p[3] / 255.;
                    for i in 0..3 {
                        out[o + i] = (p[i] * a + bg[2 - i] as f64 * (1. - a)).round() as u8;
                    }
                    out[o + 3] = 255;
                }
                (None, Some(bg)) => {
                    out[o] = bg[2];
                    out[o + 1] = bg[1];
                    out[o + 2] = bg[0];
                    out[o + 3] = 255;
                }
                (None, None) => {}
            }
        }
    }
    out
}

// ------------------------------------------------------------ Encoders

/// A 24-bit BMP of opaque BGRA pixels: the stage as GPUI decodes it.
pub fn encode_bmp(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let row = (width * 3).div_ceil(4) * 4;
    let image_size = row * height;
    let mut out = Vec::with_capacity((54 + image_size) as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + image_size).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&image_size.to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    let pad = (row - width * 3) as usize;
    for y in (0..height).rev() {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            out.extend_from_slice(&bgra[i..i + 3]);
        }
        out.extend(std::iter::repeat_n(0, pad));
    }
    out
}

fn crc32(chunks: &[&[u8]]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for chunk in chunks {
        for byte in *chunk {
            crc ^= *byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + *byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

/// A PNG of BGRA pixels, 8-bit RGB when every pixel is opaque, else RGBA
/// (stored, not compressed: the host re-encodes it before the upload).
pub fn encode_png(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let opaque = bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let channels = if opaque { 3 } else { 4 };
    let mut raw = Vec::with_capacity(((width * channels + 1) * height) as usize);
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            raw.extend_from_slice(&[bgra[i + 2], bgra[i + 1], bgra[i]]);
            if !opaque {
                raw.push(bgra[i + 3]);
            }
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    if blocks.peek().is_none() {
        zlib.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(block) = blocks.next() {
        zlib.push(u8::from(blocks.peek().is_none()));
        zlib.extend_from_slice(&(block.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, if opaque { 2 } else { 6 }, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &header);
    png_chunk(&mut out, b"IDAT", &zlib);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

/// Standard base64 with padding (`readFileAsBase64`).
pub fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// `cropImage`'s export of the framed region: the frame is `frame` stage
/// pixels at `placement` over the original (`scale` is stage pixels per
/// original pixel). Returns the PNG, its size capped at
/// [`MAX_OUTPUT_SIDE`].
pub fn export_crop(original: &Bitmap, placement: &Placement, frame: (f64, f64)) -> Option<Vec<u8>> {
    let (mut out_w, mut out_h) = (frame.0 / placement.scale, frame.1 / placement.scale);
    let cap = (MAX_OUTPUT_SIDE / out_w.max(out_h)).min(1.);
    out_w *= cap;
    out_h *= cap;
    let (out_w, out_h) = ((out_w.round() as u32).max(1), (out_h.round() as u32).max(1));
    let origin = (
        placement.center.0 - frame.0 / 2.,
        placement.center.1 - frame.1 / 2.,
    );
    let step = (frame.0 / out_w as f64, frame.1 / out_h as f64);
    let pixels = render(original, placement, out_w, out_h, origin, step, None);
    Some(encode_png(out_w, out_h, &pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(width: u32, height: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Bitmap {
        let mut bgra = Vec::new();
        for y in 0..height {
            for x in 0..width {
                bgra.extend_from_slice(&f(x, y));
            }
        }
        Bitmap {
            width,
            height,
            bgra,
        }
    }

    fn identity(width: f64, height: f64) -> Placement {
        Placement {
            center: (width / 2., height / 2.),
            pan: (0., 0.),
            rotation: 0.,
            flip_h: false,
            flip_v: false,
            scale: 1.,
        }
    }

    #[test]
    fn base64_matches_the_standard_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn checksums_match_the_known_values() {
        assert_eq!(crc32(&[b"123456789"]), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn sniffs_the_formats() {
        assert_eq!(
            sniff_format(&[0x89, b'P', b'N', b'G', 0]),
            Some(ImageFormat::Png)
        );
        assert_eq!(
            sniff_format(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(sniff_format(b"GIF89a"), Some(ImageFormat::Gif));
        assert_eq!(sniff_format(b"BMxx"), Some(ImageFormat::Bmp));
        assert_eq!(
            sniff_format(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(ImageFormat::Webp)
        );
        assert_eq!(sniff_format(b"hello world"), None);
    }

    #[test]
    fn the_png_has_its_signature_header_and_stored_data() {
        let src = bitmap(3, 2, |x, y| [x as u8, y as u8, 7, 255]);
        let png = encode_png(3, 2, &src.bgra);
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 3);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 2);
        assert_eq!(png[25], 2, "opaque pixels are RGB");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        let translucent = encode_png(1, 1, &[1, 2, 3, 0]);
        assert_eq!(translucent[25], 6, "transparent pixels need alpha");
    }

    #[test]
    fn the_bmp_pads_rows_to_four_bytes() {
        let bmp = encode_bmp(3, 2, &[9; 3 * 2 * 4]);
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 54 + 12 * 2);
    }

    #[test]
    fn an_identity_placement_copies_the_pixels() {
        let src = bitmap(4, 3, |x, y| [x as u8 * 10, y as u8 * 10, 5, 255]);
        let out = render(&src, &identity(4., 3.), 4, 3, (0., 0.), (1., 1.), None);
        assert_eq!(out, src.bgra);
    }

    #[test]
    fn flips_mirror_the_image() {
        let src = bitmap(4, 1, |x, _| [x as u8 * 10, 0, 0, 255]);
        let mut placement = identity(4., 1.);
        placement.flip_h = true;
        let out = render(&src, &placement, 4, 1, (0., 0.), (1., 1.), None);
        let blues: Vec<u8> = out.chunks(4).map(|p| p[0]).collect();
        assert_eq!(blues, vec![30, 20, 10, 0]);
    }

    #[test]
    fn a_quarter_turn_rotates_clockwise() {
        // A 2x1 image turned 90 degrees clockwise is 1x2: left pixel on top.
        let src = bitmap(2, 1, |x, _| [x as u8 * 100, 0, 0, 255]);
        let placement = Placement {
            center: (0.5, 1.),
            pan: (0., 0.),
            rotation: 90.,
            flip_h: false,
            flip_v: false,
            scale: 1.,
        };
        let out = render(&src, &placement, 1, 2, (0., 0.), (1., 1.), None);
        let blues: Vec<u8> = out.chunks(4).map(|p| p[0]).collect();
        assert_eq!(blues, vec![0, 100]);
    }

    #[test]
    fn source_and_stage_maps_are_inverses() {
        let placement = Placement {
            center: (100., 80.),
            pan: (12., -7.),
            rotation: 33.,
            flip_h: true,
            flip_v: false,
            scale: 1.7,
        };
        let stage = placement.to_stage((40., 25.), 200., 150.);
        let back = placement.to_source(stage, 200., 150.);
        assert!((back.0 - 40.).abs() < 1e-9 && (back.1 - 25.).abs() < 1e-9);
    }

    #[test]
    fn outside_the_image_is_the_background_or_transparent() {
        let src = bitmap(1, 1, |_, _| [10, 20, 30, 255]);
        let placement = identity(1., 1.);
        let bg = render(&src, &placement, 3, 1, (-1., 0.), (1., 1.), Some([1, 2, 3]));
        assert_eq!(&bg[..4], &[3, 2, 1, 255]);
        assert_eq!(&bg[4..8], &[10, 20, 30, 255]);
        let clear = render(&src, &placement, 3, 1, (-1., 0.), (1., 1.), None);
        assert_eq!(&clear[..4], &[0, 0, 0, 0]);
    }

    #[test]
    fn the_preview_keeps_small_images_and_shrinks_large_ones() {
        let small = bitmap(10, 5, |_, _| [1, 2, 3, 255]);
        let (same, scale) = preview(&small);
        assert_eq!((same.width, same.height, scale), (10, 5, 1.));
        let big = bitmap(1600, 800, |_, _| [9, 9, 9, 255]);
        let (shrunk, scale) = preview(&big);
        assert_eq!((shrunk.width, shrunk.height), (800, 400));
        assert!((scale - 0.5).abs() < 1e-9);
        assert!(shrunk.bgra.chunks(4).all(|p| p == [9, 9, 9, 255]));
    }

    #[test]
    fn the_export_matches_the_frame_and_caps_its_size() {
        let src = bitmap(4000, 3000, |_, _| [5, 5, 5, 255]);
        let mut placement = identity(4000., 3000.);
        placement.scale = 1.;
        // The frame covers the whole image: the PNG is capped at 2000.
        let png = export_crop(&src, &placement, (4000., 3000.)).unwrap();
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 2000);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 1500);
    }
}
