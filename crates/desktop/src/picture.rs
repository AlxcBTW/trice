//! Pictures of windows: scaled down to what a model reads well, written as
//! PNG, and mapped back to the screen for a click (ADR 0021).

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;

/// The longest side of a picture, in pixels. A model reads a larger one
/// only after it was scaled down, at the cost of waiting.
const LONG_EDGE: u32 = 1568;

/// The most pixels a picture holds: 1.15 megapixels.
const AREA: u64 = 1_150_000;

/// A rectangle on the screen, in the screen's own units: physical pixels on
/// Windows, points on macOS, where a display's pixels are points times its
/// backing scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// What a window showed at one moment, before it was scaled: RGB, three
/// bytes a pixel, row by row from the top. `rect` is where the window was on
/// the screen, in the screen's own units; `size` is the pixels `rgb` holds.
/// On Windows they are the same; on a macOS display with a backing scale of
/// 2, `size` is twice `rect`.
pub(crate) struct Frame {
    pub(crate) rect: Rect,
    pub(crate) size: (u32, u32),
    pub(crate) rgb: Vec<u8>,
}

/// Where the channels lie in the four bytes of a 32-bit pixel as an image
/// hands them over, for the layouts that occur in captures.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    red: usize,
    green: usize,
    blue: usize,
    /// The byte of the alpha channel, where the pixel has one that means
    /// something; a skipped byte is no alpha.
    alpha: Option<usize>,
}

#[cfg(any(target_os = "macos", test))]
impl Layout {
    /// The layout of a pixel from CoreGraphics' `CGImageAlphaInfo` and
    /// `CGImageByteOrderInfo` values, its bits per component and whether
    /// its components are floating point; `None` for any other form.
    pub(crate) fn of(
        alpha_info: u32,
        byte_order: u32,
        bits_per_component: usize,
        float: bool,
    ) -> Option<Self> {
        if bits_per_component != 8 || float {
            return None;
        }
        // The alpha byte comes first (premultiplied first, first, skip
        // first) or last (premultiplied last, last, skip last); only the
        // forms with a fourth byte are read.
        let (first, has_alpha) = match alpha_info {
            1 => (false, true),
            2 => (true, true),
            3 => (false, true),
            4 => (true, true),
            5 => (false, false),
            6 => (true, false),
            _ => return None,
        };
        // The byte order is that of the 32-bit word the pixel is read as:
        // little endian reverses the four bytes in memory.
        let little = match byte_order {
            0 | 0x4000 => false,
            0x2000 => true,
            _ => return None,
        };
        // The channel order of the word, from its most significant byte.
        let word = match first {
            true => [None, Some(0), Some(1), Some(2)],
            false => [Some(0), Some(1), Some(2), None],
        };
        let mut at = [0usize; 3];
        let mut alpha = None;
        for (i, channel) in word.into_iter().enumerate() {
            let byte = if little { 3 - i } else { i };
            match channel {
                Some(c) => at[c] = byte,
                None => alpha = has_alpha.then_some(byte),
            }
        }
        Some(Self {
            red: at[0],
            green: at[1],
            blue: at[2],
            alpha,
        })
    }

    /// The RGB of `width` by `height` pixels held in `data`, whose rows are
    /// `row` bytes apart; `None` when `data` is too short for that.
    pub(crate) fn rgb(
        self,
        data: &[u8],
        row: usize,
        width: usize,
        height: usize,
    ) -> Option<Vec<u8>> {
        if row < width * 4 || data.len() < row * height.saturating_sub(1) + width * 4 {
            return None;
        }
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            for pixel in data[y * row..y * row + width * 4].as_chunks::<4>().0 {
                rgb.extend([pixel[self.red], pixel[self.green], pixel[self.blue]]);
            }
        }
        Some(rgb)
    }

    /// Whether every pixel of `data` is fully transparent, which is what a
    /// window that hides its content from capture comes out as. Without an
    /// alpha channel it cannot be told from a black window, so it is false.
    pub(crate) fn is_transparent(
        self,
        data: &[u8],
        row: usize,
        width: usize,
        height: usize,
    ) -> bool {
        let Some(alpha) = self.alpha else {
            return false;
        };
        (0..height).all(|y| {
            data.get(y * row..y * row + width * 4).is_some_and(|line| {
                line.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[alpha] == 0)
            })
        })
    }
}

/// A picture of a window: what the model gets, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    /// The app the window belongs to, by the name the user knows it by.
    pub app: String,
    /// The picture, as a PNG file.
    pub png: Vec<u8>,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Where the window was on the screen, which the picture is a smaller
    /// copy of.
    pub(crate) rect: Rect,
}

impl Shot {
    /// The picture of `frame`, scaled to fit.
    pub(crate) fn of(app: &str, frame: &Frame) -> Self {
        let (width, height) = frame.size;
        let (to_width, to_height) = fit(width, height);
        let rgb = shrink(&frame.rgb, (width, height), (to_width, to_height));
        Self {
            app: app.to_owned(),
            png: png(&rgb, to_width, to_height),
            width: to_width,
            height: to_height,
            rect: frame.rect,
        }
    }

    /// The spot on the screen that the pixel (`x`, `y`) of the picture
    /// shows, the middle of what that pixel covers; none outside the
    /// picture.
    pub(crate) fn on_screen(&self, x: u32, y: u32) -> Option<(i32, i32)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = |pixel: u32, from: u32, to: u32, start: i32| {
            // The middle of the pixel, in the window's own pixels.
            let middle = (u64::from(pixel) * 2 + 1) * u64::from(from) / (u64::from(to) * 2);
            start + middle as i32
        };
        Some((
            at(x, self.rect.width, self.width, self.rect.left),
            at(y, self.rect.height, self.height, self.rect.top),
        ))
    }
}

/// The size `width` by `height` pixels is scaled to: no larger than it is,
/// at most 1568 on the longer side and 1.15 megapixels in all, and never
/// empty.
pub(crate) fn fit(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let by_edge = f64::from(LONG_EDGE) / w.max(h);
    let by_area = (AREA as f64 / (w * h)).sqrt();
    let scale = by_edge.min(by_area).min(1.0);
    // The small sum makes up for a product that lands just under a whole.
    let down = |side: f64| ((side * scale + 1e-9).floor() as u32).max(1);
    (down(w), down(h))
}

/// `rgb`, a picture `from` pixels large, scaled to `to` pixels with a box
/// filter: each new pixel is the average of the pixels it covers.
pub(crate) fn shrink(rgb: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    if from == to {
        return rgb.to_vec();
    }
    let (from_w, from_h) = (from.0 as usize, from.1 as usize);
    let (to_w, to_h) = (to.0 as usize, to.1 as usize);
    // The source pixels one new pixel covers along one axis.
    let span = |i: usize, new: usize, old: usize| {
        let start = i * old / new;
        let end = ((i + 1) * old).div_ceil(new).clamp(start + 1, old);
        start..end
    };
    let mut out = Vec::with_capacity(to_w * to_h * 3);
    for row in 0..to_h {
        let rows = span(row, to_h, from_h);
        for column in 0..to_w {
            let columns = span(column, to_w, from_w);
            let mut sum = [0u64; 3];
            for y in rows.clone() {
                for x in columns.clone() {
                    let at = (y * from_w + x) * 3;
                    for (total, byte) in sum.iter_mut().zip(&rgb[at..at + 3]) {
                        *total += u64::from(*byte);
                    }
                }
            }
            let count = (rows.len() * columns.len()) as u64;
            out.extend(sum.iter().map(|total| ((total + count / 2) / count) as u8));
        }
    }
    out
}

/// `rgb`, `width` by `height` pixels, three bytes each, as a PNG file:
/// each row filtered with Sub, which makes flat areas compress well.
pub(crate) fn png(rgb: &[u8], width: u32, height: u32) -> Vec<u8> {
    const BYTES: usize = 3;
    let row = width as usize * BYTES;
    let mut filtered = Vec::with_capacity((row + 1) * height as usize);
    for line in rgb.chunks_exact(row) {
        filtered.push(1);
        for (i, byte) in line.iter().enumerate() {
            let left = if i >= BYTES { line[i - BYTES] } else { 0 };
            filtered.push(byte.wrapping_sub(left));
        }
    }
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::default());
    zlib.write_all(&filtered).expect("writing to memory");
    let packed = zlib.finish().expect("writing to memory");

    let mut header = Vec::with_capacity(13);
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    // 8 bits a channel, colour type 2 (RGB), no interlacing.
    header.extend([8, 2, 0, 0, 0]);

    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut file, b"IHDR", &header);
    chunk(&mut file, b"IDAT", &packed);
    chunk(&mut file, b"IEND", &[]);
    file
}

/// Appends a PNG chunk: its length, name, data and the CRC of name and data.
fn chunk(file: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    file.extend((data.len() as u32).to_be_bytes());
    file.extend(name);
    file.extend(data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(name);
    crc.update(data);
    file.extend(crc.finalize().to_be_bytes());
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    /// A PNG's chunks, each name with its data, after checking the
    /// signature and every CRC.
    fn chunks(file: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
        assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
        let mut found = Vec::new();
        let mut at = 8;
        while at < file.len() {
            let length = u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
            let name: [u8; 4] = file[at + 4..at + 8].try_into().unwrap();
            let data = file[at + 8..at + 8 + length].to_vec();
            let crc =
                u32::from_be_bytes(file[at + 8 + length..at + 12 + length].try_into().unwrap());
            let mut check = crc32fast::Hasher::new();
            check.update(&name);
            check.update(&data);
            assert_eq!(
                crc,
                check.finalize(),
                "CRC of {}",
                String::from_utf8_lossy(&name)
            );
            found.push((name, data));
            at += 12 + length;
        }
        found
    }

    #[test]
    fn a_png_has_its_signature_header_rows_and_end() {
        // 4 by 2 pixels: a gradient on the first row, flat on the second.
        let rgb: Vec<u8> = (0..4u8)
            .flat_map(|x| [x * 60, 255 - x * 10, 7])
            .chain([9; 12])
            .collect();
        let file = png(&rgb, 4, 2);
        let found = chunks(&file);
        let names: Vec<&[u8]> = found.iter().map(|(name, _)| name.as_slice()).collect();
        assert_eq!(names, [b"IHDR".as_slice(), b"IDAT", b"IEND"]);
        let header = &found[0].1;
        assert_eq!(header[..4], 4u32.to_be_bytes());
        assert_eq!(header[4..8], 2u32.to_be_bytes());
        assert_eq!(header[8..], [8, 2, 0, 0, 0]);
        assert!(found[2].1.is_empty());

        let mut rows = Vec::new();
        flate2::read::ZlibDecoder::new(found[1].1.as_slice())
            .read_to_end(&mut rows)
            .unwrap();
        // Each row: the filter type 1 (Sub), then each byte less the byte
        // of the pixel to its left.
        assert_eq!(rows.len(), 2 * (1 + 12));
        for (y, row) in rows.chunks(13).enumerate() {
            assert_eq!(row[0], 1);
            let original = &rgb[y * 12..(y + 1) * 12];
            for i in 0..12 {
                let left = if i >= 3 { original[i - 3] } else { 0 };
                assert_eq!(
                    row[1 + i],
                    original[i].wrapping_sub(left),
                    "row {y} byte {i}"
                );
            }
        }
    }

    #[test]
    fn a_picture_is_scaled_to_the_long_edge_and_the_area() {
        assert_eq!(
            fit(1280, 800),
            (1280, 800),
            "small pictures stay as they are"
        );
        // 1568 on the long side would be 1568 * 1176 = 1.84 MP, over the area.
        let (w, h) = fit(1920, 1440);
        assert!(u64::from(w) * u64::from(h) <= 1_150_000 && w.max(h) <= 1568);
        assert_eq!((w, h), (1238, 928));
        // A wide screen is held by its long edge.
        let (w, h) = fit(3840, 800);
        assert_eq!((w, h), (1568, 326));
        let (w, h) = fit(3840, 2160);
        assert!(u64::from(w) * u64::from(h) <= 1_150_000 && w.max(h) <= 1568);
        assert_eq!(fit(0, 0), (1, 1));
        assert_eq!(fit(4000, 1), (1568, 1));
    }

    #[test]
    fn scaling_down_averages_the_pixels_each_new_one_covers() {
        // 4 by 2: black and white columns; halved, each column pair is grey.
        let rgb: Vec<u8> = [0u8, 255, 0, 255]
            .iter()
            .cycle()
            .take(8)
            .flat_map(|v| [*v, *v, *v])
            .collect();
        let small = shrink(&rgb, (4, 2), (2, 1));
        assert_eq!(small, [128; 6]);
        assert_eq!(shrink(&rgb, (4, 2), (4, 2)), rgb);
        // An uneven ratio still covers every source pixel once or twice and
        // keeps flat colour flat.
        let flat = vec![200; 7 * 5 * 3];
        assert_eq!(shrink(&flat, (7, 5), (3, 2)), vec![200; 3 * 2 * 3]);
        // A whole row of one colour stays that colour, row by row.
        let rows: Vec<u8> = (0..3u8).flat_map(|y| vec![y * 100; 3 * 2]).collect();
        assert_eq!(shrink(&rows, (2, 3), (2, 1))[0], 100);
    }

    #[test]
    fn the_layouts_of_a_capture_are_told_apart() {
        // Premultiplied first, 32 little: bytes in memory are B, G, R, A.
        let bgra = Layout::of(2, 2 << 12, 8, false).unwrap();
        assert_eq!(bgra.rgb(&[1, 2, 3, 255], 4, 1, 1), Some(vec![3, 2, 1]));
        // Premultiplied last, default order: R, G, B, A.
        let rgba = Layout::of(1, 0, 8, false).unwrap();
        assert_eq!(rgba.rgb(&[1, 2, 3, 255], 4, 1, 1), Some(vec![1, 2, 3]));
        // Skip first, 32 big: x, R, G, B.
        let xrgb = Layout::of(6, 4 << 12, 8, false).unwrap();
        assert_eq!(xrgb.rgb(&[0, 1, 2, 3], 4, 1, 1), Some(vec![1, 2, 3]));
        // Last, 32 little: A, B, G, R.
        let abgr = Layout::of(3, 2 << 12, 8, false).unwrap();
        assert_eq!(abgr.rgb(&[255, 1, 2, 3], 4, 1, 1), Some(vec![3, 2, 1]));
        // Others are refused: no alpha slot, 16-bit order, wide or float
        // components.
        assert_eq!(Layout::of(0, 0, 8, false), None);
        assert_eq!(Layout::of(2, 1 << 12, 8, false), None);
        assert_eq!(Layout::of(2, 2 << 12, 16, false), None);
        assert_eq!(Layout::of(2, 2 << 12, 8, true), None);
    }

    #[test]
    fn rows_are_read_by_their_stride_and_short_data_is_refused() {
        let layout = Layout::of(2, 2 << 12, 8, false).unwrap();
        // Two pixels a row, eight bytes of padding after each.
        let mut data = vec![0u8; 24 + 8];
        data[..4].copy_from_slice(&[1, 2, 3, 255]);
        data[16..20].copy_from_slice(&[4, 5, 6, 255]);
        assert_eq!(layout.rgb(&data, 16, 1, 2), Some(vec![3, 2, 1, 6, 5, 4]));
        assert_eq!(layout.rgb(&data[..10], 16, 1, 2), None);
        assert_eq!(layout.rgb(&data, 3, 1, 2), None);
    }

    #[test]
    fn a_black_window_is_a_picture_and_a_transparent_one_is_nothing() {
        let layout = Layout::of(2, 2 << 12, 8, false).unwrap();
        let black = [0, 0, 0, 255, 0, 0, 0, 255];
        let nothing = [0u8; 8];
        assert!(!layout.is_transparent(&black, 8, 2, 1));
        assert!(layout.is_transparent(&nothing, 8, 2, 1));
        // Without an alpha channel, all zero is a black window.
        let skipped = Layout::of(6, 2 << 12, 8, false).unwrap();
        assert!(!skipped.is_transparent(&nothing, 8, 2, 1));
    }

    #[test]
    fn a_point_in_the_picture_maps_back_to_the_middle_of_what_it_covers() {
        let frame = Frame {
            rect: Rect {
                left: 100,
                top: -50,
                width: 3000,
                height: 2000,
            },
            size: (3000, 2000),
            rgb: vec![0; 3000 * 2000 * 3],
        };
        let shot = Shot::of("Test", &frame);
        assert_eq!((shot.width, shot.height), (1313, 875));
        assert_eq!(shot.rect, frame.rect);
        // Corners and middle land inside the window, never outside it.
        let (x, y) = shot.on_screen(0, 0).unwrap();
        assert_eq!((x, y), (101, -49));
        let (x, y) = shot.on_screen(shot.width - 1, shot.height - 1).unwrap();
        assert!((100..3100).contains(&x) && (-50..1950).contains(&y));
        assert_eq!(x, 100 + 2998);
        let (x, y) = shot.on_screen(656, 437).unwrap();
        assert!((x - 1600).abs() <= 2 && (y - 950).abs() <= 2, "{x} {y}");
        assert_eq!(shot.on_screen(shot.width, 0), None);
        assert_eq!(shot.on_screen(0, shot.height), None);
        // Not scaled: a pixel maps to itself.
        let small = Frame {
            rect: Rect {
                left: 10,
                top: 20,
                width: 4,
                height: 3,
            },
            size: (4, 3),
            rgb: vec![0; 4 * 3 * 3],
        };
        let shot = Shot::of("Test", &small);
        assert_eq!(shot.on_screen(3, 2), Some((13, 22)));
        // A backing scale of 2: the window is 800 by 600 points and the
        // picture holds 1600 by 1200 pixels, so a pixel is half a point.
        let retina = Frame {
            rect: Rect {
                left: -400,
                top: 30,
                width: 800,
                height: 600,
            },
            size: (1600, 1200),
            rgb: vec![0; 1600 * 1200 * 3],
        };
        let shot = Shot::of("Test", &retina);
        assert_eq!((shot.width, shot.height), (1238, 928));
        let (x, y) = shot.on_screen(shot.width / 2, shot.height / 2).unwrap();
        assert!(x.abs() <= 1 && (y - 330).abs() <= 1, "{x} {y}");
        let (x, y) = shot.on_screen(shot.width - 1, shot.height - 1).unwrap();
        assert!(
            (-400..400).contains(&x) && (30..630).contains(&y),
            "{x} {y}"
        );
    }
}
