//! Waiting for consecutive camera frames to agree before taking a reading.
//!
//! One frame can misread in a way the next one doesn't: a passing reflection,
//! motion blur, a frame caught as the display changes. A reading is taken only
//! once several frames in a row are complete, with nothing unreadable, and
//! read the same values. A misread that every frame repeats, such as one from
//! steady glare, gets past agreement; the reader itself has to catch those.

use std::collections::BTreeMap;

use crate::read::Reading;

/// What a frame read, as far as agreement goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub device: String,
    pub values: BTreeMap<String, u32>,
    pub indicators: BTreeMap<String, bool>,
}

impl From<&Reading> for Seen {
    fn from(reading: &Reading) -> Self {
        Self {
            device: reading.device.clone(),
            values: reading.values.clone(),
            indicators: reading.indicators.clone(),
        }
    }
}

/// The run of consecutive frames that are complete and read the same values.
pub struct Agreement {
    needed: usize,
    run: Vec<Seen>,

    /// Whether this run's reading has been taken. It can't be taken again
    /// until the run breaks, so holding the phone still doesn't store it
    /// twice.
    taken: bool,
}

impl Agreement {
    /// Waits for `needed` frames in a row to agree.
    pub fn new(needed: usize) -> Self {
        Self {
            needed: needed.max(1),
            run: Vec::new(),
            taken: false,
        }
    }

    pub fn needed(&self) -> usize {
        self.needed
    }

    /// How many frames in a row agree so far, up to [`needed`](Self::needed).
    pub fn agreeing(&self) -> usize {
        self.run.len()
    }

    /// Takes what a frame that counts read, or `None` for one that doesn't.
    /// A frame that doesn't count ends the run; one that read different values
    /// starts a new one.
    fn push_seen(&mut self, seen: Option<Seen>) {
        match seen {
            Some(seen) => {
                let continues = self
                    .run
                    .last()
                    .is_some_and(|last| last.device == seen.device && last.values == seen.values);
                if !continues {
                    self.run.clear();
                    self.taken = false;
                }
                if self.run.len() == self.needed {
                    self.run.remove(0);
                }
                self.run.push(seen);
            }
            None => {
                self.run.clear();
                self.taken = false;
            }
        }
    }

    /// Takes the next frame's reading, or `None` for a frame with no display
    /// found in it. Only a complete reading with nothing unreadable counts:
    /// the user can move the phone until a field reads.
    pub fn push(&mut self, reading: Option<&Reading>) {
        let counts = |r: &&Reading| r.complete && r.unreadable.is_empty();
        self.push_seen(reading.filter(counts).map(Seen::from));
    }

    /// Whether this run's reading has been taken.
    pub fn taken(&self) -> bool {
        self.taken
    }

    /// The agreed reading, once enough frames agree and until it is taken:
    /// their shared values, and each indicator as most of them saw it, since
    /// an icon may blink.
    pub fn agreed(&self) -> Option<Seen> {
        let last = self
            .run
            .last()
            .filter(|_| self.run.len() >= self.needed && !self.taken)?;
        let indicators = last
            .indicators
            .keys()
            .map(|key| {
                let shown = self
                    .run
                    .iter()
                    .filter(|seen| seen.indicators.get(key).copied().unwrap_or(false))
                    .count();
                (key.clone(), 2 * shown > self.run.len())
            })
            .collect();
        Some(Seen {
            device: last.device.clone(),
            values: last.values.clone(),
            indicators,
        })
    }

    /// Takes the agreed reading, if there is one. The same reading can't be
    /// taken again until the run breaks.
    pub fn take(&mut self) -> Option<Seen> {
        let agreed = self.agreed()?;
        self.taken = true;
        Some(agreed)
    }

    /// Forgets the run.
    pub fn reset(&mut self) {
        self.run.clear();
        self.taken = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(systolic: u32, high: bool) -> Option<Seen> {
        Some(Seen {
            device: "monitor".into(),
            values: [("systolic".to_owned(), systolic)].into(),
            indicators: [("high".to_owned(), high)].into(),
        })
    }

    #[test]
    fn agrees_once_enough_frames_in_a_row_match() {
        let mut agreement = Agreement::new(3);
        agreement.push_seen(seen(120, false));
        agreement.push_seen(seen(120, false));
        assert_eq!(agreement.agreed(), None);
        agreement.push_seen(seen(120, false));
        assert_eq!(agreement.agreed().unwrap().values["systolic"], 120);
        assert_eq!(agreement.agreeing(), 3);
    }

    #[test]
    fn a_different_reading_starts_over() {
        let mut agreement = Agreement::new(3);
        for systolic in [120, 120, 126, 126] {
            agreement.push_seen(seen(systolic, false));
        }
        assert_eq!(agreement.agreeing(), 2);
        assert_eq!(agreement.agreed(), None);
    }

    #[test]
    fn an_incomplete_frame_ends_the_run() {
        let mut agreement = Agreement::new(3);
        agreement.push_seen(seen(120, false));
        agreement.push_seen(seen(120, false));
        agreement.push_seen(None);
        agreement.push_seen(seen(120, false));
        assert_eq!(agreement.agreeing(), 1);
        assert_eq!(agreement.agreed(), None);
    }

    #[test]
    fn indicators_go_by_most_of_the_run() {
        let mut agreement = Agreement::new(3);
        for high in [true, false, true] {
            agreement.push_seen(seen(150, high));
        }
        assert!(agreement.agreed().unwrap().indicators["high"]);
        agreement.push_seen(seen(150, false));
        assert!(!agreement.agreed().unwrap().indicators["high"]);
    }

    #[test]
    fn a_reading_is_taken_once_per_run() {
        let mut agreement = Agreement::new(2);
        agreement.push_seen(seen(120, false));
        agreement.push_seen(seen(120, false));
        assert!(agreement.take().is_some());
        agreement.push_seen(seen(120, false));
        agreement.push_seen(seen(120, false));
        assert!(agreement.taken());
        assert_eq!(
            agreement.take(),
            None,
            "holding still doesn't take it again"
        );
        agreement.push_seen(None);
        agreement.push_seen(seen(120, false));
        agreement.push_seen(seen(120, false));
        assert!(agreement.take().is_some(), "after the run breaks, it can");
    }

    #[test]
    fn reset_forgets_the_run() {
        let mut agreement = Agreement::new(2);
        agreement.push_seen(seen(120, false));
        agreement.push_seen(seen(120, false));
        agreement.reset();
        assert_eq!(agreement.agreed(), None);
    }
}
