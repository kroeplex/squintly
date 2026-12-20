//! Loading a photo the way a viewer would show it, with its capture time.

use std::io::{BufReader, Cursor};
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader};
use time::format_description::BorrowedFormatItem;
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

/// `when` as RFC 3339, to the second.
pub fn format_rfc3339(when: OffsetDateTime) -> String {
    when.replace_nanosecond(0)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .expect("a whole-second time always formats as RFC 3339")
}

/// When a photo was taken, from its EXIF data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The local date and time.
    pub local: PrimitiveDateTime,

    /// The UTC offset, if the photo records one.
    pub offset: Option<UtcOffset>,
}

const LOCAL: &[BorrowedFormatItem<'_>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
const OFFSET: &[BorrowedFormatItem<'_>] =
    format_description!("[offset_hour sign:mandatory]:[offset_minute]");

impl Taken {
    /// The time as RFC 3339, at the photo's own offset or else at `fallback`.
    pub fn rfc3339(&self, fallback: UtcOffset) -> String {
        format_rfc3339(self.local.assume_offset(self.offset.unwrap_or(fallback)))
    }
}

/// ISO 8601, with the offset only if the photo records one.
impl std::fmt::Display for Taken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let local = self.local.format(LOCAL).map_err(|_| std::fmt::Error)?;
        let offset = self
            .offset
            .map(|o| o.format(OFFSET).map_err(|_| std::fmt::Error))
            .transpose()?
            .unwrap_or_default();
        write!(f, "{local}{offset}")
    }
}

pub struct Photo {
    pub image: DynamicImage,

    /// When the photo was taken, from its EXIF data.
    pub taken: Option<Taken>,
}

/// The EXIF capture time in `bytes`, if there is one.
fn capture_time(bytes: &[u8]) -> Option<Taken> {
    let exif = exif::Reader::new()
        .read_from_container(&mut BufReader::new(Cursor::new(bytes)))
        .ok()?;
    let text = |tag| {
        exif.get_field(tag, exif::In::PRIMARY)
            .and_then(|f| match &f.value {
                exif::Value::Ascii(parts) => parts
                    .first()
                    .map(|p| String::from_utf8_lossy(p).trim().to_owned()),
                _ => None,
            })
    };
    let when = text(exif::Tag::DateTimeOriginal)?;
    let when = exif::DateTime::from_ascii(when.as_bytes()).ok()?;
    let date = Date::from_calendar_date(
        i32::from(when.year),
        Month::try_from(when.month).ok()?,
        when.day,
    )
    .ok()?;
    let time = Time::from_hms(when.hour, when.minute, when.second).ok()?;
    Some(Taken {
        local: PrimitiveDateTime::new(date, time),
        offset: text(exif::Tag::OffsetTimeOriginal).and_then(|o| UtcOffset::parse(&o, OFFSET).ok()),
    })
}

/// Decodes the photo in `bytes`, turned upright per its EXIF orientation.
pub fn decode(bytes: &[u8]) -> image::ImageResult<Photo> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(Photo {
        image,
        taken: capture_time(bytes),
    })
}

/// Loads the photo at `path`, turned upright per its EXIF orientation.
pub fn load(path: &Path) -> image::ImageResult<Photo> {
    decode(&std::fs::read(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small JPEG carrying `fields` as EXIF.
    fn jpeg_with_exif(fields: &[exif::Field]) -> Vec<u8> {
        let mut writer = exif::experimental::Writer::new();
        for field in fields {
            writer.push_field(field);
        }
        let mut tiff = Cursor::new(Vec::new());
        writer.write(&mut tiff, false).unwrap();
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&image::RgbImage::new(8, 8))
            .unwrap();
        let payload = [b"Exif\0\0".as_slice(), tiff.get_ref()].concat();
        let length = u16::try_from(payload.len() + 2).unwrap().to_be_bytes();
        [&jpeg[..2], &[0xFF, 0xE1], &length, &payload, &jpeg[2..]].concat()
    }

    fn ascii(tag: exif::Tag, text: &str) -> exif::Field {
        exif::Field {
            tag,
            ifd_num: exif::In::PRIMARY,
            value: exif::Value::Ascii(vec![text.as_bytes().to_vec()]),
        }
    }

    #[test]
    fn reports_capture_time_with_offset() {
        let bytes = jpeg_with_exif(&[
            ascii(exif::Tag::DateTimeOriginal, "2000:01:02 03:04:05"),
            ascii(exif::Tag::OffsetTimeOriginal, "-06:00"),
        ]);
        let taken = decode(&bytes).unwrap().taken.unwrap();
        assert_eq!(taken.to_string(), "2000-01-02T03:04:05-06:00");
        assert_eq!(taken.rfc3339(UtcOffset::UTC), "2000-01-02T03:04:05-06:00");
    }

    #[test]
    fn reports_capture_time_without_offset() {
        let bytes = jpeg_with_exif(&[ascii(exif::Tag::DateTimeOriginal, "2000:01:02 03:04:05")]);
        let taken = decode(&bytes).unwrap().taken.unwrap();
        assert_eq!(taken.to_string(), "2000-01-02T03:04:05");
        let fallback = UtcOffset::from_hms(5, 30, 0).unwrap();
        assert_eq!(taken.rfc3339(fallback), "2000-01-02T03:04:05+05:30");
    }

    #[test]
    fn reports_no_capture_time_without_exif() {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&image::RgbImage::new(8, 8))
            .unwrap();
        assert_eq!(decode(&jpeg).unwrap().taken, None);
    }
}
