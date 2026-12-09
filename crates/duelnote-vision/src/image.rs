//! A plain RGB image, the unit every reader works on.

/// Tightly packed 8-bit RGB pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Image {
    pub fn new(width: u32, height: u32, rgb: Vec<u8>) -> Self {
        assert_eq!(
            rgb.len(),
            (width * height * 3) as usize,
            "pixel data does not match the size"
        );
        Image { width, height, rgb }
    }

    pub fn filled(width: u32, height: u32, colour: [u8; 3]) -> Self {
        let rgb = colour
            .iter()
            .copied()
            .cycle()
            .take((width * height * 3) as usize)
            .collect();
        Image { width, height, rgb }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }

    /// Copies out a rectangle, clamped to the image.
    pub fn crop(&self, rect: PixelRect) -> Image {
        let x0 = rect.x.min(self.width);
        let y0 = rect.y.min(self.height);
        let x1 = (rect.x + rect.width).min(self.width);
        let y1 = (rect.y + rect.height).min(self.height);
        let (w, h) = (x1 - x0, y1 - y0);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in y0..y1 {
            let start = ((y * self.width + x0) * 3) as usize;
            rgb.extend_from_slice(&self.rgb[start..start + (w * 3) as usize]);
        }
        Image {
            width: w,
            height: h,
            rgb,
        }
    }

    /// Turns the image upside down (the phone can be held either way round).
    pub fn rotate_180(&self) -> Image {
        let mut rgb = Vec::with_capacity(self.rgb.len());
        for px in self.rgb.as_chunks::<3>().0.iter().rev() {
            rgb.extend_from_slice(px);
        }
        Image {
            width: self.width,
            height: self.height,
            rgb,
        }
    }

    /// Bilinear resize, sampling pixel centres.
    pub fn resize(&self, width: u32, height: u32) -> Image {
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        if self.width == 0 || self.height == 0 {
            return Image::filled(width, height, [0, 0, 0]);
        }
        let sx = self.width as f32 / width as f32;
        let sy = self.height as f32 / height as f32;
        for y in 0..height {
            let fy = ((y as f32 + 0.5) * sy - 0.5).max(0.);
            let y0 = (fy as u32).min(self.height - 1);
            let y1 = (y0 + 1).min(self.height - 1);
            let ty = fy - y0 as f32;
            for x in 0..width {
                let fx = ((x as f32 + 0.5) * sx - 0.5).max(0.);
                let x0 = (fx as u32).min(self.width - 1);
                let x1 = (x0 + 1).min(self.width - 1);
                let tx = fx - x0 as f32;
                let (a, b, c, d) = (
                    self.pixel(x0, y0),
                    self.pixel(x1, y0),
                    self.pixel(x0, y1),
                    self.pixel(x1, y1),
                );
                for ch in 0..3 {
                    let top = a[ch] as f32 * (1. - tx) + b[ch] as f32 * tx;
                    let bottom = c[ch] as f32 * (1. - tx) + d[ch] as f32 * tx;
                    rgb.push((top * (1. - ty) + bottom * ty).round() as u8);
                }
            }
        }
        Image { width, height, rgb }
    }
}

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> Image {
        Image::new(3, 2, (0..18).collect())
    }

    #[test]
    fn crops_and_clamps() {
        let c = ramp().crop(PixelRect {
            x: 1,
            y: 1,
            width: 10,
            height: 10,
        });
        assert_eq!((c.width, c.height), (2, 1));
        assert_eq!(c.rgb, vec![12, 13, 14, 15, 16, 17]);
    }

    #[test]
    fn rotates() {
        let r = ramp().rotate_180();
        assert_eq!(r.pixel(0, 0), [15, 16, 17]);
        assert_eq!(r.rotate_180(), ramp());
    }

    #[test]
    fn resize_keeps_flat_colour() {
        let img = Image::filled(7, 5, [10, 200, 30]).resize(20, 3);
        assert!(img.rgb.chunks(3).all(|p| p == [10, 200, 30]));
    }
}
