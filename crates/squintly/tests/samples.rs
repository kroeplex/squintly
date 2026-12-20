//! Reads the sample photos and checks each against the reading transcribed by
//! hand in its directory's `readings.json`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use image::{GrayImage, Luma};
use serde::Deserialize;
use squintly::geometry::{Homography, Point};
use squintly::profile::{Profile, omron_upper_arm};
use squintly::read::{Reading, read};
use squintly::segments::segment_lines;

#[derive(Debug, Deserialize, PartialEq)]
struct Expected {
    values: BTreeMap<String, u32>,
    indicators: BTreeMap<String, bool>,
}

fn samples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/omron-upper-arm")
}

fn load(name: &str) -> GrayImage {
    squintly::photo::load(&samples().join(name))
        .unwrap()
        .image
        .to_luma8()
}

#[test]
fn reads_every_omron_sample() {
    let expected: BTreeMap<String, Expected> =
        serde_json::from_slice(&std::fs::read(samples().join("readings.json")).unwrap()).unwrap();
    assert!(!expected.is_empty());
    let profile = omron_upper_arm();
    let failures: Vec<String> = expected
        .iter()
        .filter_map(|(name, expected)| {
            let reading = read(&load(name), &profile).unwrap();
            let actual = Expected {
                values: reading.values,
                indicators: reading.indicators,
            };
            let right = actual == *expected && reading.unreadable.is_empty() && reading.complete;
            (!right).then(|| {
                format!(
                    "{name}: read {actual:?}, unreadable {:?}, expected {expected:?}",
                    reading.unreadable
                )
            })
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Where the middle segment of `key`'s last digit lies in the photo `reading`
/// came from, and roughly how many pixels a segment's thickness spans there.
fn middle_segment(reading: &Reading, profile: &Profile, key: &str) -> (Point, f64) {
    let field = &reading.fields[key];
    let cell = field.digits.last().unwrap().cell;
    let (a, b) = segment_lines(&cell, field.stroke)[6];
    let (w, h) = (profile.width, profile.height);
    let display = [
        Point::new(0.0, 0.0),
        Point::new(w, 0.0),
        Point::new(w, h),
        Point::new(0.0, h),
    ];
    let to_photo = Homography::from_quads(display, reading.window).unwrap();
    let middle = a.lerp(b, 0.5);
    let center = to_photo.apply(middle);
    let edge = to_photo.apply(Point::new(middle.x, middle.y + field.stroke));
    (center, center.distance(edge))
}

/// Paints white over the disc of `radius` around `center`, as glare would.
fn paint_glare(photo: &mut GrayImage, center: Point, radius: f64) {
    for (x, y, pixel) in photo.enumerate_pixels_mut() {
        if Point::new(f64::from(x), f64::from(y)).distance(center) <= radius {
            *pixel = Luma([255]);
        }
    }
}

/// Glare over the middle segment of an 8 would leave a valid 0. The field has
/// to come out unreadable rather than eight lower.
#[test]
fn glare_over_a_lit_segment_makes_its_field_unreadable() {
    let profile = omron_upper_arm();
    for (name, key) in [("03.jpg", "pulse"), ("08.jpg", "systolic")] {
        let mut photo = load(name);
        let clear = read(&photo, &profile).unwrap();
        let (center, stroke) = middle_segment(&clear, &profile, key);
        paint_glare(&mut photo, center, 1.2 * stroke);
        let glared = read(&photo, &profile).unwrap();
        assert!(
            glared.unreadable.iter().any(|k| k == key) && !glared.complete,
            "{name}: read {:?} under glare, unreadable {:?}",
            glared.values,
            glared.unreadable
        );
    }
}
