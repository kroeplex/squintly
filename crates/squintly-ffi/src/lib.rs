//! squintly's interface for the phone apps, through UniFFI: a scanner that
//! reads camera frames until several agree, or reads a photo on its own, and
//! hands back what to draw and what to store.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use squintly::agreement::Agreement;
use squintly::frame::upright;
use squintly::geometry::Point;
use squintly::photo::format_rfc3339;
use squintly::profile::{Profile, omron_upper_arm};
use squintly::read::{FieldValue, Reading, read};
use time::{OffsetDateTime, UtcOffset};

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
}

/// What a camera frame showed, and how far the run of agreeing frames has
/// got.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FrameScan {
    pub scan: Scan,

    /// How many frames in a row have read the same complete reading, with
    /// nothing unreadable, of how many must before one can be taken.
    pub agreeing: u32,
    pub needed: u32,

    /// Whether `capture` would return a reading now.
    pub ready: bool,

    /// Whether this run's reading has already been captured. It can be
    /// captured again only once the run breaks.
    pub captured: bool,
}

/// How a reading came to be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// From the live camera, once frames agreed.
    Camera,

    /// From a saved photo.
    Photo,
}

/// A reading to store: one line of JSON, through [`record_to_line`].
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Record {
    /// When the reading was taken, as RFC 3339.
    pub taken: String,

    pub device: String,
    pub source: Source,

    /// The fields read as numbers.
    pub values: HashMap<String, u32>,

    /// The fields that show, or may show, something that couldn't be read.
    /// A field in neither `values` nor this list isn't being shown.
    pub unreadable: Vec<String>,

    /// Which indicators are shown.
    pub indicators: HashMap<String, bool>,
}

/// A record as stored, with its maps in key order so a line is the same each
/// time it is written.
#[derive(Serialize, Deserialize)]
struct StoredRecord {
    taken: String,
    device: String,
    source: Source,
    values: BTreeMap<String, u32>,
    unreadable: Vec<String>,
    indicators: BTreeMap<String, bool>,
}

/// What reading a photo found, and the record to store if it found a
/// complete reading.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PhotoScan {
    pub scan: Scan,
    pub record: Option<Record>,
}

#[derive(Debug, PartialEq, Eq, uniffi::Error)]
#[uniffi(flat_error)]
pub enum ScanError {
    /// The frame's buffer doesn't match its stated shape.
    BadFrame(String),

    /// The photo couldn't be decoded.
    BadPhoto(String),

    /// The UTC offset is out of range.
    BadOffset(i32),

    /// A stored line isn't a record.
    BadRecord(String),
}

impl std::fmt::Display for ScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadFrame(why) => write!(f, "bad frame: {why}"),
            Self::BadPhoto(why) => write!(f, "bad photo: {why}"),
            Self::BadOffset(seconds) => {
                write!(f, "UTC offset of {seconds} seconds is out of range")
            }
            Self::BadRecord(why) => write!(f, "bad record: {why}"),
        }
    }
}

/// The record as one line of JSON, as stored.
#[uniffi::export]
pub fn record_to_line(record: Record) -> String {
    let stored = StoredRecord {
        taken: record.taken,
        device: record.device,
        source: record.source,
        values: record.values.into_iter().collect(),
        unreadable: record.unreadable,
        indicators: record.indicators.into_iter().collect(),
    };
    serde_json::to_string(&stored).expect("a record always serializes")
}

/// The record a stored line holds.
#[uniffi::export]
pub fn record_from_line(line: String) -> Result<Record, ScanError> {
    let stored: StoredRecord =
        serde_json::from_str(&line).map_err(|e| ScanError::BadRecord(e.to_string()))?;
    Ok(Record {
        taken: stored.taken,
        device: stored.device,
        source: stored.source,
        values: stored.values.into_iter().collect(),
        unreadable: stored.unreadable,
        indicators: stored.indicators.into_iter().collect(),
    })
}

fn offset(utc_offset_seconds: i32) -> Result<UtcOffset, ScanError> {
    UtcOffset::from_whole_seconds(utc_offset_seconds)
        .map_err(|_| ScanError::BadOffset(utc_offset_seconds))
}

/// `now` at `utc_offset`, as RFC 3339.
fn rfc3339(now: SystemTime, utc_offset: UtcOffset) -> String {
    format_rfc3339(OffsetDateTime::from(now).to_offset(utc_offset))
}

/// What `reading` found, for `profile`'s device, in an upright image of
/// `width` × `height`.
fn scan_of(profile: &Profile, width: u32, height: u32, reading: Option<&Reading>) -> Scan {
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
    pub fn scan_frame(&self, frame: Frame) -> Result<FrameScan, ScanError> {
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
        Ok(FrameScan {
            scan: scan_of(
                &self.profile,
                image.width(),
                image.height(),
                reading.as_ref(),
            ),
            agreeing: agreement.agreeing() as u32,
            needed: agreement.needed() as u32,
            ready: agreement.agreed().is_some(),
            captured: agreement.taken(),
        })
    }

    /// The agreed reading as a record, taken `now` at the device's
    /// `utc_offset_seconds`, or `None` until enough frames agree. The same
    /// reading can't be captured again until the run breaks.
    pub fn capture(
        &self,
        now: SystemTime,
        utc_offset_seconds: i32,
    ) -> Result<Option<Record>, ScanError> {
        let utc_offset = offset(utc_offset_seconds)?;
        let record = self.agreement().take().map(|agreed| Record {
            taken: rfc3339(now, utc_offset),
            device: agreed.device,
            source: Source::Camera,
            values: agreed.values.into_iter().collect(),
            unreadable: Vec::new(),
            indicators: agreed.indicators.into_iter().collect(),
        });
        Ok(record)
    }

    /// Reads a saved photo's file contents on their own, apart from any run
    /// of camera frames, and makes a record of a complete reading. It is
    /// taken when the photo's EXIF data says, or else `now`. An EXIF time
    /// without a UTC offset is given the device's current one,
    /// `utc_offset_seconds`, which is an hour out across a daylight-saving
    /// change.
    pub fn read_photo(
        &self,
        bytes: Vec<u8>,
        now: SystemTime,
        utc_offset_seconds: i32,
    ) -> Result<PhotoScan, ScanError> {
        let utc_offset = offset(utc_offset_seconds)?;
        let photo =
            squintly::photo::decode(&bytes).map_err(|e| ScanError::BadPhoto(e.to_string()))?;
        let image = photo.image.to_luma8();
        let reading = read(&image, &self.profile).ok();
        let record = reading.as_ref().filter(|r| r.complete).map(|r| Record {
            taken: photo
                .taken
                .map_or_else(|| rfc3339(now, utc_offset), |t| t.rfc3339(utc_offset)),
            device: r.device.clone(),
            source: Source::Photo,
            values: r.values.clone().into_iter().collect(),
            unreadable: r.unreadable.clone(),
            indicators: r.indicators.clone().into_iter().collect(),
        });
        Ok(PhotoScan {
            scan: scan_of(
                &self.profile,
                image.width(),
                image.height(),
                reading.as_ref(),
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
    use std::time::Duration;

    use image::{GrayImage, Luma};

    use super::*;

    /// A synthetic time: 2000-01-01T15:00:00Z, which is 09:00 at UTC−6.
    fn noon() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(946_738_800)
    }

    const CENTRAL: i32 = -6 * 3600;

    fn sample(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/omron-upper-arm")
            .join(name);
        std::fs::read(path).unwrap()
    }

    fn upright_sample(name: &str, longer_side: u32) -> GrayImage {
        let image = squintly::photo::decode(&sample(name)).unwrap().image;
        image
            .resize(
                longer_side,
                longer_side,
                image::imageops::FilterType::Triangle,
            )
            .to_luma8()
    }

    /// `upright` as a camera would hand it over: lying on its side, to be
    /// turned 90° clockwise, with each row padded out to a wider stride.
    fn frame_of(upright: &GrayImage) -> Frame {
        let sideways = image::imageops::rotate270(upright);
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

    fn frame(name: &str) -> Frame {
        frame_of(&upright_sample(name, 1600))
    }

    #[test]
    fn captures_once_frames_agree() {
        let scanner = Scanner::new();
        for agreeing in 1..=3 {
            let frame = scanner.scan_frame(frame("08.jpg")).unwrap();
            assert!(frame.scan.complete);
            assert_eq!((frame.agreeing, frame.needed), (agreeing, 3));
            assert_eq!(frame.ready, agreeing == 3);
            assert_eq!(
                (frame.scan.width, frame.scan.height),
                (1205, 1600),
                "the scan is of the upright frame"
            );
            if agreeing < 3 {
                assert_eq!(scanner.capture(noon(), CENTRAL).unwrap(), None);
            }
        }
        let record = scanner.capture(noon(), CENTRAL).unwrap().unwrap();
        assert_eq!(record.taken, "2000-01-01T09:00:00-06:00");
        assert_eq!(record.source, Source::Camera);
        assert_eq!(record.device, "omron-upper-arm");
        assert_eq!(
            record.values,
            HashMap::from([
                ("systolic".to_owned(), 128),
                ("diastolic".to_owned(), 83),
                ("pulse".to_owned(), 76)
            ])
        );
        assert!(record.unreadable.is_empty());
        assert!(record.indicators["high"]);
        let held = scanner.scan_frame(frame("08.jpg")).unwrap();
        assert!(held.captured && !held.ready);
        assert_eq!(
            scanner.capture(noon(), CENTRAL).unwrap(),
            None,
            "holding still doesn't capture the same reading twice"
        );
        scanner.scan_frame(frame("04.jpg")).unwrap();
        for _ in 0..3 {
            scanner.scan_frame(frame("08.jpg")).unwrap();
        }
        assert!(
            scanner.capture(noon(), CENTRAL).unwrap().is_some(),
            "once the run breaks, it can be captured again"
        );
    }

    #[test]
    fn captures_from_camera_sized_frames() {
        let scanner = Scanner::new();
        let small = upright_sample("06.jpg", 640);
        for _ in 0..3 {
            scanner.scan_frame(frame_of(&small)).unwrap();
        }
        let record = scanner.capture(noon(), CENTRAL).unwrap().unwrap();
        assert_eq!(record.values["systolic"], 92);
    }

    #[test]
    fn a_different_frame_starts_the_run_over() {
        let scanner = Scanner::new();
        scanner.scan_frame(frame("08.jpg")).unwrap();
        scanner.scan_frame(frame("08.jpg")).unwrap();
        let frame = scanner.scan_frame(frame("04.jpg")).unwrap();
        assert_eq!(frame.agreeing, 1);
        assert_eq!(scanner.capture(noon(), CENTRAL).unwrap(), None);
    }

    #[test]
    fn frames_with_an_unreadable_field_never_agree() {
        let scanner = Scanner::new();
        let mut upright = upright_sample("08.jpg", 1600);
        let clean = scanner.scan_frame(frame_of(&upright)).unwrap();
        let systolic = &clean.scan.fields[0];
        assert_eq!(systolic.key, "systolic");

        // Glare over the systolic field's last digit.
        let (a, b) = (systolic.outline[1], systolic.outline[2]);
        let (x, y) = ((a.x + b.x) / 2.0 - 40.0, (a.y + b.y) / 2.0);
        for (px, py, pixel) in upright.enumerate_pixels_mut() {
            if (f64::from(px) - x).hypot(f64::from(py) - y) < 25.0 {
                *pixel = Luma([255]);
            }
        }
        for _ in 0..3 {
            let frame = scanner.scan_frame(frame_of(&upright)).unwrap();
            assert!(frame.scan.fields[0].unreadable);
            assert_eq!(frame.agreeing, 0);
        }
        assert_eq!(scanner.capture(noon(), CENTRAL).unwrap(), None);
    }

    /// Paints white, as glare would, over the disc of `radius` around the
    /// middle of `field`'s outline.
    fn glare_over(upright: &mut GrayImage, field: &FieldScan, radius: f64) {
        let x = field.outline.iter().map(|p| p.x).sum::<f64>() / 4.0;
        let y = field.outline.iter().map(|p| p.y).sum::<f64>() / 4.0;
        for (px, py, pixel) in upright.enumerate_pixels_mut() {
            if (f64::from(px) - x).hypot(f64::from(py) - y) < radius {
                *pixel = Luma([255]);
            }
        }
    }

    #[test]
    fn frames_with_an_unreadable_optional_field_never_agree() {
        let scanner = Scanner::new();
        let mut upright = upright_sample("07.jpg", 1600);
        let clean = scanner.scan_frame(frame_of(&upright)).unwrap().scan;
        let count = &clean.fields[3];
        assert_eq!(
            (count.key.as_str(), count.value),
            ("irregular_heartbeats", Some(2))
        );
        glare_over(&mut upright, count, 15.0);
        for _ in 0..3 {
            let frame = scanner.scan_frame(frame_of(&upright)).unwrap();
            assert!(frame.scan.complete && frame.scan.fields[3].unreadable);
            assert_eq!(frame.agreeing, 0);
        }
        assert_eq!(scanner.capture(noon(), CENTRAL).unwrap(), None);
    }

    #[test]
    fn outlines_land_on_the_display() {
        let scan = Scanner::new().scan_frame(frame("06.jpg")).unwrap().scan;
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
        let blank = Frame {
            width: 640,
            height: 480,
            row_stride: 640,
            rotation: 0,
            luma: vec![128; 640 * 480],
        };
        let frame = Scanner::new().scan_frame(blank).unwrap();
        assert!(frame.scan.display.is_empty() && !frame.scan.complete);
        assert!(
            frame
                .scan
                .fields
                .iter()
                .all(|f| f.value.is_none() && !f.unreadable)
        );
        assert_eq!(frame.agreeing, 0);
    }

    #[test]
    fn rejects_a_malformed_frame_or_offset() {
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
        assert_eq!(
            Scanner::new().capture(noon(), 100_000),
            Err(ScanError::BadOffset(100_000))
        );
    }

    #[test]
    fn reads_a_photo_with_its_own_record() {
        let photo = Scanner::new()
            .read_photo(sample("07.jpg"), noon(), CENTRAL)
            .unwrap();
        assert!(photo.scan.complete);
        let record = photo.record.unwrap();
        assert_eq!(record.values["irregular_heartbeats"], 2);
        assert_eq!(record.source, Source::Photo);
        assert_eq!(
            record.taken, "2000-01-01T09:00:00-06:00",
            "the samples carry no EXIF time, so the time given is used"
        );
    }

    #[test]
    fn rejects_a_file_that_is_no_photo() {
        assert!(matches!(
            Scanner::new().read_photo(b"not a photo".to_vec(), noon(), CENTRAL),
            Err(ScanError::BadPhoto(_))
        ));
    }

    #[test]
    fn records_round_trip_through_a_line() {
        let record = Record {
            taken: "2000-01-01T09:00:00-06:00".into(),
            device: "omron-upper-arm".into(),
            source: Source::Photo,
            values: HashMap::from([("systolic".to_owned(), 120), ("diastolic".to_owned(), 80)]),
            unreadable: vec!["pulse".into()],
            indicators: HashMap::from([("high".to_owned(), false)]),
        };
        let line = record_to_line(record.clone());
        assert_eq!(
            line,
            r#"{"taken":"2000-01-01T09:00:00-06:00","device":"omron-upper-arm","source":"photo","values":{"diastolic":80,"systolic":120},"unreadable":["pulse"],"indicators":{"high":false}}"#
        );
        assert_eq!(record_from_line(line).unwrap(), record);
        assert!(matches!(
            record_from_line("{}".into()),
            Err(ScanError::BadRecord(_))
        ));
    }
}
