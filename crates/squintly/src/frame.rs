//! Camera frames: the brightness plane a phone camera hands over, turned
//! upright.

use image::GrayImage;

#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    /// The buffer is shorter than the frame's rows need.
    TooShort { needed: usize, got: usize },

    /// The row stride is less than the frame's width.
    NarrowStride,

    /// The rotation isn't a multiple of 90 degrees.
    Rotation(u32),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooShort { needed, got } => {
                write!(f, "frame buffer has {got} bytes, needs {needed}")
            }
            Self::NarrowStride => write!(f, "row stride is less than the frame's width"),
            Self::Rotation(degrees) => {
                write!(f, "rotation of {degrees} degrees isn't a multiple of 90")
            }
        }
    }
}

impl std::error::Error for FrameError {}

/// The upright image of a frame's brightness plane, as camera APIs hand it
/// over: `height` rows of `width` bytes, each starting `row_stride` bytes after
/// the last, to be turned `rotation` degrees clockwise to stand upright.
pub fn upright(
    luma: &[u8],
    width: u32,
    height: u32,
    row_stride: u32,
    rotation: u32,
) -> Result<GrayImage, FrameError> {
    if row_stride < width {
        return Err(FrameError::NarrowStride);
    }
    if !rotation.is_multiple_of(90) {
        return Err(FrameError::Rotation(rotation));
    }
    let (w, h, stride) = (width as usize, height as usize, row_stride as usize);
    let needed = if h == 0 { 0 } else { stride * (h - 1) + w };
    if luma.len() < needed {
        return Err(FrameError::TooShort {
            needed,
            got: luma.len(),
        });
    }
    let at = |x: u32, y: u32| luma[y as usize * stride + x as usize];
    let image = match rotation % 360 {
        0 => GrayImage::from_fn(width, height, |x, y| image::Luma([at(x, y)])),
        90 => GrayImage::from_fn(height, width, |x, y| image::Luma([at(y, height - 1 - x)])),
        180 => GrayImage::from_fn(width, height, |x, y| {
            image::Luma([at(width - 1 - x, height - 1 - y)])
        }),
        _ => GrayImage::from_fn(height, width, |x, y| image::Luma([at(width - 1 - y, x)])),
    };
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3×2 frame with a padded stride of 4:
    ///
    /// ```text
    /// 1 2 3
    /// 4 5 6
    /// ```
    const FRAME: [u8; 7] = [1, 2, 3, 0, 4, 5, 6];

    fn rows(image: &GrayImage) -> Vec<Vec<u8>> {
        (0..image.height())
            .map(|y| {
                (0..image.width())
                    .map(|x| image.get_pixel(x, y).0[0])
                    .collect()
            })
            .collect()
    }

    #[test]
    fn turns_frames_upright() {
        let turned = |rotation| rows(&upright(&FRAME, 3, 2, 4, rotation).unwrap());
        assert_eq!(turned(0), [vec![1, 2, 3], vec![4, 5, 6]]);
        assert_eq!(turned(90), [vec![4, 1], vec![5, 2], vec![6, 3]]);
        assert_eq!(turned(180), [vec![6, 5, 4], vec![3, 2, 1]]);
        assert_eq!(turned(270), [vec![3, 6], vec![2, 5], vec![1, 4]]);
        assert_eq!(turned(360), turned(0));
    }

    #[test]
    fn rejects_malformed_frames() {
        assert_eq!(
            upright(&FRAME[..6], 3, 2, 4, 0),
            Err(FrameError::TooShort { needed: 7, got: 6 })
        );
        assert_eq!(upright(&FRAME, 3, 2, 2, 0), Err(FrameError::NarrowStride));
        assert_eq!(upright(&FRAME, 3, 2, 4, 45), Err(FrameError::Rotation(45)));
    }
}
