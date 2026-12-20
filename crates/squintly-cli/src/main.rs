//! `squintly`: reads the numbers off a device's display in photos.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};
use image::imageops::FilterType;
use image::{Rgb, RgbImage};
use imageproc::drawing::{draw_hollow_rect_mut, draw_line_segment_mut};
use imageproc::rect::Rect as PixelRect;
use serde::Serialize;
use squintly::geometry::Point;
use squintly::profile::{Profile, Rect, omron_upper_arm};
use squintly::read::{Reading, read};
use squintly::segments::segment_lines;

#[derive(Parser)]
#[command(version, about)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Read each photo and print what it shows, one JSON object per line.
    /// Exits with status 1 if any photo couldn't be read; its line says why.
    Read {
        /// The photos to read.
        #[arg(required = true)]
        photos: Vec<PathBuf>,

        /// Also write images showing where each photo was read, into this
        /// directory.
        #[arg(long, value_name = "DIR")]
        debug: Option<PathBuf>,
    },
}

const GREEN: Rgb<u8> = Rgb([0, 200, 0]);
const RED: Rgb<u8> = Rgb([230, 0, 0]);
const BLUE: Rgb<u8> = Rgb([0, 90, 255]);
const ORANGE: Rgb<u8> = Rgb([255, 150, 0]);
const MAGENTA: Rgb<u8> = Rgb([230, 0, 230]);

fn line(image: &mut RgbImage, a: Point, b: Point, color: Rgb<u8>) {
    draw_line_segment_mut(
        image,
        (a.x as f32, a.y as f32),
        (b.x as f32, b.y as f32),
        color,
    );
}

fn rect(image: &mut RgbImage, r: &Rect, color: Rgb<u8>) {
    let pixels = PixelRect::at(r.left as i32, r.top as i32)
        .of_size(r.width().max(1.0) as u32, r.height().max(1.0) as u32);
    draw_hollow_rect_mut(image, pixels, color);
}

/// Writes the photo with the display outlined, and the head-on display with
/// every digit boxed (magenta under glare, blue otherwise) and its segments
/// marked (green lit, red unlit), and every indicator boxed where it was
/// checked (green shown, orange not).
fn write_debug(
    dir: &Path,
    stem: &str,
    photo: &image::DynamicImage,
    reading: &Reading,
    profile: &Profile,
) -> anyhow::Result<()> {
    let scale = 1000.0 / f64::from(photo.width().max(photo.height()));
    let mut outline = photo.resize(1000, 1000, FilterType::Triangle).to_rgb8();
    for i in 0..4 {
        let (a, b) = (reading.window[i], reading.window[(i + 1) % 4]);
        let at = |p: Point| Point::new(p.x * scale, p.y * scale);
        line(&mut outline, at(a), at(b), GREEN);
    }
    outline.save(dir.join(format!("{stem}.window.jpg")))?;
    let mut display = image::DynamicImage::ImageLuma8(reading.display.clone()).to_rgb8();
    for field in reading.fields.values() {
        for digit in &field.digits {
            rect(
                &mut display,
                &digit.cell,
                if digit.obscured { MAGENTA } else { BLUE },
            );
            for (segment, (a, b)) in digit
                .segments
                .iter()
                .zip(segment_lines(&digit.cell, field.stroke))
            {
                let color = if segment.lit { GREEN } else { RED };
                line(&mut display, a, b, color);
            }
        }
    }
    let (dx, dy) = reading.indicator_shift;
    for indicator in &profile.indicators {
        let shown = reading
            .indicators
            .get(&indicator.key)
            .copied()
            .unwrap_or(false);
        rect(
            &mut display,
            &indicator.area.translated(dx, dy),
            if shown { GREEN } else { ORANGE },
        );
    }
    display.save(dir.join(format!("{stem}.display.png")))?;
    Ok(())
}

/// One line of `squintly read`'s output.
#[derive(Serialize)]
struct Line<'a> {
    photo: String,
    taken: Option<String>,

    #[serde(flatten)]
    reading: Option<&'a Reading>,

    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Reads each photo, printing a line for each, and returns how many couldn't
/// be read.
fn read_photos(photos: &[PathBuf], debug: Option<&Path>) -> anyhow::Result<usize> {
    let profile = omron_upper_arm();
    if let Some(dir) = debug {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let mut failures = 0;
    for path in photos {
        let loaded = squintly::photo::load(path);
        let result = loaded
            .as_ref()
            .map_err(|e| format!("loading the photo: {e}"))
            .and_then(|photo| read(&photo.image.to_luma8(), &profile).map_err(|e| e.to_string()));
        if let (Some(dir), Ok(photo), Ok(reading)) = (debug, &loaded, &result) {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy())
                .unwrap_or_default();
            write_debug(dir, &stem, &photo.image, reading, &profile)?;
        }
        failures += usize::from(result.is_err());
        let line = Line {
            photo: path.display().to_string(),
            taken: loaded
                .as_ref()
                .ok()
                .and_then(|p| p.taken)
                .map(|t| t.to_string()),
            reading: result.as_ref().ok(),
            error: result.as_ref().err().cloned(),
        };
        println!("{}", serde_json::to_string(&line)?);
    }
    Ok(failures)
}

fn main() -> anyhow::Result<ExitCode> {
    match Args::parse().command {
        Command::Read { photos, debug } => {
            let failures = read_photos(&photos, debug.as_deref())?;
            Ok(if failures == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
    }
}
