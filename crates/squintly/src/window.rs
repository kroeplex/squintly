//! Finding a device's display window: a light panel framed by a dark bezel.
//!
//! Each side of the window is a straight edge, light on the inside and dark
//! on the outside. The search finds the image's strongest such edges, tries
//! them four at a time as top, right, bottom and left, and keeps the outline
//! whose sides best read as light-inside, dark-outside. Nothing has to be
//! found in a fixed order, and glare or a reflection that breaks up part of
//! the frame weakens one side's score rather than losing the window.

use image::GrayImage;
use imageproc::edges::canny;
use imageproc::gradients::{horizontal_sobel, vertical_sobel};

use crate::geometry::{Line, Point};
use crate::rectify::bilinear;

/// A display window: its corners, clockwise from top-left, in image pixels.
#[derive(Clone, Debug)]
pub struct Window {
    pub corners: [Point; 4],

    /// How clearly the outline reads as a light window in a dark frame, from
    /// -1 to 1. See [`edge_support`].
    pub support: f64,
}

/// The smallest and largest window considered, as fractions of the image's
/// area.
const AREA_RANGE: (f64, f64) = (0.03, 0.8);

/// The fraction of each side, at each end, left out of its score. Windows
/// have rounded corners.
const CORNER_MARGIN: f64 = 0.12;

/// The contrast across a side, in gray levels, that counts as fully there.
const EDGE_CONTRAST: f64 = 60.0;

/// How far from a side its contrast is sampled, as a fraction of the window's
/// size (the square root of its area).
const DEPTH_FRACTION: f64 = 0.02;

/// The least support any one side of a window may have.
const MIN_SIDE_SUPPORT: f64 = 0.25;

/// How many of the strongest edges facing each way are tried as that side.
const EDGES_PER_SIDE: usize = 30;

fn polygon_area(points: &[Point]) -> f64 {
    let n = points.len();
    let twice: f64 = (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    twice.abs() / 2.0
}

/// A straight edge with a light side: the unit `normal` points from dark to
/// light, and the edge lies along the points `p` with `p · normal = r`.
#[derive(Clone, Copy, Debug)]
struct Edge {
    normal: Point,
    r: f64,
    votes: u32,
}

impl Edge {
    fn line(self) -> Line {
        Line {
            origin: Point::new(self.normal.x * self.r, self.normal.y * self.r),
            direction: Point::new(-self.normal.y, self.normal.x),
        }
    }

    /// Which side of a window this edge could be, by which way its light side
    /// faces: 0 top (light below), 1 right, 2 bottom, 3 left.
    fn side(self) -> usize {
        let degrees = self
            .normal
            .y
            .atan2(self.normal.x)
            .to_degrees()
            .rem_euclid(360.0);
        match degrees {
            d if (45.0..135.0).contains(&d) => 0,
            d if (135.0..225.0).contains(&d) => 1,
            d if (225.0..315.0).contains(&d) => 2,
            _ => 3,
        }
    }

    /// Whether `p` is on this edge's light side.
    fn lights(self, p: Point) -> bool {
        p.x * self.normal.x + p.y * self.normal.y > self.r
    }
}

/// The strongest straight edges in `gray`, from a Hough transform in which
/// each edge pixel votes only for lines whose light side matches its own
/// gradient, so an edge's two sides are told apart.
fn oriented_edges(gray: &GrayImage) -> Vec<Edge> {
    const ANGLE_BINS: usize = 360;
    const ANGLE_SPREAD: i64 = 2;
    const SUPPRESSION_ANGLE: i64 = 4;
    const SUPPRESSION_R: i64 = 6;
    const MAX_EDGES: usize = 400;
    let (width, height) = gray.dimensions();
    let r_max = f64::from(width).hypot(f64::from(height)).ceil() as i64;
    let r_bins = (2 * r_max + 1) as usize;
    let edges = canny(gray, 15.0, 40.0);
    let gx = horizontal_sobel(gray);
    let gy = vertical_sobel(gray);
    let trig: Vec<(f64, f64)> = (0..ANGLE_BINS)
        .map(|a| {
            let (sin, cos) = (a as f64).to_radians().sin_cos();
            (cos, sin)
        })
        .collect();
    let mut accumulator = vec![0u32; ANGLE_BINS * r_bins];
    for (x, y, pixel) in edges.enumerate_pixels() {
        if pixel.0[0] == 0 {
            continue;
        }
        let dx = f64::from(gx.get_pixel(x, y).0[0]);
        let dy = f64::from(gy.get_pixel(x, y).0[0]);
        let angle = dy.atan2(dx).to_degrees().rem_euclid(360.0).round() as i64;
        for spread in -ANGLE_SPREAD..=ANGLE_SPREAD {
            let a = (angle + spread).rem_euclid(ANGLE_BINS as i64) as usize;
            let (cos, sin) = trig[a];
            let r = (f64::from(x) * cos + f64::from(y) * sin).round() as i64;
            accumulator[a * r_bins + (r + r_max) as usize] += 1;
        }
    }
    let votes = |a: i64, r: i64| -> u32 {
        let a = a.rem_euclid(ANGLE_BINS as i64) as usize;
        usize::try_from(r + r_max)
            .ok()
            .filter(|&r| r < r_bins)
            .map_or(0, |r| accumulator[a * r_bins + r])
    };
    let vote_floor = width.max(height) / 20;
    let mut peaks = Vec::new();
    for a in 0..ANGLE_BINS as i64 {
        for r in -r_max..=r_max {
            let v = votes(a, r);
            if v < vote_floor {
                continue;
            }

            // Ties go to the first in scan order, so a plateau yields one peak.
            let is_peak = (-SUPPRESSION_ANGLE..=SUPPRESSION_ANGLE).all(|da| {
                (-SUPPRESSION_R..=SUPPRESSION_R).all(|dr| {
                    let w = votes(a + da, r + dr);
                    w < v || (w == v && (da, dr) <= (0, 0))
                })
            });
            if is_peak {
                let (cos, sin) = trig[a as usize];
                peaks.push(Edge {
                    normal: Point::new(cos, sin),
                    r: r as f64,
                    votes: v,
                });
            }
        }
    }
    peaks.sort_by_key(|e| std::cmp::Reverse(e.votes));
    peaks.truncate(MAX_EDGES);
    peaks
}

/// How strongly the side from `a` to `b` of a clockwise outline reads as a
/// light inside against a dark outside, from -1 to 1: the mean along the side
/// of the darkest inside sample less the lightest outside one, in units of
/// `EDGE_CONTRAST`. Inside is sampled `depth` and three times `depth` in, so a
/// thin light rim with dark behind it doesn't pass; outside, `depth` and twice
/// that out. Points off the image score 0.
fn side_support(gray: &GrayImage, a: Point, b: Point, depth: f64) -> f64 {
    const STEPS: usize = 40;
    let length = a.distance(b);

    // Clockwise with y down, the inside is to the right of a → b.
    let normal = Point::new(-(b.y - a.y) / length, (b.x - a.x) / length);
    let total: f64 = (0..STEPS)
        .map(|s| {
            let t = CORNER_MARGIN + (1.0 - 2.0 * CORNER_MARGIN) * s as f64 / (STEPS - 1) as f64;
            let p = a.lerp(b, t);
            let at = |k: f64| bilinear(gray, Point::new(p.x + normal.x * k, p.y + normal.y * k));
            let inside = at(depth).zip(at(3.0 * depth)).map(|(x, y)| x.min(y));
            let outside = at(-depth).zip(at(-2.0 * depth)).map(|(x, y)| x.max(y));
            inside.zip(outside).map_or(0.0, |(inside, outside)| {
                ((inside - outside) / EDGE_CONTRAST).clamp(-1.0, 1.0)
            })
        })
        .sum();
    total / STEPS as f64
}

/// How strongly the clockwise outline `corners` reads as a light window in a
/// dark frame: the mean of its sides' [`side_support`], or -1 if any side
/// scores below `MIN_SIDE_SUPPORT`.
pub fn edge_support(gray: &GrayImage, corners: &[Point; 4]) -> f64 {
    let depth = DEPTH_FRACTION * polygon_area(corners).sqrt();
    let sides: Vec<f64> = (0..4)
        .map(|i| side_support(gray, corners[i], corners[(i + 1) % 4], depth))
        .collect();
    if sides.iter().any(|&s| s < MIN_SIDE_SUPPORT) {
        -1.0
    } else {
        sides.iter().sum::<f64>() / 4.0
    }
}

/// The best-supported display window in `gray`, if any outline of its strong
/// edges has every side supported.
pub fn find_window(gray: &GrayImage) -> Option<Window> {
    let image_area = f64::from(gray.width()) * f64::from(gray.height());
    let edges = oriented_edges(gray);
    let by_side: Vec<Vec<Edge>> = (0..4)
        .map(|side| {
            edges
                .iter()
                .filter(|e| e.side() == side)
                .take(EDGES_PER_SIDE)
                .copied()
                .collect()
        })
        .collect();
    let mut best: Option<Window> = None;
    for left in &by_side[3] {
        for right in &by_side[1] {
            for top in &by_side[0] {
                let (Some(top_left), Some(top_right)) = (
                    left.line().intersect(top.line()),
                    top.line().intersect(right.line()),
                ) else {
                    continue;
                };

                // Score the top side first and skip the bottoms if even three
                // perfect sides couldn't lift this one past the best so far.
                // Until the bottom is known, the top's length stands in for
                // the window's size.
                let top_support = side_support(
                    gray,
                    top_left,
                    top_right,
                    DEPTH_FRACTION * top_left.distance(top_right),
                );
                let ceiling = (top_support + 3.0) / 4.0;
                if top_support < MIN_SIDE_SUPPORT
                    || best.as_ref().is_some_and(|w| ceiling <= w.support)
                {
                    continue;
                }
                for bottom in &by_side[2] {
                    let (Some(bottom_right), Some(bottom_left)) = (
                        right.line().intersect(bottom.line()),
                        bottom.line().intersect(left.line()),
                    ) else {
                        continue;
                    };
                    let corners = [top_left, top_right, bottom_right, bottom_left];
                    let area = polygon_area(&corners) / image_area;
                    let centroid = Point::new(
                        corners.iter().map(|p| p.x).sum::<f64>() / 4.0,
                        corners.iter().map(|p| p.y).sum::<f64>() / 4.0,
                    );
                    let faces_inward = [top, right, bottom, left]
                        .iter()
                        .all(|e| e.lights(centroid));
                    if !faces_inward || area < AREA_RANGE.0 || area > AREA_RANGE.1 {
                        continue;
                    }
                    let support = edge_support(gray, &corners);
                    if best.as_ref().is_none_or(|w| support > w.support) {
                        best = Some(Window { corners, support });
                    }
                }
            }
        }
    }
    best
}
