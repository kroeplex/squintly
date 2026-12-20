//! Reading a device's display from a photo, given the device's profile.

use std::collections::BTreeMap;

use image::GrayImage;
use image::imageops::{FilterType, resize};
use imageproc::filter::gaussian_blur_f32;
use serde::Serialize;

use crate::geometry::{Homography, Point};
use crate::profile::{NumberField, Profile, Rect};
use crate::rectify::{bilinear, rectify};
use crate::segments::{Pattern, SEGMENTS, background_points, decode, segment_lines};
use crate::window::find_window;

/// The size, in pixels along its longer side, a photo larger than this is
/// shrunk to before looking for the display.
const SEARCH_SIZE: u32 = 800;

/// The least [`edge_support`](crate::window::edge_support) a window needs.
const MIN_WINDOW_SUPPORT: f64 = 0.4;

/// How far, in display units, a field's digits may sit from where the profile
/// puts them. Error in the window's corners puts them up to about 16 units off
/// on the samples. A field whose best fit lands on this limit is unreadable,
/// since its true position may lie beyond it.
const MAX_SHIFT: i32 = 30;

/// The least darkness, in gray levels against the digit's own background, for
/// anything on the display to count as shown.
const MIN_CONTRAST: f64 = 15.0;

/// A field counts as shown only when its lit segments are at least this
/// fraction as dark as the display's lit segments typically are, so a shadow
/// across an empty field doesn't read as digits.
const SHOWN_FRACTION: f64 = 0.4;

/// How much brighter, in gray levels, part of a digit must be than it should
/// be for the digit to count as under glare. Glare can hide a lit segment, or
/// lift the gaps a digit's segments are judged against, and either can turn a
/// digit into another valid one, such as an 8 into a 0. So a glared digit's
/// field can't be read. See [`DigitSample::glared`] for what is compared. On
/// the samples, glare-free digits come to at most 28 levels; glare stands 60
/// or more above the gaps even on the brightest one.
const GLARE: f64 = 40.0;

/// An indicator is shown when it is darker than its surroundings by at least
/// this fraction of how dark the display's lit segments typically are. Icons
/// are partly light inside.
const INDICATOR_FRACTION: f64 = 0.25;

/// What one segment looked like.
#[derive(Clone, Copy, Debug)]
pub struct SegmentLook {
    /// How much darker than its digit's background, in gray levels.
    pub darkness: f64,
    pub lit: bool,
}

/// What one digit position looked like.
#[derive(Clone, Debug)]
pub struct DigitLook {
    /// Where the digit was read, in display units, after alignment.
    pub cell: Rect,
    pub segments: [SegmentLook; SEGMENTS],

    /// Whether glare hides part of the digit. See `GLARE`.
    pub obscured: bool,
}

/// What reading one field found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldValue {
    /// The field's digits are all blank: it isn't being shown.
    Blank,
    Number(u32),

    /// Something is or may be shown, but it can't be read as a number in the
    /// field's range.
    Unreadable,
}

/// What was seen of one field.
#[derive(Clone, Debug)]
pub struct FieldLook {
    pub value: FieldValue,
    pub stroke: f64,
    pub digits: Vec<DigitLook>,
}

impl FieldLook {
    /// The smallest rectangle holding all of the field's digits, in display
    /// units.
    pub fn bounds(&self) -> Rect {
        self.digits.iter().fold(
            Rect::new(
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ),
            |r, d| {
                Rect::new(
                    r.left.min(d.cell.left),
                    r.top.min(d.cell.top),
                    r.right.max(d.cell.right),
                    r.bottom.max(d.cell.bottom),
                )
            },
        )
    }
}

/// Everything read from one photo.
#[derive(Clone, Debug, Serialize)]
pub struct Reading {
    pub device: String,

    /// The fields read as numbers.
    pub values: BTreeMap<String, u32>,

    /// The fields that show something squintly couldn't read.
    pub unreadable: Vec<String>,

    /// Which indicators are shown.
    pub indicators: BTreeMap<String, bool>,

    /// Whether every required field was read and the values agree with each
    /// other.
    pub complete: bool,

    /// The display window's corners in the photo, clockwise from top-left.
    pub window: [Point; 4],

    /// The map from display units to the photo's pixels.
    #[serde(skip)]
    pub to_photo: Homography,

    /// What was seen of each field, by key, for drawing and debugging.
    #[serde(skip)]
    pub fields: BTreeMap<String, FieldLook>,

    /// How far the indicators were found from where the profile puts them, in
    /// display units.
    #[serde(skip)]
    pub indicator_shift: (f64, f64),

    /// The display, resampled head-on at one pixel per display unit.
    #[serde(skip)]
    pub display: GrayImage,
}

impl Reading {
    /// Where the corners of `area`, in display units, lie in the photo,
    /// clockwise from top-left.
    pub fn outline(&self, area: &Rect) -> [Point; 4] {
        [
            Point::new(area.left, area.top),
            Point::new(area.right, area.top),
            Point::new(area.right, area.bottom),
            Point::new(area.left, area.bottom),
        ]
        .map(|p| self.to_photo.apply(p))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    /// No display window was found in the photo.
    NoDisplay,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDisplay => write!(f, "no display found in the photo"),
        }
    }
}

impl std::error::Error for ReadError {}

fn mean(values: impl IntoIterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values
        .into_iter()
        .fold((0.0, 0usize), |(sum, count), v| (sum + v, count + 1));
    (count > 0).then(|| sum / count as f64)
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// Samples of `flat` spread along the middle of the segment from `a` to `b`,
/// away from its ends where neighbouring segments come close.
fn segment_samples(flat: &GrayImage, a: Point, b: Point) -> Vec<f64> {
    const STEPS: usize = 7;
    (0..STEPS)
        .filter_map(|i| bilinear(flat, a.lerp(b, 0.2 + 0.6 * i as f64 / (STEPS - 1) as f64)))
        .collect()
}

/// What sampling one digit found.
#[derive(Clone, Copy, Debug)]
struct DigitSample {
    /// Each segment's darkness against the digit's background: the mean of
    /// its gaps.
    darkness: [f64; SEGMENTS],

    /// The brightest sampled point, gap or segment.
    brightest: f64,

    /// The median of the gaps' samples.
    gap: f64,

    /// The darkest of the gaps' samples.
    darkest_gap: f64,
}

impl DigitSample {
    /// Whether glare hides part of the digit, in a field whose digits' gaps
    /// are typically `field_gap` bright. Glare shows as any of: a point
    /// brighter than the digit's gaps (a spot over a segment or a few gaps);
    /// the gaps' median above their darkest point (a spot over most of the
    /// gaps); or the gaps above the field's other digits' (a spot over the
    /// whole digit, which would otherwise read as blank). See `GLARE`.
    fn glared(&self, field_gap: f64) -> bool {
        self.brightest - self.gap >= GLARE
            || self.gap - self.darkest_gap >= GLARE
            || self.gap - field_gap >= GLARE
    }
}

/// Samples the digit in `cell`, or `None` if any part of it is off the display.
fn sample_digit(flat: &GrayImage, cell: &Rect, stroke: f64) -> Option<DigitSample> {
    let gaps: Vec<f64> = background_points(cell, stroke)
        .into_iter()
        .map(|p| bilinear(flat, p))
        .collect::<Option<_>>()?;
    let background = mean(gaps.iter().copied())?;
    let darkest_gap = gaps.iter().copied().fold(f64::INFINITY, f64::min);
    let mut brightest = gaps.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut darkness = [0.0; SEGMENTS];
    for (d, (a, b)) in darkness.iter_mut().zip(segment_lines(cell, stroke)) {
        let samples = segment_samples(flat, a, b);
        *d = background - mean(samples.iter().copied())?;
        brightest = samples.iter().copied().fold(brightest, f64::max);
    }
    Some(DigitSample {
        darkness,
        brightest,
        gap: median(gaps)?,
        darkest_gap,
    })
}

/// How well `field`'s digits sit at `cells`: the total darkness of its
/// segments against their digits' backgrounds.
fn alignment_score(flat: &GrayImage, cells: &[Rect], stroke: f64) -> f64 {
    cells
        .iter()
        .filter_map(|cell| sample_digit(flat, cell, stroke))
        .map(|sample| sample.darkness.iter().map(|d| d.max(0.0)).sum::<f64>())
        .sum()
}

/// `field`'s digit cells, shifted by `(dx, dy)`.
fn shifted(field: &NumberField, (dx, dy): (f64, f64)) -> Vec<Rect> {
    field
        .digits
        .iter()
        .map(|cell| cell.translated(dx, dy))
        .collect()
}

/// How far `field`'s digits sit from where the profile puts them: the shift
/// that makes its segments darkest.
fn alignment(flat: &GrayImage, field: &NumberField) -> (f64, f64) {
    let steps = (-MAX_SHIFT..=MAX_SHIFT).step_by(2).map(f64::from);
    steps
        .clone()
        .flat_map(|dx| steps.clone().map(move |dy| (dx, dy)))
        .map(|shift| {
            (
                alignment_score(flat, &shifted(field, shift), field.stroke),
                shift,
            )
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or((0.0, 0.0), |(_, shift)| shift)
}

/// Each of `field`'s digit cells, shifted by `shift`, with what sampling it
/// found. A digit partly off the display counts as unlit.
fn measure_field(
    flat: &GrayImage,
    field: &NumberField,
    shift: (f64, f64),
) -> Vec<(Rect, DigitSample)> {
    shifted(field, shift)
        .into_iter()
        .map(|cell| {
            let sample = sample_digit(flat, &cell, field.stroke).unwrap_or(DigitSample {
                darkness: [0.0; SEGMENTS],
                brightest: 0.0,
                gap: 0.0,
                darkest_gap: 0.0,
            });
            (cell, sample)
        })
        .collect()
}

/// Where a field's segment darknesses split into unlit and lit: the middle of
/// the widest gap between consecutive values whose upper side is at least
/// `MIN_CONTRAST`, with the median of the values above it. `None` when
/// nothing is that dark.
fn split(values: &[f64]) -> Option<(f64, f64)> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let below = |i: usize| if i == 0 { 0.0 } else { sorted[i - 1].max(0.0) };
    let cut = (0..sorted.len())
        .filter(|&i| sorted[i] >= MIN_CONTRAST)
        .max_by(|&i, &j| (sorted[i] - below(i)).total_cmp(&(sorted[j] - below(j))))?;
    let upper = sorted[cut..].to_vec();
    Some(((below(cut) + sorted[cut]) / 2.0, median(upper)?))
}

/// Decodes a field's digits, given which of their segments are lit and which
/// glare hides.
fn field_value(field: &NumberField, digits: &[DigitLook]) -> FieldValue {
    let obscured = digits.iter().any(|d| d.obscured);
    let patterns: Vec<Pattern> = digits
        .iter()
        .map(|d| {
            d.segments
                .iter()
                .enumerate()
                .filter(|(_, s)| s.lit)
                .fold(0, |pattern, (i, _)| pattern | 1 << i)
        })
        .collect();
    if obscured {
        FieldValue::Unreadable
    } else if patterns.iter().all(|&p| p == 0) {
        FieldValue::Blank
    } else {
        patterns
            .iter()
            .map(|&p| decode(p))
            .collect::<Option<Vec<Option<u32>>>>()
            .and_then(|decoded| {
                // Blanks may only lead.
                let first = decoded.iter().position(Option::is_some)?;
                decoded[first..]
                    .iter()
                    .try_fold(0u32, |n, d| d.map(|d| n * 10 + d))
            })
            .filter(|n| (field.range.0..=field.range.1).contains(n))
            .map_or(FieldValue::Unreadable, FieldValue::Number)
    }
}

/// A field's digits as measured, before deciding which segments are lit.
struct Measured<'a> {
    field: &'a NumberField,

    /// How far the field's digits sit from where the profile puts them.
    shift: (f64, f64),

    digits: Vec<(Rect, DigitSample)>,

    /// Where its segment darknesses split into unlit and lit. See [`split`].
    split: Option<(f64, f64)>,
}

impl Measured<'_> {
    /// Whether the field shows anything, given how dark the display's lit
    /// segments typically are.
    fn shown(&self, lit_darkness: f64) -> bool {
        self.split
            .is_some_and(|(_, upper)| upper >= SHOWN_FRACTION * lit_darkness)
    }

    /// Whether the best fit for the field's digits lies at the limit of the
    /// alignment search, so the true one may lie beyond it.
    fn at_limit(&self) -> bool {
        let limit = f64::from(MAX_SHIFT);
        self.shift.0.abs() >= limit || self.shift.1.abs() >= limit
    }

    /// What the field shows, on a display whose lit segments are typically
    /// `lit_darkness` dark.
    fn look(&self, lit_darkness: f64) -> FieldLook {
        let shown = self.shown(lit_darkness);
        let threshold = self
            .split
            .filter(|_| shown)
            .map_or(f64::INFINITY, |(threshold, _)| threshold);
        let field_gap = median(self.digits.iter().map(|(_, d)| d.gap).collect()).unwrap_or(0.0);
        let digits: Vec<DigitLook> = self
            .digits
            .iter()
            .map(|(cell, sample)| DigitLook {
                cell: *cell,
                segments: sample.darkness.map(|d| SegmentLook {
                    darkness: d,
                    lit: d >= threshold,
                }),
                obscured: sample.glared(field_gap),
            })
            .collect();
        let value = if shown && self.at_limit() {
            FieldValue::Unreadable
        } else {
            field_value(self.field, &digits)
        };
        FieldLook {
            value,
            stroke: self.field.stroke,
            digits,
        }
    }
}

fn measure<'a>(flat: &GrayImage, field: &'a NumberField) -> Measured<'a> {
    let shift = alignment(flat, field);
    let digits = measure_field(flat, field, shift);
    let darknesses: Vec<f64> = digits
        .iter()
        .flat_map(|(_, sample)| sample.darkness.iter().copied())
        .collect();
    Measured {
        field,
        shift,
        split: split(&darknesses),
        digits,
    }
}

/// The mean of `flat` over a grid of points inside `area`.
fn area_mean(flat: &GrayImage, area: &Rect) -> Option<f64> {
    const STEPS: usize = 7;
    mean((0..STEPS).flat_map(|i| {
        (0..STEPS).filter_map(move |j| {
            let x = area.left + area.width() * (i as f64 + 0.5) / STEPS as f64;
            let y = area.top + area.height() * (j as f64 + 0.5) / STEPS as f64;
            bilinear(flat, Point::new(x, y))
        })
    }))
}

/// The brightness of `flat` around the outside of `area`, `gap` units out:
/// the upper quartile of samples taken there, so that text or a neighbouring
/// icon passing through the ring doesn't darken it.
fn ring_brightness(flat: &GrayImage, area: &Rect, gap: f64) -> Option<f64> {
    const STEPS: usize = 12;
    let outer = Rect::new(
        area.left - gap,
        area.top - gap,
        area.right + gap,
        area.bottom + gap,
    );
    let corners = [
        Point::new(outer.left, outer.top),
        Point::new(outer.right, outer.top),
        Point::new(outer.right, outer.bottom),
        Point::new(outer.left, outer.bottom),
    ];
    let mut samples: Vec<f64> = (0..4)
        .flat_map(|side| {
            let (a, b) = (corners[side], corners[(side + 1) % 4]);
            (0..STEPS).filter_map(move |i| bilinear(flat, a.lerp(b, i as f64 / STEPS as f64)))
        })
        .collect();
    samples.sort_by(f64::total_cmp);
    samples.get(samples.len() * 3 / 4).copied()
}

/// Whether the icon in `area` is shown: darker than its surroundings by a
/// fair share of how dark the display's lit segments typically are.
fn indicator_shown(flat: &GrayImage, area: &Rect, lit_darkness: f64) -> bool {
    const GAP: f64 = 8.0;
    area_mean(flat, area)
        .zip(ring_brightness(flat, area, GAP))
        .is_some_and(|(inside, around)| {
            around - inside > (lit_darkness * INDICATOR_FRACTION).max(MIN_CONTRAST)
        })
}

/// Whether `values` make a complete reading of the device `profile`
/// describes: every required field read, and every pair the profile orders in
/// that order.
fn is_complete(profile: &Profile, values: &BTreeMap<String, u32>) -> bool {
    let required = profile
        .fields
        .iter()
        .filter(|f| f.required)
        .all(|f| values.contains_key(&f.key));
    let ordered = profile.descending.iter().all(|(greater, lesser)| {
        match (values.get(greater), values.get(lesser)) {
            (Some(greater), Some(lesser)) => greater > lesser,
            _ => true,
        }
    });
    required && ordered
}

/// Reads `photo` as a display of the device `profile` describes.
pub fn read(photo: &GrayImage, profile: &Profile) -> Result<Reading, ReadError> {
    let scale = (f64::from(photo.width().max(photo.height())) / f64::from(SEARCH_SIZE)).max(1.0);
    let small = resize(
        photo,
        (f64::from(photo.width()) / scale).round() as u32,
        (f64::from(photo.height()) / scale).round() as u32,
        FilterType::Triangle,
    );
    let window = find_window(&gaussian_blur_f32(&small, 1.5))
        .filter(|w| w.support >= MIN_WINDOW_SUPPORT)
        .ok_or(ReadError::NoDisplay)?;
    let corners = window.corners.map(|p| Point::new(p.x * scale, p.y * scale));
    let (width, height) = (profile.width.round() as u32, profile.height.round() as u32);
    let display = [
        Point::new(0.0, 0.0),
        Point::new(f64::from(width), 0.0),
        Point::new(f64::from(width), f64::from(height)),
        Point::new(0.0, f64::from(height)),
    ];
    let to_photo = Homography::from_quads(display, corners).ok_or(ReadError::NoDisplay)?;

    // A photo with more than about one pixel per display unit is shrunk
    // before sampling, which averages its pixels together. Sampling it point
    // by point would pick up specks of texture that the reading reads as
    // glare.
    let across = (corners[0].distance(corners[1]) + corners[3].distance(corners[2])) / 2.0;
    let shrink = f64::from(width) / across;
    let flat = if shrink < 1.0 {
        let shrunk = resize(
            photo,
            (f64::from(photo.width()) * shrink).round() as u32,
            (f64::from(photo.height()) * shrink).round() as u32,
            FilterType::Triangle,
        );
        let to_shrunk = Homography::from_quads(
            display,
            corners.map(|p| Point::new(p.x * shrink, p.y * shrink)),
        )
        .ok_or(ReadError::NoDisplay)?;
        rectify(&shrunk, &to_shrunk, width, height)
    } else {
        rectify(photo, &to_photo, width, height)
    };
    let measured: Vec<Measured> = profile
        .fields
        .iter()
        .map(|field| measure(&flat, field))
        .collect();
    let lit_darkness = median(
        measured
            .iter()
            .filter_map(|m| m.split)
            .map(|(_, upper)| upper)
            .collect(),
    )
    .unwrap_or(0.0);
    let fields: BTreeMap<String, FieldLook> = measured
        .iter()
        .map(|m| (m.field.key.clone(), m.look(lit_darkness)))
        .collect();

    // Indicators move with the digits: by the mean shift of the fields that
    // showed something to align to.
    let shown: Vec<&Measured> = measured.iter().filter(|m| m.shown(lit_darkness)).collect();
    let count = shown.len().max(1) as f64;
    let (dx, dy) = shown.iter().fold((0.0, 0.0), |(x, y), m| {
        (x + m.shift.0 / count, y + m.shift.1 / count)
    });
    let indicators = profile
        .indicators
        .iter()
        .map(|i| {
            let area = i.area.translated(dx, dy);
            (i.key.clone(), indicator_shown(&flat, &area, lit_darkness))
        })
        .collect();
    let values: BTreeMap<String, u32> = fields
        .iter()
        .filter_map(|(key, f)| match f.value {
            FieldValue::Number(n) => Some((key.clone(), n)),
            _ => None,
        })
        .collect();
    let unreadable = fields
        .iter()
        .filter(|(_, f)| f.value == FieldValue::Unreadable)
        .map(|(key, _)| key.clone())
        .collect();
    let complete = is_complete(profile, &values);
    Ok(Reading {
        device: profile.id.clone(),
        values,
        unreadable,
        indicators,
        complete,
        window: corners,
        to_photo,
        fields,
        indicator_shift: (dx, dy),
        display: flat,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::omron_upper_arm;

    /// A clear digit with the segments in `lit` lit.
    fn digit(lit: &str) -> DigitLook {
        let segments = std::array::from_fn(|i| SegmentLook {
            darkness: 0.0,
            lit: lit.contains(char::from(b'a' + i as u8)),
        });
        DigitLook {
            cell: Rect::new(0.0, 0.0, 1.0, 1.0),
            segments,
            obscured: false,
        }
    }

    fn systolic() -> NumberField {
        omron_upper_arm()
            .fields
            .into_iter()
            .find(|f| f.key == "systolic")
            .unwrap()
    }

    fn value_of(digits: &[&str]) -> FieldValue {
        let digits: Vec<DigitLook> = digits.iter().map(|lit| digit(lit)).collect();
        field_value(&systolic(), &digits)
    }

    #[test]
    fn reads_digits_after_leading_blanks() {
        assert_eq!(value_of(&["", "abcdfg", "abdeg"]), FieldValue::Number(92));
        assert_eq!(
            value_of(&["bc", "abcf", "abcdefg"]),
            FieldValue::Number(178)
        );
    }

    #[test]
    fn all_blank_is_blank() {
        assert_eq!(value_of(&["", "", ""]), FieldValue::Blank);
    }

    #[test]
    fn blank_between_digits_is_unreadable() {
        assert_eq!(value_of(&["bc", "", "abcdefg"]), FieldValue::Unreadable);
    }

    #[test]
    fn pattern_that_is_no_digit_is_unreadable() {
        assert_eq!(value_of(&["", "ag", "abcdefg"]), FieldValue::Unreadable);
    }

    #[test]
    fn number_out_of_range_is_unreadable() {
        assert_eq!(value_of(&["", "", "abcdefg"]), FieldValue::Unreadable);
        assert_eq!(
            value_of(&["abcdg", "abcdefg", "abcdefg"]),
            FieldValue::Unreadable
        );
    }

    #[test]
    fn obscured_digit_makes_field_unreadable() {
        // An 8 whose middle segment is lost to glare would otherwise read as
        // a 0, and the field as 120 rather than 128.
        let mut digits: Vec<DigitLook> = ["bc", "abdeg", "abcdef"]
            .iter()
            .map(|lit| digit(lit))
            .collect();
        assert_eq!(field_value(&systolic(), &digits), FieldValue::Number(120));
        digits[2].obscured = true;
        assert_eq!(field_value(&systolic(), &digits), FieldValue::Unreadable);
    }

    /// The systolic field measured showing 120 (a 1, a 2 and a 0), shifted by
    /// `shift`, its gaps all 150 bright but for the last digit's `last`.
    fn measured_120(field: &NumberField, shift: (f64, f64), last: DigitSample) -> Measured<'_> {
        let darkness = [
            [0.0, 80.0, 80.0, 0.0, 0.0, 0.0, 0.0],
            [80.0, 80.0, 0.0, 80.0, 80.0, 0.0, 80.0],
        ];
        let clear = |darkness| DigitSample {
            darkness,
            brightest: 150.0,
            gap: 150.0,
            darkest_gap: 150.0,
        };
        let samples = [clear(darkness[0]), clear(darkness[1]), last];
        Measured {
            field,
            shift,
            digits: field.digits.iter().copied().zip(samples).collect(),
            split: Some((40.0, 80.0)),
        }
    }

    /// A clear 0, whose gaps are `gap` bright, their darkest `darkest_gap`,
    /// and whose brightest point is `brightest`.
    fn zero(brightest: f64, gap: f64, darkest_gap: f64) -> DigitSample {
        DigitSample {
            darkness: [80.0, 80.0, 80.0, 80.0, 80.0, 80.0, 0.0],
            brightest,
            gap,
            darkest_gap,
        }
    }

    #[test]
    fn faint_field_is_not_shown() {
        let field = systolic();
        let measured = Measured {
            split: Some((10.0, 20.0)),
            ..measured_120(&field, (0.0, 0.0), zero(150.0, 150.0, 150.0))
        };
        assert!(!measured.shown(100.0));
        assert!(measured.shown(40.0));
    }

    #[test]
    fn glare_in_a_digit_makes_its_field_unreadable() {
        let field = systolic();
        let value = |last| measured_120(&field, (0.0, 0.0), last).look(80.0).value;
        assert_eq!(value(zero(170.0, 155.0, 140.0)), FieldValue::Number(120));
        assert_eq!(
            value(zero(150.0 + GLARE, 150.0, 150.0)),
            FieldValue::Unreadable,
            "a bright spot"
        );
        assert_eq!(
            value(zero(255.0, 255.0, 255.0 - GLARE)),
            FieldValue::Unreadable,
            "most gaps lit up"
        );
        assert_eq!(
            value(zero(150.0 + GLARE, 150.0 + GLARE, 150.0 + GLARE)),
            FieldValue::Unreadable,
            "the whole digit lit up"
        );
    }

    #[test]
    fn fit_at_the_search_limit_is_unreadable() {
        let field = systolic();
        let at = |shift| {
            measured_120(&field, shift, zero(150.0, 150.0, 150.0))
                .look(80.0)
                .value
        };
        let limit = f64::from(MAX_SHIFT);
        assert_eq!(at((0.0, limit - 2.0)), FieldValue::Number(120));
        assert_eq!(at((0.0, limit)), FieldValue::Unreadable);
        assert_eq!(at((-limit, 0.0)), FieldValue::Unreadable);
    }

    fn values(pairs: &[(&str, u32)]) -> BTreeMap<String, u32> {
        pairs.iter().map(|&(k, v)| (k.to_owned(), v)).collect()
    }

    #[test]
    fn complete_needs_every_required_field() {
        let profile = omron_upper_arm();
        assert!(is_complete(
            &profile,
            &values(&[("systolic", 120), ("diastolic", 80), ("pulse", 70)])
        ));
        assert!(!is_complete(
            &profile,
            &values(&[("systolic", 120), ("diastolic", 80)])
        ));
    }

    #[test]
    fn complete_needs_systolic_above_diastolic() {
        let profile = omron_upper_arm();
        assert!(!is_complete(
            &profile,
            &values(&[("systolic", 80), ("diastolic", 80), ("pulse", 70)])
        ));
        assert!(!is_complete(
            &profile,
            &values(&[("systolic", 70), ("diastolic", 80), ("pulse", 70)])
        ));
    }
}
