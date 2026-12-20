//! Loading a photo the way a viewer would show it, with its capture time.

use std::io::{BufReader, Cursor};
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader};

pub struct Photo {
    pub image: DynamicImage,

    /// When the photo was taken, from its EXIF data, as an ISO 8601 local
    /// time with the UTC offset appended when the photo records one.
    pub taken: Option<String>,
}

/// The EXIF capture time in `bytes`, if there is one.
fn capture_time(bytes: &[u8]) -> Option<String> {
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
    let offset = text(exif::Tag::OffsetTimeOriginal).unwrap_or_default();
    Some(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{offset}",
        when.year, when.month, when.day, when.hour, when.minute, when.second
    ))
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
            ascii(exif::Tag::DateTimeOriginal, "2026:12:12 22:01:19"),
            ascii(exif::Tag::OffsetTimeOriginal, "-06:00"),
        ]);
        let photo = decode(&bytes).unwrap();
        assert_eq!(photo.taken.as_deref(), Some("2026-12-12T22:01:19-06:00"));
    }

    #[test]
    fn reports_capture_time_without_offset() {
        let bytes = jpeg_with_exif(&[ascii(exif::Tag::DateTimeOriginal, "2026:12:12 22:01:19")]);
        let photo = decode(&bytes).unwrap();
        assert_eq!(photo.taken.as_deref(), Some("2026-12-12T22:01:19"));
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
