//! `imageCropUtils.ts`: the crop frame's pure geometry (resizing, rotation,
//! the keep-inside-the-image constraints and the crop rectangle), with
//! `imageCropUtils.test.ts`'s cases.

pub const CROP_ROTATION_GUTTER: f64 = 44.;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// react-easy-crop's `Area`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropRect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

/// `CropResizeAxis`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// JavaScript's `Math.round` (halves round up).
fn js_round(v: f64) -> i64 {
    (v + 0.5).floor() as i64
}

/// `normalizeRotation`: 0 up to 360.
pub fn normalize_rotation(rotation: f64) -> f64 {
    ((rotation % 360.) + 360.) % 360.
}

/// `normalizeSignedRotation`: -180 up to 180.
pub fn normalize_signed_rotation(rotation: f64) -> f64 {
    let normalized = normalize_rotation(rotation);
    if normalized > 180. {
        normalized - 360.
    } else {
        normalized
    }
}

/// `getContinuousRotationDeltaDegrees`: the turn between two `atan2`
/// angles, unwrapped across the +-180 boundary.
pub fn continuous_rotation_delta_degrees(previous_radians: f64, current_radians: f64) -> f64 {
    let delta = (current_radians - previous_radians) * 180. / std::f64::consts::PI;
    if delta > 180. {
        delta - 360.
    } else if delta < -180. {
        delta + 360.
    } else {
        delta
    }
}

fn clamp_crop_width(width: f64, bounds: Size, aspect: f64, min_short_edge: f64) -> Size {
    let max_width = bounds.width.min(bounds.height * aspect);
    let min_width = max_width.min(if aspect >= 1. {
        min_short_edge * aspect
    } else {
        min_short_edge
    });
    let clamped = min_width.max(max_width.min(width));
    Size {
        width: clamped,
        height: clamped / aspect,
    }
}

/// `resizeCropSize`: an edge dragged `outward_delta` px (both sides move).
pub fn resize_crop_size(
    start: Size,
    axis: Axis,
    outward_delta: f64,
    bounds: Size,
    aspect: f64,
    min_short_edge: f64,
) -> Size {
    if bounds.width <= 0. || bounds.height <= 0. || aspect <= 0. {
        return start;
    }
    match axis {
        Axis::Horizontal => clamp_crop_width(
            start.width + outward_delta * 2.,
            bounds,
            aspect,
            min_short_edge,
        ),
        Axis::Vertical => clamp_crop_width(
            (start.height + outward_delta * 2.) * aspect,
            bounds,
            aspect,
            min_short_edge,
        ),
    }
}

/// `resizeCropSizeFromCorner`: a corner dragged along the crop diagonal.
pub fn resize_crop_size_from_corner(
    start: Size,
    pointer_delta: Point,
    corner_direction: Point,
    bounds: Size,
    aspect: f64,
    min_short_edge: f64,
) -> Size {
    if bounds.width <= 0. || bounds.height <= 0. || aspect <= 0. {
        return start;
    }
    let corner = Point {
        x: corner_direction.x * start.width / 2.,
        y: corner_direction.y * start.height / 2.,
    };
    let distance_squared = corner.x * corner.x + corner.y * corner.y;
    if distance_squared == 0. {
        return start;
    }
    let scale = 1. + (pointer_delta.x * corner.x + pointer_delta.y * corner.y) / distance_squared;
    clamp_crop_width(start.width * scale, bounds, aspect, min_short_edge)
}

/// `computeCropRect`: preview-space pixels back at the original's scale.
pub fn compute_crop_rect(area: Area, preview_scale: f64) -> CropRect {
    CropRect {
        x: js_round(area.x / preview_scale),
        y: js_round(area.y / preview_scale),
        width: js_round(area.width / preview_scale),
        height: js_round(area.height / preview_scale),
    }
}

/// `isNoopCrop`: the crop covers the whole image (1px of drift allowed).
pub fn is_noop_crop(rect: CropRect, img_width: i64, img_height: i64) -> bool {
    rect.x <= 1
        && rect.y <= 1
        && (rect.width - img_width).abs() <= 1
        && (rect.height - img_height).abs() <= 1
}

fn rotated_crop_half_extents(crop: Size, rotation: f64) -> Point {
    let angle = rotation * std::f64::consts::PI / 180.;
    let (abs_cos, abs_sin) = (angle.cos().abs(), angle.sin().abs());
    Point {
        x: (crop.width * abs_cos + crop.height * abs_sin) / 2.,
        y: (crop.width * abs_sin + crop.height * abs_cos) / 2.,
    }
}

/// `getRotationCoverZoom`: the zoom at which the rotated image covers the
/// crop frame.
pub fn rotation_cover_zoom(media: Size, crop: Size, rotation: f64) -> f64 {
    if media.width <= 0. || media.height <= 0. {
        return 1.;
    }
    let extents = rotated_crop_half_extents(crop, rotation);
    ((extents.x * 2.) / media.width).max((extents.y * 2.) / media.height)
}

/// `constrainCropSizeToZoom`.
pub fn constrain_crop_size_to_zoom(crop: Size, media: Size, zoom: f64, rotation: f64) -> Size {
    let cover = rotation_cover_zoom(media, crop, rotation);
    if cover <= zoom {
        return crop;
    }
    let scale = zoom / cover;
    Size {
        width: crop.width * scale,
        height: crop.height * scale,
    }
}

/// `constrainCropToImage`: the pan kept inside the rotated image's edges.
pub fn constrain_crop_to_image(
    position: Point,
    media: Size,
    crop: Size,
    zoom: f64,
    rotation: f64,
) -> Point {
    let angle = rotation * std::f64::consts::PI / 180.;
    let (cos, sin) = (angle.cos(), angle.sin());
    let extents = rotated_crop_half_extents(crop, rotation);
    let max_x = ((media.width * zoom) / 2. - extents.x).max(0.);
    let max_y = ((media.height * zoom) / 2. - extents.y).max(0.);
    let local_x = (position.x * cos + position.y * sin).clamp(-max_x, max_x);
    let local_y = (-position.x * sin + position.y * cos).clamp(-max_y, max_y);
    Point {
        x: local_x * cos - local_y * sin,
        y: local_x * sin + local_y * cos,
    }
}

/// react-easy-crop's `getCropSize` for an unrotated image: the largest
/// frame of `aspect` inside the displayed image and the container.
pub fn initial_crop_size(media: Size, container: Size, aspect: f64) -> Size {
    let fitting_width = media.width.min(container.width);
    let fitting_height = media.height.min(container.height);
    if fitting_width > fitting_height * aspect {
        Size {
            width: fitting_height * aspect,
            height: fitting_height,
        }
    } else {
        Size {
            width: fitting_width,
            height: fitting_width / aspect,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    fn size(width: f64, height: f64) -> Size {
        Size { width, height }
    }

    fn assert_size(got: Size, want: Size) {
        close(got.width, want.width);
        close(got.height, want.height);
    }

    #[test]
    fn unwraps_the_atan2_boundary_both_ways() {
        let deg = |d: f64| d * std::f64::consts::PI / 180.;
        close(continuous_rotation_delta_degrees(deg(179.), deg(-179.)), 2.);
        close(
            continuous_rotation_delta_degrees(deg(-179.), deg(179.)),
            -2.,
        );
    }

    #[test]
    fn resizes_from_edges_keeping_the_aspect() {
        let bounds = size(500., 300.);
        assert_size(
            resize_crop_size(size(200., 100.), Axis::Horizontal, 25., bounds, 2., 50.),
            size(250., 125.),
        );
        assert_size(
            resize_crop_size(size(200., 100.), Axis::Vertical, -20., bounds, 2., 50.),
            size(120., 60.),
        );
    }

    #[test]
    fn resizes_from_a_corner_along_the_diagonal() {
        let got = resize_crop_size_from_corner(
            size(200., 100.),
            Point { x: 25., y: 12.5 },
            Point { x: 1., y: 1. },
            size(500., 300.),
            2.,
            50.,
        );
        assert_size(got, size(250., 125.));
    }

    #[test]
    fn clamps_the_crop_to_its_container_and_minimum_short_edge() {
        let bounds = size(320., 180.);
        let aspect = 16. / 9.;
        assert_size(
            resize_crop_size(
                size(240., 135.),
                Axis::Horizontal,
                100.,
                bounds,
                aspect,
                54.,
            ),
            size(320., 180.),
        );
        assert_size(
            resize_crop_size(size(240., 135.), Axis::Vertical, -100., bounds, aspect, 54.),
            size(96., 54.),
        );
    }

    #[test]
    fn crop_rect_maps_back_to_the_original() {
        let area = |x, y, width, height| Area {
            x,
            y,
            width,
            height,
        };
        let rect = |x, y, width, height| CropRect {
            x,
            y,
            width,
            height,
        };
        assert_eq!(
            compute_crop_rect(area(10., 20., 300., 200.), 1.),
            rect(10, 20, 300, 200)
        );
        assert_eq!(
            compute_crop_rect(area(50., 100., 200., 150.), 0.25),
            rect(200, 400, 800, 600)
        );
        assert_eq!(
            compute_crop_rect(area(3., 3., 10., 10.), 0.3),
            rect(10, 10, 33, 33)
        );
    }

    #[test]
    fn noop_crops() {
        let rect = |x, y, width, height| CropRect {
            x,
            y,
            width,
            height,
        };
        assert!(is_noop_crop(rect(0, 0, 1920, 1080), 1920, 1080));
        assert!(is_noop_crop(rect(1, 1, 1921, 1079), 1920, 1080));
        assert!(!is_noop_crop(rect(100, 0, 1820, 1080), 1920, 1080));
        assert!(!is_noop_crop(rect(0, 0, 960, 540), 1920, 1080));
    }

    #[test]
    fn dragging_an_edge_outward_does_not_enlarge_the_minimum_zoom() {
        let media = size(300., 400.);
        let resized = resize_crop_size(
            size(200., 200.),
            Axis::Horizontal,
            100.,
            size(700., 400.),
            1.,
            56.,
        );
        close(rotation_cover_zoom(media, resized, 0.), 4. / 3.);
        assert_size(
            constrain_crop_size_to_zoom(resized, media, 1., 0.),
            size(300., 300.),
        );
    }

    #[test]
    fn a_square_image_needs_root_two_zoom_at_45_degrees() {
        close(
            rotation_cover_zoom(size(200., 200.), size(200., 200.), 45.),
            std::f64::consts::SQRT_2,
        );
    }

    #[test]
    fn crop_movement_stays_inside_the_rotated_image() {
        let position = constrain_crop_to_image(
            Point { x: 200., y: 0. },
            size(400., 300.),
            size(200., 100.),
            1.,
            45.,
        );
        let angle = std::f64::consts::PI / 4.;
        let local_x = position.x * angle.cos() + position.y * angle.sin();
        let local_y = -position.x * angle.sin() + position.y * angle.cos();
        let extent = (200. + 100.) / std::f64::consts::SQRT_2 / 2.;
        assert!(local_x.abs() + extent <= 200. + 1e-9);
        assert!(local_y.abs() + extent <= 150. + 1e-9);
    }

    #[test]
    fn rotations_normalize() {
        close(normalize_rotation(-90.), 270.);
        close(normalize_signed_rotation(270.), -90.);
        close(normalize_signed_rotation(180.), 180.);
    }

    #[test]
    fn the_initial_frame_fits_the_image_and_container() {
        assert_size(
            initial_crop_size(size(400., 300.), size(700., 250.), 4. / 3.),
            size(250. * 4. / 3., 250.),
        );
        assert_size(
            initial_crop_size(size(400., 200.), size(700., 250.), 4. / 3.),
            size(200. * 4. / 3., 200.),
        );
        assert_size(
            initial_crop_size(size(300., 400.), size(700., 500.), 4. / 3.),
            size(300., 225.),
        );
    }
}
