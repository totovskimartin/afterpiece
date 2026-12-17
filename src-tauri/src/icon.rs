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

macro_rules! bundled_png {
    ($file:expr) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/assets/games/",
            $file
        ))
    };
}

pub fn official_icon_png(name: &str, process: &str) -> Option<Vec<u8>> {
    let game = crate::detect::games::resolve(name, process)?;
    let bytes: &[u8] = match game.slug {
        "cs2" => bundled_png!("cs2.png"),
        "valorant" => bundled_png!("valorant.png"),
        "lol" => bundled_png!("lol.png"),
        "fortnite" => bundled_png!("fortnite.png"),
        "ow2" => bundled_png!("ow2.png"),
        "apex" => bundled_png!("apex.png"),
        "gtav" => bundled_png!("gtav.png"),
        "elden-ring" => bundled_png!("elden-ring.png"),
        "witcher3" => bundled_png!("witcher3.png"),
        "cyberpunk" => bundled_png!("cyberpunk.png"),
        "dota2" => bundled_png!("dota2.png"),
        "minecraft" => bundled_png!("minecraft.png"),
        "rocket-league" => bundled_png!("rocket-league.png"),
        "destiny2" => bundled_png!("destiny2.png"),
        "wow" => bundled_png!("wow.png"),
        "hearthstone" => bundled_png!("hearthstone.png"),
        "starfield" => bundled_png!("starfield.png"),
        "helldivers2" => bundled_png!("helldivers2.png"),
        "palworld" => bundled_png!("palworld.png"),
        "dbd" => bundled_png!("dbd.png"),
        "r6" => bundled_png!("r6.png"),
        "fc" => bundled_png!("fc.png"),
        "cod" => bundled_png!("cod.png"),
        "pubg" => bundled_png!("pubg.png"),
        "roblox" => bundled_png!("roblox.png"),
        "osu" => bundled_png!("osu.png"),
        "hl2" => bundled_png!("hl2.png"),
        "l4d2" => bundled_png!("l4d2.png"),
        "terraria" => bundled_png!("terraria.png"),
        "stardew" => bundled_png!("stardew.png"),
        "hades" => bundled_png!("hades.png"),
        "bg3" => bundled_png!("bg3.png"),
        _ => return None,
    };
    Some(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundles_official_store_art() {
        let png = official_icon_png("VALORANT", "VALORANT-Win64-Shipping.exe").expect("valorant");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
        let cs2 = official_icon_png("Counter-Strike 2", "cs2.exe").expect("cs2");
        assert!(cs2.starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(official_icon_png("Notepad", "notepad.exe").is_none());
    }
}
