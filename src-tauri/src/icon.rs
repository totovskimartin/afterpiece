use image::{ImageBuffer, ImageEncoder, Rgba, RgbaImage};

pub fn color_from_name(name: &str) -> [u8; 3] {
    let mut h: u32 = 2166136261;
    for b in name.to_lowercase().bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    let r = 80 + (h as u8 % 140);
    let g = 90 + ((h >> 8) as u8 % 130);
    let b = 70 + ((h >> 16) as u8 % 150);
    [r, g, b]
}

pub fn color_hex(name: &str) -> String {
    let [r, g, b] = color_from_name(name);
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn identicon_png(seed: &str) -> Vec<u8> {
    let [r, g, b] = color_from_name(seed);
    let mut h: u32 = 2166136261;
    for byte in seed.to_lowercase().bytes() {
        h ^= byte as u32;
        h = h.wrapping_mul(16777619);
    }
    let size = 32u32;
    let mut img: RgbaImage = ImageBuffer::from_pixel(size, size, Rgba([18, 22, 28, 255]));
    let cell = 5u32;
    let origin = 3u32;
    for y in 0..5u32 {
        for x in 0..3u32 {
            let bit = (h >> (y * 3 + x)) & 1;
            if bit == 1 {
                fill_cell(&mut img, origin + x * cell, origin + y * cell, cell - 1, r, g, b);
                fill_cell(
                    &mut img,
                    origin + (4 - x) * cell,
                    origin + y * cell,
                    cell - 1,
                    r,
                    g,
                    b,
                );
            }
        }
    }
    let mut buf = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut buf);
    let _ = encoder.write_image(
        img.as_raw(),
        size,
        size,
        image::ExtendedColorType::Rgba8,
    );
    buf
}

fn fill_cell(img: &mut RgbaImage, x: u32, y: u32, dim: u32, r: u8, g: u8, b: u8) {
    for yy in y..y + dim {
        for xx in x..x + dim {
            if xx < img.width() && yy < img.height() {
                img.put_pixel(xx, yy, Rgba([r, g, b, 255]));
            }
        }
    }
}

pub fn png_to_base64(png: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(png)
}

pub fn jpeg_to_base64(jpeg: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(jpeg)
}

pub fn official_icon_png(_name: &str, _process: &str) -> Option<Vec<u8>> {
    None
}
