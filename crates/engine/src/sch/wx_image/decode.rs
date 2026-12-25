// Port of wxWidgets 3.3 src/common/imagpng.cpp (DoLoadPNGFile) and imagjpeg.cpp: the pixels, the resolution options, the alpha channel, the mask and the palette flag that wxImage::LoadFile gives.

use std::io::Cursor;

use super::{RESOLUTION_CM, Resolution, WxImage, bmp, gif};

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG_SIGNATURE: [u8; 2] = [0xff, 0xd8];

pub fn decode(bytes: &[u8]) -> Option<WxImage> {
    if bytes.starts_with(&PNG_SIGNATURE) {
        return decode_png(bytes);
    }
    if bytes.starts_with(&JPEG_SIGNATURE) {
        return decode_jpeg(bytes);
    }
    if bytes.starts_with(b"GIF") {
        return gif::decode(bytes);
    }
    if bytes.starts_with(b"BM") {
        return bmp::decode(bytes);
    }
    None
}

pub fn decodes(bytes: &[u8]) -> bool {
    if bytes.starts_with(&PNG_SIGNATURE) {
        return png_decodes(bytes);
    }
    if bytes.starts_with(&JPEG_SIGNATURE) {
        return jpeg_decodes(bytes);
    }
    decode(bytes).is_some()
}

fn libjpeg_start(bytes: &[u8]) -> Option<(mozjpeg::decompress::DecompressStarted<&[u8]>, bool)> {
    use mozjpeg::ColorSpace::{JCS_CMYK, JCS_RGB, JCS_YCCK};
    let header = mozjpeg::Decompress::new_mem(bytes).ok()?;
    let cmyk = matches!(header.color_space(), JCS_CMYK | JCS_YCCK);
    let started = header.to_colorspace(if cmyk { JCS_CMYK } else { JCS_RGB }).ok()?;
    Some((started, cmyk))
}

fn jpeg_decodes(bytes: &[u8]) -> bool {
    let rows = || {
        let (mut started, cmyk) = libjpeg_start(bytes)?;
        let mut row = vec![0u8; started.width() * if cmyk { 4 } else { 3 }];
        for _ in 0..started.height() {
            started.read_scanlines_into(&mut row[..]).ok()?;
        }
        started.finish().ok()
    };
    // Forced by libjpeg: a fatal decoding error leaves mozjpeg as an unwind.
    std::panic::catch_unwind(rows).is_ok_and(|read| read.is_some())
}

fn libjpeg_samples(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>, bool)> {
    let (mut started, cmyk) = libjpeg_start(bytes)?;
    let samples = started.read_scanlines::<u8>().ok()?;
    let (width, height) = (started.width(), started.height());
    started.finish().ok()?;
    Some((width, height, samples, cmyk))
}

fn cmyk_to_rgb(pixel: &[u8]) -> [u8; 3] {
    let k2 = i32::from(pixel[3]);
    std::array::from_fn(|channel| {
        let c = 255 - k2 + k2 * (255 - i32::from(pixel[channel])) / 255;
        if c > 255 { 0 } else { (255 - c) as u8 }
    })
}

fn decode_jpeg(bytes: &[u8]) -> Option<WxImage> {
    // Forced by libjpeg: a fatal decoding error leaves mozjpeg as an unwind.
    let (width, height, samples, cmyk) = std::panic::catch_unwind(|| libjpeg_samples(bytes)).ok()??;
    let rgb = if cmyk { samples.chunks_exact(4).flat_map(cmyk_to_rgb).collect() } else { samples };
    Some(WxImage { width, height, rgb, alpha: None, mask: None, palette: false, resolution: jfif_density(bytes) })
}

fn sample(row: &[u8], depth: png::BitDepth, at: usize) -> u8 {
    match depth {
        png::BitDepth::Eight => row[at],
        png::BitDepth::Sixteen => row[at * 2],
        png::BitDepth::One => {
            let bit = (row[at / 8] >> (7 - at % 8)) & 1;
            bit * 255
        }
        png::BitDepth::Two => {
            let value = (row[at / 4] >> (6 - 2 * (at % 4))) & 3;
            value * 85
        }
        png::BitDepth::Four => {
            let value = (row[at / 2] >> (4 - 4 * (at % 2))) & 15;
            value * 17
        }
    }
}

fn index(row: &[u8], depth: png::BitDepth, at: usize) -> usize {
    match depth {
        png::BitDepth::Eight => usize::from(row[at]),
        png::BitDepth::One => usize::from((row[at / 8] >> (7 - at % 8)) & 1),
        png::BitDepth::Two => usize::from((row[at / 4] >> (6 - 2 * (at % 4))) & 3),
        png::BitDepth::Four => usize::from((row[at / 2] >> (4 - 4 * (at % 2))) & 15),
        png::BitDepth::Sixteen => usize::from(row[at * 2]),
    }
}

fn png_reader(bytes: &[u8]) -> Option<png::Reader<Cursor<&[u8]>>> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::IDENTITY);
    decoder.ignore_checksums(false);
    decoder.read_info().ok()
}

fn png_decodes(bytes: &[u8]) -> bool {
    let Some(mut reader) = png_reader(bytes) else { return false };
    let info = reader.info();
    let (width, height) = info.size();
    if width == 0 || height == 0 || reader.output_buffer_size().is_none() {
        return false;
    }
    let every_index_has_a_colour = info.color_type != png::ColorType::Indexed
        || info.palette.as_deref().is_some_and(|palette| palette.len() / 3 >= 1 << info.bit_depth as u8);
    if !every_index_has_a_colour {
        return decode_png(bytes).is_some();
    }
    loop {
        match reader.next_row() {
            Ok(Some(_)) => {}
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
}

fn decode_png(bytes: &[u8]) -> Option<WxImage> {
    let mut reader = png_reader(bytes)?;
    let mut buffer = vec![0u8; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buffer).ok()?;
    let info = reader.info();
    let (width, height) = (frame.width as usize, frame.height as usize);
    if width == 0 || height == 0 {
        return None;
    }
    let depth = frame.bit_depth;
    let line = frame.line_size;
    let palette = info.palette.as_deref();
    let transparency = info.trns.as_deref();
    let mut rgb = Vec::with_capacity(width * height * 3);
    let mut alpha = Vec::new();
    let with_alpha = match frame.color_type {
        png::ColorType::GrayscaleAlpha | png::ColorType::Rgba => true,
        png::ColorType::Rgb | png::ColorType::Indexed | png::ColorType::Grayscale => transparency.is_some(),
    };
    let grey_key = match (frame.color_type, transparency) {
        (png::ColorType::Grayscale, Some(&[high, low, ..])) => Some(u16::from_be_bytes([high, low])),
        (png::ColorType::Grayscale, Some(&[low])) => Some(u16::from(low)),
        _ => None,
    };
    let key: Option<[u16; 3]> = match (frame.color_type, transparency) {
        (png::ColorType::Rgb, Some(trns)) if trns.len() >= 6 => Some([u16::from_be_bytes([trns[0], trns[1]]), u16::from_be_bytes([trns[2], trns[3]]), u16::from_be_bytes([trns[4], trns[5]])]),
        (png::ColorType::Rgb, Some(trns)) if trns.len() == 3 => Some([u16::from(trns[0]), u16::from(trns[1]), u16::from(trns[2])]),
        _ => None,
    };
    for y in 0..height {
        let row = &buffer[y * line..(y + 1) * line];
        for x in 0..width {
            match frame.color_type {
                png::ColorType::Grayscale => {
                    let value = sample(row, depth, x);
                    rgb.extend_from_slice(&[value, value, value]);
                    if with_alpha {
                        let stored = match depth {
                            png::BitDepth::Sixteen => u16::from_be_bytes([row[x * 2], row[x * 2 + 1]]),
                            _ => index(row, depth, x) as u16,
                        };
                        alpha.push(if grey_key == Some(stored) { 0 } else { 255 });
                    }
                }
                png::ColorType::GrayscaleAlpha => {
                    let value = sample(row, depth, x * 2);
                    rgb.extend_from_slice(&[value, value, value]);
                    alpha.push(sample(row, depth, x * 2 + 1));
                }
                png::ColorType::Rgb => {
                    rgb.extend_from_slice(&[sample(row, depth, x * 3), sample(row, depth, x * 3 + 1), sample(row, depth, x * 3 + 2)]);
                    if with_alpha {
                        let hit = key.is_some_and(|key| {
                            (0..3).all(|channel| match depth {
                                png::BitDepth::Sixteen => u16::from_be_bytes([row[(x * 3 + channel) * 2], row[(x * 3 + channel) * 2 + 1]]) == key[channel],
                                _ => u16::from(sample(row, depth, x * 3 + channel)) == key[channel],
                            })
                        });
                        alpha.push(if hit { 0 } else { 255 });
                    }
                }
                png::ColorType::Rgba => {
                    rgb.extend_from_slice(&[sample(row, depth, x * 4), sample(row, depth, x * 4 + 1), sample(row, depth, x * 4 + 2)]);
                    alpha.push(sample(row, depth, x * 4 + 3));
                }
                png::ColorType::Indexed => {
                    let at = index(row, depth, x);
                    let colours = palette?;
                    let entry = colours.get(at * 3..at * 3 + 3)?;
                    rgb.extend_from_slice(entry);
                    if with_alpha {
                        alpha.push(transparency.and_then(|trns| trns.get(at)).copied().unwrap_or(255));
                    }
                }
            }
        }
    }
    let resolution = match info.pixel_dims {
        Some(dimensions) if dimensions.unit == png::Unit::Meter => Resolution { x: (dimensions.xppu / 100) as i32, y: (dimensions.yppu / 100) as i32, unit: RESOLUTION_CM },
        Some(dimensions) => Resolution { x: dimensions.xppu as i32, y: dimensions.yppu as i32, unit: 0 },
        None => Resolution::default(),
    };
    Some(WxImage {
        width,
        height,
        rgb,
        alpha: alpha.iter().any(|&level| level != 255).then_some(alpha),
        mask: None,
        palette: frame.color_type == png::ColorType::Indexed,
        resolution,
    })
}

fn jfif_density(bytes: &[u8]) -> Resolution {
    let mut at = 2;
    while at + 4 <= bytes.len() && bytes[at] == 0xff {
        let marker = bytes[at + 1];
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        if marker == 0xe0 && bytes.get(at + 4..at + 9) == Some(b"JFIF\0") && length >= 16 && at + 2 + length <= bytes.len() {
            let unit = i32::from(bytes[at + 11]);
            let x = i32::from(u16::from_be_bytes([bytes[at + 12], bytes[at + 13]]));
            let y = i32::from(u16::from_be_bytes([bytes[at + 14], bytes[at + 15]]));
            return Resolution { x, y, unit };
        }
        if marker == 0xda {
            break;
        }
        at += 2 + length;
    }
    Resolution::default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub width: u32,
    pub height: u32,
    pub resolution: Resolution,
    pub pixels_per_metre: Option<u32>,
}

fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn png_header(data: &[u8]) -> Option<Header> {
    let (mut size, mut resolution, mut pixels_per_metre) = (None, Resolution::default(), None);
    let mut rest = data.get(PNG_SIGNATURE.len()..)?;
    while rest.len() >= 12 {
        let length = be32(rest) as usize;
        let body = rest.get(8..8 + length)?;
        match &rest[4..8] {
            b"IHDR" if length >= 8 => size = Some((be32(body), be32(&body[4..]))),
            b"pHYs" if length == 9 => {
                let (x, y) = (be32(body), be32(&body[4..]));
                pixels_per_metre = Some(x).filter(|_| body[8] == 1);
                resolution = if body[8] == 1 { Resolution { x: (x / 100) as i32, y: (y / 100) as i32, unit: RESOLUTION_CM } } else { Resolution { x: x as i32, y: y as i32, unit: 0 } };
            }
            b"IDAT" => break,
            _ => {}
        }
        rest = rest.get(12 + length..)?;
    }
    size.map(|(width, height)| Header { width, height, resolution, pixels_per_metre })
}

fn jpeg_header(data: &[u8]) -> Option<Header> {
    let mut at = 2;
    let (mut size, mut resolution) = (None, Resolution::default());
    while at + 4 <= data.len() && data[at] == 0xff {
        let marker = data[at + 1];
        let length = usize::from(u16::from_be_bytes([data[at + 2], data[at + 3]]));
        if marker == 0xe0 && data.get(at + 4..at + 9) == Some(b"JFIF\0") && length >= 16 && at + 2 + length <= data.len() {
            resolution = jfif_density(data);
        }
        if (0xc0..=0xcf).contains(&marker) && ![0xc4, 0xc8, 0xcc].contains(&marker) && at + 9 <= data.len() {
            size = Some((u32::from(u16::from_be_bytes([data[at + 7], data[at + 8]])), u32::from(u16::from_be_bytes([data[at + 5], data[at + 6]]))));
            break;
        }
        at += 2 + length;
    }
    size.map(|(width, height)| Header { width, height, resolution, pixels_per_metre: None })
}

fn bmp_header(data: &[u8]) -> Option<Header> {
    let desc = bmp::header(data)?;
    Some(Header { width: desc.width as u32, height: desc.height.unsigned_abs(), resolution: desc.resolution(), pixels_per_metre: None })
}

pub fn header(data: &[u8]) -> Option<Header> {
    if data.starts_with(&PNG_SIGNATURE) {
        png_header(data)
    } else if data.starts_with(&[0xff, 0xd8]) {
        jpeg_header(data)
    } else if data.starts_with(b"GIF") {
        gif::frame_size(data).map(|(width, height)| Header { width, height, resolution: Resolution::default(), pixels_per_metre: None })
    } else if data.starts_with(b"BM") {
        bmp_header(data)
    } else {
        None
    }
}
