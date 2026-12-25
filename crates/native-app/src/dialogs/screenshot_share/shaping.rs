//! Text that needs shaping or right-to-left order (Thai, Arabic, Hebrew and
//! the like), which the outline reader in [`super::raster`] cannot draw:
//! Windows' own text engine (GDI with Uniscribe) measures and draws it.

/// A drawn line: the ink's coverage, row by row, `width` pixels each.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) struct Line {
    pub width: usize,
    pub coverage: Vec<u8>,
    /// Where the text starts and its baseline, from the top left.
    pub origin: usize,
    pub baseline: usize,
}

/// Whether `text` has a script that cannot be drawn one code point at a time.
pub(super) fn needs_shaping(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '\u{0590}'..='\u{109F}'
                | '\u{1780}'..='\u{18AF}'
                | '\u{FB1D}'..='\u{FDFF}'
                | '\u{FE70}'..='\u{FEFC}'
        )
    })
}

/// The installed face for the first such script in `text`.
#[cfg(windows)]
fn face_for(text: &str) -> &'static str {
    text.chars()
        .find_map(|c| match c {
            '\u{0E00}'..='\u{0EFF}' | '\u{1780}'..='\u{17FF}' => Some("Leelawadee UI"),
            '\u{0900}'..='\u{0DFF}' => Some("Nirmala UI"),
            '\u{0F00}'..='\u{0FFF}' => Some("Microsoft Himalaya"),
            '\u{1000}'..='\u{109F}' => Some("Myanmar Text"),
            '\u{1800}'..='\u{18AF}' => Some("Mongolian Baiti"),
            _ => None,
        })
        .unwrap_or("Segoe UI")
}

/// The advance width of `text` at `size` px; `None` if it cannot be drawn
/// here.
#[cfg(windows)]
pub(super) fn width(text: &str, size: f32, medium: bool, italic: bool) -> Option<f32> {
    gdi::Context::new(text, size, medium, italic).map(|context| context.width as f32)
}

/// `text` drawn white on black, as coverage.
#[cfg(windows)]
pub(super) fn draw(text: &str, size: f32, medium: bool, italic: bool) -> Option<Line> {
    gdi::Context::new(text, size, medium, italic)?.draw(size)
}

#[cfg(not(windows))]
pub(super) fn width(_: &str, _: f32, _: bool, _: bool) -> Option<f32> {
    None
}

#[cfg(not(windows))]
pub(super) fn draw(_: &str, _: f32, _: bool, _: bool) -> Option<Line> {
    None
}

#[cfg(windows)]
mod gdi {
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, GdiFlush,
        GetTextExtentPoint32W, SelectObject, SetBkMode, SetTextAlign, SetTextColor, TextOutW,
        ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLIP_DEFAULT_PRECIS,
        DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, FW_MEDIUM, FW_NORMAL, HDC, HFONT, HGDIOBJ,
        OUT_TT_PRECIS, TA_BASELINE, TA_LEFT, TRANSPARENT,
    };

    use super::{face_for, Line};

    /// A memory device with the font selected and the text measured.
    pub(super) struct Context {
        dc: HDC,
        font: HFONT,
        old_font: HGDIOBJ,
        text: Vec<u16>,
        length: i32,
        pub width: i32,
    }

    impl Context {
        pub fn new(text: &str, size: f32, medium: bool, italic: bool) -> Option<Self> {
            let face: Vec<u16> = face_for(text).encode_utf16().chain([0]).collect();
            let weight = if medium { FW_MEDIUM } else { FW_NORMAL };
            let text: Vec<u16> = text
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .encode_utf16()
                .collect();
            let length = i32::try_from(text.len()).ok()?;
            // SAFETY: `face` is NUL-terminated and outlives the call; the
            // handles are checked, and freed by `drop`.
            unsafe {
                let dc = CreateCompatibleDC(null_mut());
                if dc.is_null() {
                    return None;
                }
                // A negative height asks for that em size.
                let font = CreateFontW(
                    -(size.round() as i32),
                    0,
                    0,
                    0,
                    weight as i32,
                    u32::from(italic),
                    0,
                    0,
                    u32::from(DEFAULT_CHARSET),
                    u32::from(OUT_TT_PRECIS),
                    u32::from(CLIP_DEFAULT_PRECIS),
                    u32::from(ANTIALIASED_QUALITY),
                    u32::from(DEFAULT_PITCH),
                    face.as_ptr(),
                );
                if font.is_null() {
                    DeleteDC(dc);
                    return None;
                }
                let old_font = SelectObject(dc, font);
                let mut context = Self {
                    dc,
                    font,
                    old_font,
                    text,
                    length,
                    width: 0,
                };
                let mut extent = SIZE { cx: 0, cy: 0 };
                if GetTextExtentPoint32W(dc, context.text.as_ptr(), length, &mut extent) == 0 {
                    return None;
                }
                context.width = extent.cx.max(0);
                Some(context)
            }
        }

        pub fn draw(&self, size: f32) -> Option<Line> {
            // Room around the text for marks, descenders and the slant.
            let em = size.ceil().max(1.) as i32;
            let (width, height) = (self.width.checked_add(2 * em)?, 3 * em);
            let baseline = 2 * em;
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    // Negative: the first row is the top one.
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = null_mut();
            // SAFETY: the bitmap is `width` x `height` x 4 bytes, zeroed,
            // and only read while it lives, after `GdiFlush`.
            unsafe {
                let bitmap =
                    CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
                if bitmap.is_null() || bits.is_null() {
                    return None;
                }
                let old_bitmap = SelectObject(self.dc, bitmap);
                SetBkMode(self.dc, TRANSPARENT as i32);
                SetTextColor(self.dc, 0x00FF_FFFF);
                SetTextAlign(self.dc, TA_LEFT | TA_BASELINE);
                let drawn = TextOutW(self.dc, em, baseline, self.text.as_ptr(), self.length) != 0;
                GdiFlush();
                let pixels = width as usize * height as usize;
                let coverage = std::slice::from_raw_parts(bits.cast::<u8>(), pixels * 4)
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|bgra| bgra[1])
                    .collect();
                SelectObject(self.dc, old_bitmap);
                DeleteObject(bitmap);
                drawn.then_some(Line {
                    width: width as usize,
                    coverage,
                    origin: em as usize,
                    baseline: baseline as usize,
                })
            }
        }
    }

    impl Drop for Context {
        fn drop(&mut self) {
            // SAFETY: both handles are this context's own.
            unsafe {
                SelectObject(self.dc, self.old_font);
                DeleteObject(self.font);
                DeleteDC(self.dc);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complex_scripts_need_shaping() {
        assert!(!needs_shaping("Hello, Привет, こんにちは"));
        assert!(needs_shaping("with \u{0E2A}\u{0E21}"));
        assert!(needs_shaping("\u{0645}\u{0631}"));
        assert!(needs_shaping("\u{05E9}"));
    }

    #[cfg(windows)]
    #[test]
    fn thai_is_measured_and_drawn() {
        let text = "\u{0E2A}\u{0E27}\u{0E31}\u{0E2A}\u{0E14}\u{0E35}";
        let width = width(text, 40., false, false).unwrap();
        assert!(width > 20., "{width}");
        let line = draw(text, 40., false, false).unwrap();
        assert_eq!(line.coverage.len() % line.width, 0);
        assert!(line.coverage.iter().filter(|a| **a > 128).count() > 100);
    }
}
