//! Seven-segment digits: where each segment lies, and what lit patterns mean.

use crate::geometry::Point;
use crate::profile::Rect;

/// The segments, in the conventional order: a (top), b (upper right),
/// c (lower right), d (bottom), e (lower left), f (upper left), g (middle).
pub const SEGMENTS: usize = 7;

/// A set of lit segments, bit `i` for segment `i` in [`SEGMENTS`] order.
pub type Pattern = u8;

const A: Pattern = 1;
const B: Pattern = 1 << 1;
const C: Pattern = 1 << 2;
const D: Pattern = 1 << 3;
const E: Pattern = 1 << 4;
const F: Pattern = 1 << 5;
const G: Pattern = 1 << 6;

/// Every pattern that reads as a digit, including the variants displays
/// differ on: a 6 or 9 with or without its tail, and a 7 with or without its
/// upper-left segment.
const DIGITS: [(Pattern, u32); 13] = [
    (A | B | C | D | E | F, 0),
    (B | C, 1),
    (A | B | D | E | G, 2),
    (A | B | C | D | G, 3),
    (B | C | F | G, 4),
    (A | C | D | F | G, 5),
    (A | C | D | E | F | G, 6),
    (C | D | E | F | G, 6),
    (A | B | C, 7),
    (A | B | C | F, 7),
    (A | B | C | D | E | F | G, 8),
    (A | B | C | D | F | G, 9),
    (A | B | C | F | G, 9),
];

/// What a lit pattern shows: `Some(None)` for a blank digit, `Some(Some(n))`
/// for the digit `n`, and `None` for a pattern that isn't a digit.
pub fn decode(pattern: Pattern) -> Option<Option<u32>> {
    if pattern == 0 {
        Some(None)
    } else {
        DIGITS
            .iter()
            .find(|(p, _)| *p == pattern)
            .map(|&(_, digit)| Some(digit))
    }
}

/// The centerline of each segment of the digit in `cell`, as end points.
pub fn segment_lines(cell: &Rect, stroke: f64) -> [(Point, Point); SEGMENTS] {
    let (l, t, r, b) = (cell.left, cell.top, cell.right, cell.bottom);
    let m = (t + b) / 2.0;
    let h = stroke / 2.0;
    let p = Point::new;
    [
        (p(l + stroke, t + h), p(r - stroke, t + h)),
        (p(r - h, t + stroke), p(r - h, m - h)),
        (p(r - h, m + h), p(r - h, b - stroke)),
        (p(l + stroke, b - h), p(r - stroke, b - h)),
        (p(l + h, m + h), p(l + h, b - stroke)),
        (p(l + h, t + stroke), p(l + h, m - h)),
        (p(l + stroke, m), p(r - stroke, m)),
    ]
}

/// Points in the two enclosed gaps of the digit in `cell` (inside the loops of
/// an 8), which no segment ever covers.
pub fn background_points(cell: &Rect, stroke: f64) -> Vec<Point> {
    let cx = (cell.left + cell.right) / 2.0;
    let m = (cell.top + cell.bottom) / 2.0;
    let spread_x = (cell.width() / 2.0 - 1.5 * stroke).max(0.0) * 0.5;
    let spread_y = (cell.height() / 4.0 - stroke).max(0.0) * 0.5;
    [(cell.top + m) / 2.0, (m + cell.bottom) / 2.0]
        .into_iter()
        .flat_map(|cy| {
            [-1.0, 0.0, 1.0].into_iter().flat_map(move |i| {
                [-1.0, 0.0, 1.0]
                    .into_iter()
                    .map(move |j| Point::new(cx + i * spread_x, cy + j * spread_y))
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pattern lighting the named segments, such as `"bc"` for a 1.
    fn lit(segments: &str) -> Pattern {
        segments.bytes().fold(0, |p, s| p | 1 << (s - b'a'))
    }

    #[test]
    fn decodes_every_digit_and_its_variants() {
        let digits = [
            ("abcdef", 0),
            ("bc", 1),
            ("abdeg", 2),
            ("abcdg", 3),
            ("bcfg", 4),
            ("acdfg", 5),
            ("acdefg", 6),
            ("cdefg", 6),
            ("abc", 7),
            ("abcf", 7),
            ("abcdefg", 8),
            ("abcdfg", 9),
            ("abcfg", 9),
        ];
        for (segments, digit) in digits {
            assert_eq!(decode(lit(segments)), Some(Some(digit)), "{segments}");
        }
    }

    #[test]
    fn blank_is_not_zero() {
        assert_eq!(decode(0), Some(None));
    }

    #[test]
    fn other_patterns_are_not_digits() {
        for segments in ["a", "ag", "bcd", "efg", "abdefg"] {
            assert_eq!(decode(lit(segments)), None, "{segments}");
        }
    }
}
