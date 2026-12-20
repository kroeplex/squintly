//! Reads every sample photo and checks it against the reading transcribed by
//! hand in its directory's `readings.json`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;
use squintly::profile::omron_upper_arm;
use squintly::read::read;

#[derive(Debug, Deserialize, PartialEq)]
struct Expected {
    values: BTreeMap<String, u32>,
    indicators: BTreeMap<String, bool>,
}

#[test]
fn reads_every_omron_sample() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/omron-upper-arm");
    let expected: BTreeMap<String, Expected> =
        serde_json::from_slice(&std::fs::read(dir.join("readings.json")).unwrap()).unwrap();
    assert!(!expected.is_empty());
    let profile = omron_upper_arm();
    let failures: Vec<String> = expected
        .iter()
        .filter_map(|(name, expected)| {
            let photo = squintly::photo::load(&dir.join(name)).unwrap();
            let reading = read(&photo.image.to_luma8(), &profile).unwrap();
            let actual = Expected {
                values: reading.values,
                indicators: reading.indicators,
            };
            (actual != *expected || !reading.complete)
                .then(|| format!("{name}: read {actual:?}, expected {expected:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
