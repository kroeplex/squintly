//! Resampling a quadrilateral of a photo into a head-on rectangle.

use image::{GrayImage, Luma};

use crate::geometry::{Homography, Point};

/// `gray`'s value at `p` by bilinear interpolation, or `None` off the image.
pub fn bilinear(gray: &GrayImage, p: Point) -> Option<f64> {
    let (width, height) = (f64::from(gray.width()), f64::from(gray.height()));
    let on_image = p.x >= 0.0 && p.y >= 0.0 && p.x <= width - 1.0 && p.y <= height - 1.0;
    on_image.then(|| {
        let (x0, y0) = (p.x.floor(), p.y.floor());
        let (fx, fy) = (p.x - x0, p.y - y0);
        let at = |x: f64, y: f64| {
            let x = x.min(width - 1.0) as u32;
            let y = y.min(height - 1.0) as u32;
            f64::from(gray.get_pixel(x, y).0[0])
        };
        let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1.0, y0) * fx;
        let bottom = at(x0, y0 + 1.0) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0) * fx;
        top * (1.0 - fy) + bottom * fy
    })
}

/// The `width` × `height` image whose corners are `corners` (clockwise from
/// top-left) in `gray`. Pixels that fall off `gray` are black.
pub fn rectify(
    gray: &GrayImage,
    corners: [Point; 4],
    width: u32,
    height: u32,
) -> Option<GrayImage> {
    let (w, h) = (f64::from(width), f64::from(height));
    let target = [
        Point::new(0.0, 0.0),
        Point::new(w, 0.0),
        Point::new(w, h),
        Point::new(0.0, h),
    ];
    let to_photo = Homography::from_quads(target, corners)?;
    Some(GrayImage::from_fn(width, height, |x, y| {
        let p = to_photo.apply(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
        let value = bilinear(gray, Point::new(p.x - 0.5, p.y - 0.5)).unwrap_or(0.0);
        Luma([value.round() as u8])
    }))
}
