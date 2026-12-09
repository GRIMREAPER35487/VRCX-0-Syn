//! The viewer's pure logic: `useFullscreenImageTransform`'s zoom, pan and
//! rotate maths and `fullscreenImageViewerUtils.ts` (the full-size URL and
//! the download's file name).

pub const MIN_SCALE: f32 = 0.1;
pub const MAX_SCALE: f32 = 10.;
pub const ZOOM_STEP: f32 = 1.2;
pub const WHEEL_ZOOM_STEP: f32 = 1.1;
pub const DOUBLE_CLICK_ZOOM: f32 = 2.;

/// `FullscreenImageTransform`: `translate(tx, ty) scale(scale)
/// rotate(rotate)` about the image's centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub scale: f32,
    /// Degrees, a multiple of 90 in `0..360`.
    pub rotate: i32,
    pub tx: f32,
    pub ty: f32,
}

impl Default for Transform {
    /// `INITIAL_TRANSFORM`.
    fn default() -> Self {
        Self {
            scale: 1.,
            rotate: 0,
            tx: 0.,
            ty: 0.,
        }
    }
}

impl Transform {
    /// `zoomBy`.
    pub fn zoom_by(&mut self, factor: f32) {
        self.scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
    }

    /// `zoomAtPointer`: zooms keeping the point under `(mx, my)` (relative
    /// to the viewer) fixed, for a viewer `width` by `height`.
    pub fn zoom_at(&mut self, mx: f32, my: f32, width: f32, height: f32, factor: f32) {
        let (cx, cy) = (width / 2., height / 2.);
        let old = self.scale;
        let new = (old * factor).clamp(MIN_SCALE, MAX_SCALE);
        let radians = (self.rotate as f32).to_radians();
        let (cos, sin) = (radians.cos(), radians.sin());
        let vx = mx - cx - self.tx;
        let vy = my - cy - self.ty;
        let ux = (vx * cos + vy * sin) / old;
        let uy = (-vx * sin + vy * cos) / old;
        let next_vx = (ux * cos - uy * sin) * new;
        let next_vy = (ux * sin + uy * cos) * new;
        self.scale = new;
        self.tx = mx - cx - next_vx;
        self.ty = my - cy - next_vy;
    }

    /// `rotateClockwise`.
    pub fn rotate_clockwise(&mut self) {
        self.rotate = (self.rotate + 90) % 360;
    }

    /// `rotateCounterClockwise`.
    pub fn rotate_counter_clockwise(&mut self) {
        self.rotate = (self.rotate - 90 + 360) % 360;
    }

    /// Quarter turns clockwise, `0..4`.
    pub fn quarter_turns(&self) -> u8 {
        ((self.rotate / 90).rem_euclid(4)) as u8
    }
}

/// `resolveActualSizeScale`: the scale at which the image's pixels map one
/// to one, given its natural size and the box it is laid out in (0 when
/// either is unknown).
pub fn actual_size_scale(natural: (f32, f32), laid_out: (f32, f32)) -> f32 {
    let (nw, nh) = natural;
    if nw <= 0. || nh <= 0. {
        return 0.;
    }
    let rendered = laid_out.0.min(laid_out.1 * nw / nh);
    if rendered > 0. {
        nw / rendered
    } else {
        0.
    }
}

/// The scale factor fitting `natural` inside `max`, or `None` when either is
/// empty.
fn fit_factor(natural: (f32, f32), max: (f32, f32)) -> Option<f32> {
    let (nw, nh) = natural;
    (nw > 0. && nh > 0. && max.0 > 0. && max.1 > 0.).then(|| (max.0 / nw).min(max.1 / nh))
}

/// The size an image of `natural` pixels takes in a `max` box
/// (`max-h-full max-w-full object-contain`): it never grows.
pub fn contain_size(natural: (f32, f32), max: (f32, f32)) -> (f32, f32) {
    fit_factor(natural, max).map_or((0., 0.), |f| {
        let factor = f.min(1.);
        (natural.0 * factor, natural.1 * factor)
    })
}

/// `object-contain` in a `size-full` box (the interim placeholder): the
/// largest size of `natural`'s aspect inside `max`, growing if needed.
pub fn contain_fit(natural: (f32, f32), max: (f32, f32)) -> (f32, f32) {
    fit_factor(natural, max).map_or((0., 0.), |f| (natural.0 * f, natural.1 * f))
}

/// `toFullSizeImageUrl`: a VRChat `/image/file_x/N/size` URL as its
/// `/file/file_x/N/file` original.
pub fn to_full_size_url(url: &str) -> String {
    const MARK: &str = "/image/file_";
    let mut from = 0;
    while let Some(found) = url[from..].find(MARK) {
        let start = from + found;
        if let Some((end, id, version)) = parse_thumbnail(&url[start..]) {
            return format!(
                "{}/file/{id}/{version}/file{}",
                &url[..start],
                &url[start + end..]
            );
        }
        from = start + 1;
    }
    url.to_string()
}

/// `/image/(file_[^/?#]+)/(\d+)/\d+/?` followed by `?`, `#` or the end:
/// the match's length, the file id and the version.
fn parse_thumbnail(text: &str) -> Option<(usize, &str, &str)> {
    let rest = text.strip_prefix("/image/")?;
    let id_end = rest.find(['/', '?', '#'])?;
    let id = &rest[..id_end];
    if rest.as_bytes()[id_end] != b'/' {
        return None;
    }
    let after_id = &rest[id_end + 1..];
    let (version, after_version) = digits(after_id)?;
    let after_version = after_version.strip_prefix('/')?;
    let (_, after_size) = digits(after_version)?;
    let after_size = after_size.strip_prefix('/').unwrap_or(after_size);
    if !(after_size.is_empty() || after_size.starts_with(['?', '#'])) {
        return None;
    }
    Some((text.len() - after_size.len(), id, version))
}

fn digits(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

/// `sanitizeFileName`.
fn sanitize_file_name(value: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for c in value.chars() {
        if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            if !in_run {
                out.push('_');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out.trim().to_string()
}

/// `ensureImageExtension`.
fn ensure_image_extension(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let has_extension = name
        .rsplit_once('.')
        .is_some_and(|(_, ext)| !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()));
    if has_extension {
        name.to_string()
    } else {
        format!("{name}.png")
    }
}

/// `extractFileId`: `file_[0-9A-Za-z-]+`.
fn extract_file_id(text: &str) -> String {
    let mut from = 0;
    while let Some(found) = text[from..].find("file_") {
        let start = from + found;
        let id: String = text[start + 5..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        if !id.is_empty() {
            return format!("file_{id}");
        }
        from = start + 1;
    }
    String::new()
}

/// `decodeURIComponent`, leaving malformed escapes alone.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(byte) = hex {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `getUrlFileName`.
fn url_file_name(url: &str) -> String {
    if url.is_empty() || url.starts_with("data:") {
        return String::new();
    }
    let path = url.split(['?', '#']).next().unwrap_or("");
    let path = match path.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map_or("", |(_, p)| p),
        None => path,
    };
    percent_decode(path.rsplit('/').next().unwrap_or(""))
}

/// `deriveImageFileName`.
pub fn derive_file_name(file_name: &str, url: &str, source_path: &str) -> String {
    let explicit = ensure_image_extension(&sanitize_file_name(file_name));
    if !explicit.is_empty() {
        return explicit;
    }
    let id = extract_file_id(url);
    if !id.is_empty() {
        return format!("{id}.png");
    }
    let from_url = ensure_image_extension(&sanitize_file_name(&url_file_name(url)));
    if !from_url.is_empty() {
        return from_url;
    }
    let from_path = ensure_image_extension(&sanitize_file_name(
        source_path.rsplit(['/', '\\']).next().unwrap_or(""),
    ));
    if from_path.is_empty() {
        "image.png".to_string()
    } else {
        from_path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_a_thumbnail_url_to_its_full_size_file_url() {
        assert_eq!(
            to_full_size_url("https://api.vrchat.cloud/api/1/image/file_abc-123/7/256?etag=1"),
            "https://api.vrchat.cloud/api/1/file/file_abc-123/7/file?etag=1"
        );
        assert_eq!(
            to_full_size_url("https://example.com/image.png"),
            "https://example.com/image.png"
        );
        assert_eq!(
            to_full_size_url("https://x/api/1/image/file_a/3/512/"),
            "https://x/api/1/file/file_a/3/file"
        );
        assert_eq!(
            to_full_size_url("https://x/api/1/image/file_a/3/512/extra"),
            "https://x/api/1/image/file_a/3/512/extra"
        );
    }

    #[test]
    fn prefers_and_sanitizes_an_explicit_file_name() {
        assert_eq!(
            derive_file_name(" folder/bad:name ", "https://example.com/ignored.jpg", ""),
            "folder_bad_name.png"
        );
        assert_eq!(
            derive_file_name("already.webp", "https://example.com/ignored.jpg", ""),
            "already.webp"
        );
    }

    #[test]
    fn uses_a_file_id_before_url_and_path_fallbacks() {
        assert_eq!(
            derive_file_name(
                "",
                "https://api.vrchat.cloud/api/1/file/file_abc-123/7/file",
                "C:\\screenshots\\fallback.png"
            ),
            "file_abc-123.png"
        );
    }

    #[test]
    fn decodes_an_ordinary_url_name_and_falls_back_to_the_path() {
        assert_eq!(
            derive_file_name(
                "",
                "https://example.com/photos/photo%20one.jpg?size=large",
                ""
            ),
            "photo one.jpg"
        );
        assert_eq!(
            derive_file_name("", "data:image/png;base64,AAAA", "C:\\screenshots\\capture"),
            "capture.png"
        );
        assert_eq!(derive_file_name("", "", ""), "image.png");
    }

    #[test]
    fn zoom_is_clamped_and_keeps_the_pointer_fixed() {
        let mut t = Transform::default();
        t.zoom_by(100.);
        assert_eq!(t.scale, MAX_SCALE);
        t.zoom_by(0.00001);
        assert_eq!(t.scale, MIN_SCALE);

        let mut t = Transform::default();
        // The centre stays put.
        t.zoom_at(200., 100., 400., 200., 2.);
        assert!((t.tx).abs() < 1e-4 && (t.ty).abs() < 1e-4);
        // A corner point stays under the pointer.
        let mut t = Transform::default();
        t.zoom_at(300., 50., 400., 200., 2.);
        assert!((t.tx - (-100.)).abs() < 1e-3);
        assert!((t.ty - 50.).abs() < 1e-3);
    }

    #[test]
    fn rotation_wraps_and_counts_quarter_turns() {
        let mut t = Transform::default();
        t.rotate_counter_clockwise();
        assert_eq!((t.rotate, t.quarter_turns()), (270, 3));
        t.rotate_clockwise();
        t.rotate_clockwise();
        assert_eq!((t.rotate, t.quarter_turns()), (90, 1));
    }

    #[test]
    fn actual_size_and_contain_fit() {
        assert_eq!(contain_size((2000., 1000.), (1000., 1000.)), (1000., 500.));
        assert_eq!(contain_size((100., 50.), (1000., 1000.)), (100., 50.));
        assert_eq!(contain_fit((100., 50.), (1000., 1000.)), (1000., 500.));
        assert_eq!(actual_size_scale((2000., 1000.), (1000., 500.)), 2.);
        assert_eq!(actual_size_scale((0., 0.), (1., 1.)), 0.);
    }
}
