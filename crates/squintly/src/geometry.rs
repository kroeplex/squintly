//! Points, lines and homographies in the plane.

use nalgebra::{Matrix2, Matrix3, SMatrix, SVector, Vector2, Vector3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    pub fn lerp(self, other: Self, t: f64) -> Self {
        Self::new(
            self.x + (other.x - self.x) * t,
            self.y + (other.y - self.y) * t,
        )
    }
}

/// An infinite line, as a point on it and a direction along it.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub origin: Point,
    pub direction: Point,
}

impl Line {
    /// Where two lines cross, or `None` if they are parallel.
    pub fn intersect(self, other: Self) -> Option<Point> {
        let a = Matrix2::new(
            self.direction.x,
            -other.direction.x,
            self.direction.y,
            -other.direction.y,
        );
        let b = Vector2::new(
            other.origin.x - self.origin.x,
            other.origin.y - self.origin.y,
        );
        a.lu().solve(&b).map(|t| {
            Point::new(
                self.origin.x + self.direction.x * t[0],
                self.origin.y + self.direction.y * t[0],
            )
        })
    }
}

/// A projective map of the plane, such as the one from a flat display to its
/// image in a photo.
#[derive(Clone, Copy, Debug)]
pub struct Homography(Matrix3<f64>);

impl Homography {
    /// The homography taking each of `from` to the matching point of `to`, or
    /// `None` when three of the points are collinear.
    pub fn from_quads(from: [Point; 4], to: [Point; 4]) -> Option<Self> {
        let mut a = SMatrix::<f64, 8, 8>::zeros();
        let mut b = SVector::<f64, 8>::zeros();
        for (i, (p, q)) in from.iter().zip(to.iter()).enumerate() {
            let r = 2 * i;
            a.row_mut(r)
                .copy_from_slice(&[p.x, p.y, 1.0, 0.0, 0.0, 0.0, -q.x * p.x, -q.x * p.y]);
            a.row_mut(r + 1).copy_from_slice(&[
                0.0,
                0.0,
                0.0,
                p.x,
                p.y,
                1.0,
                -q.y * p.x,
                -q.y * p.y,
            ]);
            b[r] = q.x;
            b[r + 1] = q.y;
        }
        a.lu().solve(&b).map(|h| {
            Self(Matrix3::new(
                h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], 1.0,
            ))
        })
    }

    pub fn apply(&self, p: Point) -> Point {
        let v = self.0 * Vector3::new(p.x, p.y, 1.0);
        Point::new(v.x / v.z, v.y / v.z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(from: Point, to: Point) -> Line {
        Line {
            origin: from,
            direction: Point::new(to.x - from.x, to.y - from.y),
        }
    }

    #[test]
    fn lines_intersect_where_they_cross() {
        let crossing = line(Point::new(0.0, 2.0), Point::new(1.0, 2.0))
            .intersect(line(Point::new(7.0, 0.0), Point::new(7.0, 1.0)))
            .unwrap();
        assert!(crossing.distance(Point::new(7.0, 2.0)) < 1e-9);
    }

    #[test]
    fn parallel_lines_do_not_intersect() {
        let a = line(Point::new(0.0, 0.0), Point::new(1.0, 1.0));
        let b = line(Point::new(0.0, 1.0), Point::new(1.0, 2.0));
        assert!(a.intersect(b).is_none());
    }

    #[test]
    fn homography_maps_corners_and_keeps_lines_straight() {
        let from = [
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 5.0),
            Point::new(0.0, 5.0),
        ];
        let to = [
            Point::new(3.0, 4.0),
            Point::new(90.0, 12.0),
            Point::new(80.0, 60.0),
            Point::new(1.0, 50.0),
        ];
        let h = Homography::from_quads(from, to).unwrap();
        for (p, q) in from.iter().zip(to.iter()) {
            assert!(h.apply(*p).distance(*q) < 1e-9);
        }

        // The rectangle's center lies on both diagonals, so its image is where
        // the image's diagonals cross.
        let diagonals = line(to[0], to[2]).intersect(line(to[1], to[3])).unwrap();
        assert!(h.apply(Point::new(5.0, 2.5)).distance(diagonals) < 1e-9);
    }

    #[test]
    fn homography_needs_four_points_in_general_position() {
        let collinear = [
            Point::new(0.0, 0.0),
            Point::new(1.0, 0.0),
            Point::new(2.0, 0.0),
            Point::new(0.0, 1.0),
        ];
        assert!(Homography::from_quads(collinear, collinear).is_none());
    }
}
