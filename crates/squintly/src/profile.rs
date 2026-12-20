//! Device profiles: where a device's display shows each reading.
//!
//! Positions are in *display units*: the display window, seen head-on, spans
//! `0..width` across and `0..height` down.

use serde::{Deserialize, Serialize};

/// An axis-aligned rectangle in display units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Rect {
    pub const fn new(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn height(&self) -> f64 {
        self.bottom - self.top
    }

    pub fn translated(&self, dx: f64, dy: f64) -> Self {
        Self::new(
            self.left + dx,
            self.top + dy,
            self.right + dx,
            self.bottom + dy,
        )
    }
}

/// A number shown as seven-segment digits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NumberField {
    /// The key the reading is reported under, such as `systolic`.
    pub key: String,

    /// Whether a reading is incomplete without this field.
    pub required: bool,

    /// Each digit's box, most significant first. Leading digits may be blank.
    pub digits: Vec<Rect>,

    /// How thick the segments are, in display units.
    pub stroke: f64,

    /// The smallest and largest values that make sense for this field.
    pub range: (u32, u32),
}

/// An icon that is either shown or not, such as a warning symbol.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Indicator {
    pub key: String,
    pub area: Rect,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,

    /// The display window's size, in display units. Only its proportions
    /// matter.
    pub width: f64,
    pub height: f64,

    pub fields: Vec<NumberField>,
    pub indicators: Vec<Indicator>,

    /// Pairs of field keys whose first value must exceed the second whenever
    /// both are read, such as systolic over diastolic.
    pub descending: Vec<(String, String)>,
}

/// `count` digit boxes in a row, `pitch` apart, the last ending at `right`.
fn digit_row(count: usize, right: f64, top: f64, width: f64, height: f64, pitch: f64) -> Vec<Rect> {
    (0..count)
        .map(|i| {
            let left = right - width - pitch * (count - 1 - i) as f64;
            Rect::new(left, top, left + width, top + height)
        })
        .collect()
}

/// An Omron upper-arm blood pressure monitor whose square display shows
/// systolic, diastolic and pulse in three rows, with indicators beside them.
pub fn omron_upper_arm() -> Profile {
    let field = |key: &str, required: bool, digits: Vec<Rect>, stroke: f64, range: (u32, u32)| {
        NumberField {
            key: key.into(),
            required,
            digits,
            stroke,
            range,
        }
    };
    let indicator = |key: &str, area: Rect| Indicator {
        key: key.into(),
        area,
    };
    Profile {
        id: "omron-upper-arm".into(),
        name: "Omron upper-arm blood pressure monitor".into(),
        width: 648.0,
        height: 600.0,
        fields: vec![
            field(
                "systolic",
                true,
                digit_row(3, 398.0, 103.0, 77.0, 138.0, 99.0),
                16.0,
                (40, 300),
            ),
            field(
                "diastolic",
                true,
                digit_row(3, 396.0, 270.0, 77.0, 138.0, 99.0),
                16.0,
                (20, 200),
            ),
            field(
                "pulse",
                true,
                digit_row(3, 393.0, 437.0, 64.0, 117.0, 83.0),
                14.0,
                (20, 250),
            ),
            field(
                "irregular_heartbeats",
                false,
                vec![Rect::new(490.0, 339.0, 528.0, 402.0)],
                8.0,
                (1, 9),
            ),
        ],
        indicators: vec![
            indicator("high", Rect::new(426.0, 113.0, 476.0, 165.0)),
            indicator("irregular_heartbeat", Rect::new(427.0, 271.0, 478.0, 321.0)),
            indicator("sync", Rect::new(127.0, 36.0, 163.0, 75.0)),
        ],
        descending: vec![("systolic".into(), "diastolic".into())],
    }
}
