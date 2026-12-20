//! Reads the sample photos and checks each against the reading transcribed by
//! hand in its directory's `readings.json`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use image::{GrayImage, Luma};
use serde::Deserialize;
use squintly::geometry::Point;
use squintly::profile::omron_upper_arm;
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

/// Where the middle of segment `segment` of `key`'s digit `digit` lies in the
/// photo `reading` came from, and how many pixels the field's segment
/// thickness spans there.
fn segment_middle(reading: &Reading, key: &str, digit: usize, segment: usize) -> (Point, f64) {
    let field = &reading.fields[key];
    let cell = field.digits[digit].cell;
    let (a, b) = segment_lines(&cell, field.stroke)[segment];
    let middle = a.lerp(b, 0.5);
    let center = reading.to_photo.apply(middle);
    let edge = reading
        .to_photo
        .apply(Point::new(middle.x, middle.y + field.stroke));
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

/// What reading `photo` with glare over it got wrong: any value that differs
/// from the glare-free reading `clear`.
fn misreads(photo: &GrayImage, clear: &Reading, what: &str) -> Vec<String> {
    let glared = read(photo, &omron_upper_arm()).unwrap();
    glared
        .values
        .iter()
        .filter(|&(key, value)| clear.values.get(key) != Some(value))
        .map(|(key, value)| {
            format!(
                "{what}: {key} read {value}, not {:?} (complete {})",
                clear.values.get(key),
                glared.complete
            )
        })
        .collect()
}

/// Glare can hide a lit segment, or light up an unlit one's surroundings, and
/// either can turn a digit into another valid one: an 8 into a 0, a 2 into an
/// 8. Whatever it covers, a field has to come out right or unreadable, never
/// as another number. White discs of a range of sizes, over each segment of a
/// field's last digit, and over the whole of its first, stand in for glare.
#[test]
fn glare_never_reads_as_another_number() {
    let fields = [
        ("03.jpg", "pulse"),
        ("07.jpg", "irregular_heartbeats"),
        ("08.jpg", "systolic"),
        ("07.jpg", "pulse"),
        ("01.jpg", "diastolic"),
    ];
    let mut failures = Vec::new();
    for (name, key) in fields {
        let photo = load(name);
        let clear = read(&photo, &omron_upper_arm()).unwrap();
        let last = clear.fields[key].digits.len() - 1;
        for segment in 0..7 {
            let (center, stroke) = segment_middle(&clear, key, last, segment);
            for radius in [0.6, 1.0, 1.5] {
                let mut glared = photo.clone();
                paint_glare(&mut glared, center, radius * stroke);
                let what = format!("{name} {key}, segment {segment}, radius {radius}");
                failures.extend(misreads(&glared, &clear, &what));
            }
        }
        if last > 0 {
            let cell = clear.fields[key].digits[0].cell;
            let center = clear.to_photo.apply(Point::new(
                (cell.left + cell.right) / 2.0,
                (cell.top + cell.bottom) / 2.0,
            ));
            let corner = clear.to_photo.apply(Point::new(cell.left, cell.top));
            let mut glared = photo.clone();
            paint_glare(&mut glared, center, center.distance(corner));
            failures.extend(misreads(
                &glared,
                &clear,
                &format!("{name} {key}, first digit"),
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
