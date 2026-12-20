//! squintly's interface for the phone apps, through UniFFI: a scanner that
//! reads camera frames until several agree, or reads a photo on its own, and
//! hands back what to draw and what to store.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;
use squintly::agreement::{Agreement, Seen};
use squintly::frame::upright;
use squintly::geometry::Point;
use squintly::profile::{Profile, omron_upper_arm};
use squintly::read::{FieldValue, Reading, read};

uniffi::setup_scaffolding!();

/// How many camera frames in a row must agree before a reading can be taken.
const FRAMES_TO_AGREE: usize = 3;

/// A point in a frame or photo, in pixels from its top-left corner, upright.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
}

impl From<Point> for Spot {
    fn from(p: Point) -> Self {
        Self { x: p.x, y: p.y }
    }
}

/// A camera frame's brightness plane, as the camera hands it over: `height`
/// rows of `width` bytes, each starting `row_stride` bytes after the last, to
/// be turned `rotation` degrees clockwise to stand upright.
#[derive(uniffi::Record)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub row_stride: u32,
    pub rotation: u32,
    pub luma: Vec<u8>,
}

/// What a scan found of one field.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FieldScan {
    pub key: String,

    /// Whether a reading is incomplete without this field.
    pub required: bool,

    pub value: Option<u32>,

    /// Whether something is or may be shown that couldn't be read.
    pub unreadable: bool,

    /// Where the field's digits are, clockwise from top-left.
    pub outline: Vec<Spot>,
}

/// What a scan found of one indicator.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct IndicatorScan {
    pub key: String,
    pub shown: bool,
    pub outline: Vec<Spot>,
}

/// What one frame or photo showed.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Scan {
    /// The upright image's size, in pixels.
    pub width: u32,
    pub height: u32,

    /// The display's outline, clockwise from top-left, or empty if no display
    /// was found.
    pub display: Vec<Spot>,

    pub fields: Vec<FieldScan>,
    pub indicators: Vec<IndicatorScan>,

    /// Whether every required field was read and the values agree with each
    /// other.
    pub complete: bool,

    /// How many frames in a row have read the same complete reading, of how
    /// many must before one can be taken.
    pub agreeing: u32,
    pub needed: u32,
}

/// What reading a photo found, and the record to store if it found a
/// complete reading.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PhotoScan {
    pub scan: Scan,
    pub record: Option<String>,
}

#[derive(Debug, PartialEq, Eq, uniffi::Error)]
#[uniffi(flat_error)]
pub enum ScanError {
    /// The frame's buffer doesn't match its stated shape.
    BadFrame(String),

    /// The photo couldn't be decoded.
    BadPhoto(String),
}

impl std::fmt::Display for ScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadFrame(why) => write!(f, "bad frame: {why}"),
            Self::BadPhoto(why) => write!(f, "bad photo: {why}"),
        }
    }
}

/// How the reading came to be taken.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    /// From the live camera, once frames agreed.
    Camera,

    /// From a saved photo.
    Photo,
}

/// A reading as stored: one line of JSON.
#[derive(Serialize)]
struct Record<'a> {
    /// When the reading was taken, as ISO 8601.
    taken: &'a str,
    device: &'a str,
    source: Source,
    values: &'a BTreeMap<String, u32>,
    indicators: &'a BTreeMap<String, bool>,
}

impl Record<'_> {
    fn to_line(&self) -> String {
        serde_json::to_string(self).expect("a record always serializes")
    }
}

/// What `reading` found, for `profile`'s device, in an upright image of
/// `width` × `height`.
fn scan_of(
    profile: &Profile,
    width: u32,
    height: u32,
    reading: Option<&Reading>,
    (agreeing, needed): (usize, usize),
) -> Scan {
    let fields = profile
        .fields
        .iter()
        .map(|field| {
            let look = reading.and_then(|r| r.fields.get(&field.key).map(|look| (r, look)));
            FieldScan {
                key: field.key.clone(),
                required: field.required,
                value: look.and_then(|(_, look)| match look.value {
                    FieldValue::Number(n) => Some(n),
                    _ => None,
                }),
                unreadable: look.is_some_and(|(_, look)| look.value == FieldValue::Unreadable),
                outline: look.map_or_else(Vec::new, |(r, look)| {
                    r.outline(&look.bounds()).map(Spot::from).to_vec()
                }),
            }
        })
        .collect();
    let indicators = profile
        .indicators
        .iter()
        .map(|indicator| IndicatorScan {
            key: indicator.key.clone(),
            shown: reading.is_some_and(|r| r.indicators.get(&indicator.key) == Some(&true)),
            outline: reading.map_or_else(Vec::new, |r| {
                let (dx, dy) = r.indicator_shift;
                r.outline(&indicator.area.translated(dx, dy))
                    .map(Spot::from)
                    .to_vec()
            }),
        })
        .collect();
    Scan {
        width,
        height,
        display: reading.map_or_else(Vec::new, |r| r.window.map(Spot::from).to_vec()),
        fields,
        indicators,
        complete: reading.is_some_and(|r| r.complete),
        agreeing: agreeing as u32,
        needed: needed as u32,
    }
}

/// Reads one device's display from camera frames or photos. It holds the run
/// of agreeing frames, so each camera session wants its own.
#[derive(uniffi::Object)]
pub struct Scanner {
    profile: Profile,
    agreement: Mutex<Agreement>,
}

impl Scanner {
    fn agreement(&self) -> MutexGuard<'_, Agreement> {
        self.agreement.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[uniffi::export]
impl Scanner {
    /// A scanner for the one device squintly knows so far: an Omron
    /// upper-arm blood pressure monitor.
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self {
            profile: omron_upper_arm(),
            agreement: Mutex::new(Agreement::new(FRAMES_TO_AGREE)),
        }
    }

    /// Reads one camera frame, and adds it to the run of agreeing frames.
    pub fn scan_frame(&self, frame: Frame) -> Result<Scan, ScanError> {
        let image = upright(
            &frame.luma,
            frame.width,
            frame.height,
            frame.row_stride,
            frame.rotation,
        )
        .map_err(|e| ScanError::BadFrame(e.to_string()))?;
        let reading = read(&image, &self.profile).ok();
        let mut agreement = self.agreement();
        agreement.push(reading.as_ref());
        Ok(scan_of(
            &self.profile,
            image.width(),
            image.height(),
            reading.as_ref(),
            (agreement.agreeing(), agreement.needed()),
        ))
    }

    /// The agreed reading as a record to store, taken at `taken` (ISO 8601),
    /// or `None` until enough frames agree. Taking it starts a new run.
    pub fn capture(&self, taken: String) -> Option<String> {
        let mut agreement = self.agreement();
        let agreed: Seen = agreement.agreed()?;
        agreement.reset();
        Some(
            Record {
                taken: &taken,
                device: &agreed.device,
                source: Source::Camera,
                values: &agreed.values,
                indicators: &agreed.indicators,
            }
            .to_line(),
        )
    }

    /// Reads a saved photo's file contents on their own, apart from any run
    /// of camera frames. Its record is taken when the photo's EXIF data says,
    /// or else at `fallback_taken` (ISO 8601).
    pub fn read_photo(
        &self,
        bytes: Vec<u8>,
        fallback_taken: String,
    ) -> Result<PhotoScan, ScanError> {
        let photo =
            squintly::photo::decode(&bytes).map_err(|e| ScanError::BadPhoto(e.to_string()))?;
        let image = photo.image.to_luma8();
        let reading = read(&image, &self.profile).ok();
        let complete = reading.as_ref().is_some_and(|r| r.complete);
        let record = reading.as_ref().filter(|r| r.complete).map(|r| {
            Record {
                taken: photo.taken.as_deref().unwrap_or(&fallback_taken),
                device: &r.device,
                source: Source::Photo,
                values: &r.values,
                indicators: &r.indicators,
            }
            .to_line()
        });
        Ok(PhotoScan {
            scan: scan_of(
                &self.profile,
                image.width(),
                image.height(),
                reading.as_ref(),
                (usize::from(complete), 1),
            ),
            record,
        })
    }

    /// Forgets the run of agreeing frames.
    pub fn reset(&self) {
        self.agreement().reset();
    }
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/omron-upper-arm")
            .join(name);
        std::fs::read(path).unwrap()
    }

    /// Sample `name` as a camera would hand it over: lying on its side, to be
    /// turned 90° clockwise, with each row padded out to a wider stride.
    fn frame(name: &str) -> Frame {
        let upright = squintly::photo::decode(&sample(name))
            .unwrap()
            .image
            .to_luma8();
        let sideways = image::imageops::rotate270(&upright);
        let (width, height) = sideways.dimensions();
        let row_stride = width + 16;
        let mut luma = vec![0; (row_stride * height) as usize];
        for (x, y, pixel) in sideways.enumerate_pixels() {
            luma[(y * row_stride + x) as usize] = pixel.0[0];
        }
        Frame {
            width,
            height,
            row_stride,
            rotation: 90,
            luma,
        }
    }

    fn values(record: &str) -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(record).unwrap()["values"].clone()
    }

    #[test]
    fn captures_once_frames_agree() {
        let scanner = Scanner::new();
        for agreeing in 1..=3 {
            let scan = scanner.scan_frame(frame("08.jpg")).unwrap();
            assert!(scan.complete);
            assert_eq!((scan.agreeing, scan.needed), (agreeing, 3));
            assert_eq!(
                (scan.width, scan.height),
                (1205, 1600),
                "the scan is of the upright frame"
            );
            if agreeing < 3 {
                assert_eq!(scanner.capture("2026-12-19T18:06:42-06:00".into()), None);
            }
        }
        let record = scanner.capture("2026-12-19T18:06:42-06:00".into()).unwrap();
        let record: serde_json::Value = serde_json::from_str(&record).unwrap();
        assert_eq!(record["taken"], "2026-12-19T18:06:42-06:00");
        assert_eq!(record["source"], "camera");
        assert_eq!(record["device"], "omron-upper-arm");
        assert_eq!(
            record["values"],
            serde_json::json!({ "systolic": 128, "diastolic": 83, "pulse": 76 })
        );
        assert_eq!(record["indicators"]["high"], true);
        assert_eq!(
            scanner.capture("later".into()),
            None,
            "a capture starts a new run"
        );
    }

    #[test]
    fn a_different_frame_starts_the_run_over() {
        let scanner = Scanner::new();
        scanner.scan_frame(frame("08.jpg")).unwrap();
        scanner.scan_frame(frame("08.jpg")).unwrap();
        let scan = scanner.scan_frame(frame("04.jpg")).unwrap();
        assert_eq!(scan.agreeing, 1);
        assert_eq!(scanner.capture("now".into()), None);
    }

    #[test]
    fn outlines_land_on_the_display() {
        let scan = Scanner::new().scan_frame(frame("06.jpg")).unwrap();
        let inside = |p: &Spot| {
            let d = &scan.display;
            (0..4).all(|i| {
                let (a, b) = (d[i], d[(i + 1) % 4]);
                (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x) >= 0.0
            })
        };
        assert_eq!(scan.display.len(), 4);
        for field in &scan.fields {
            if field.required {
                assert_eq!(field.outline.len(), 4, "{}", field.key);
                assert!(field.outline.iter().all(inside), "{}", field.key);
            }
        }
        let systolic = &scan.fields[0];
        assert_eq!(
            (systolic.key.as_str(), systolic.value),
            ("systolic", Some(92))
        );
    }

    #[test]
    fn a_frame_with_no_display_reads_nothing() {
        let scanner = Scanner::new();
        let blank = Frame {
            width: 640,
            height: 480,
            row_stride: 640,
            rotation: 0,
            luma: vec![128; 640 * 480],
        };
        let scan = scanner.scan_frame(blank).unwrap();
        assert!(scan.display.is_empty() && !scan.complete);
        assert!(
            scan.fields
                .iter()
                .all(|f| f.value.is_none() && !f.unreadable)
        );
        assert_eq!(scan.agreeing, 0);
    }

    #[test]
    fn rejects_a_malformed_frame() {
        let short = Frame {
            width: 640,
            height: 480,
            row_stride: 640,
            rotation: 0,
            luma: vec![0; 100],
        };
        assert!(matches!(
            Scanner::new().scan_frame(short),
            Err(ScanError::BadFrame(_))
        ));
    }

    #[test]
    fn reads_a_photo_with_its_own_record() {
        let photo = Scanner::new()
            .read_photo(sample("07.jpg"), "2026-12-16T21:40:00-06:00".into())
            .unwrap();
        assert!(photo.scan.complete);
        let record = photo.record.unwrap();
        assert_eq!(
            values(&record),
            serde_json::json!({ "systolic": 122, "diastolic": 76, "pulse": 109, "irregular_heartbeats": 2 })
        );
        let record: serde_json::Value = serde_json::from_str(&record).unwrap();
        assert_eq!(record["source"], "photo");
        assert_eq!(
            record["taken"], "2026-12-16T21:40:00-06:00",
            "the samples carry no EXIF time, so the fallback is used"
        );
    }

    #[test]
    fn rejects_a_file_that_is_no_photo() {
        assert!(matches!(
            Scanner::new().read_photo(b"not a photo".to_vec(), "now".into()),
            Err(ScanError::BadPhoto(_))
        ));
    }
}
