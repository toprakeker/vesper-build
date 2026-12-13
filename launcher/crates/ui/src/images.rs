//! Images the UI shows that are not compiled into the .slint: built-in instance art (embedded JPEGs,
//! decoded once), custom cover images, Modrinth icons (downloaded once, cached as small PNGs) and
//! screenshot thumbnails. Decoding happens off the UI thread; only `slint::Image` creation is on it.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use vesper_core::http::Http;

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

pub const ART_KEYS: [&str; 4] = ["vesper", "skyline", "meadow", "canyon"];

const ART: [(&[u8], &[u8]); 4] = [
    (include_bytes!("../ui/art/vesper.jpg"), include_bytes!("../ui/art/vesper-blur.jpg")),
    (include_bytes!("../ui/art/skyline.jpg"), include_bytes!("../ui/art/skyline-blur.jpg")),
    (include_bytes!("../ui/art/meadow.jpg"), include_bytes!("../ui/art/meadow-blur.jpg")),
    (include_bytes!("../ui/art/canyon.jpg"), include_bytes!("../ui/art/canyon-blur.jpg")),
];

pub fn art_index(key: &str) -> i32 {
    ART_KEYS.iter().position(|k| *k == key).unwrap_or(0) as i32
}

fn to_pixels(img: image::DynamicImage) -> Pixels {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h)
}

pub fn decode(bytes: &[u8]) -> Option<Pixels> {
    image::load_from_memory(bytes).ok().map(to_pixels)
}

/// Decodes and scales so the longer side is at most `max` (keeps aspect).
pub fn decode_fit(bytes: &[u8], max: u32) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width().max(img.height()) > max { img.thumbnail(max, max) } else { img };
    Some(to_pixels(img))
}

/// Square icon, `size` x `size`, cover-cropped.
pub fn decode_square(bytes: &[u8], size: u32) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?;
    Some(to_pixels(img.resize_to_fill(size, size, image::imageops::FilterType::Triangle)))
}

thread_local! {
    static ART_CACHE: RefCell<HashMap<String, (Image, Image)>> = RefCell::new(HashMap::new());
}

/// (art, blurred backdrop) for an instance: a built-in key or a path to the user's image.
/// Must run on the UI thread (slint::Image is not Send). Cached per key/path.
pub fn art_pair(art_key: &str, cover: Option<&Path>) -> (Image, Image) {
    let cache_key = cover.map(|p| p.display().to_string()).unwrap_or_else(|| art_key.to_owned());
    if let Some(hit) = ART_CACHE.with(|c| c.borrow().get(&cache_key).cloned()) {
        return hit;
    }
    let pair = cover
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| {
            let img = image::load_from_memory(&b).ok()?;
            let sharp = if img.width() > 1920 { img.thumbnail(1920, 1920) } else { img.clone() };
            // Cheap frosted copy: shrink, blur, let the renderer scale it back up.
            let small = img.thumbnail(480, 480).blur(6.0);
            Some((Image::from_rgba8(to_pixels(sharp)), Image::from_rgba8(to_pixels(small))))
        })
        .unwrap_or_else(|| {
            let (a, b) = ART[art_index(art_key) as usize];
            let a = decode(a).map(Image::from_rgba8).unwrap_or_default();
            let b = decode(b).map(Image::from_rgba8).unwrap_or_default();
            (a, b)
        });
    ART_CACHE.with(|c| c.borrow_mut().insert(cache_key, pair.clone()));
    pair
}

pub fn icon_cache_path(cache_dir: &Path, url: &str) -> PathBuf {
    cache_dir.join("icons").join(format!("{}.png", &vesper_core::sha1_hex(url.as_bytes())[..20]))
}

/// A Modrinth icon as 96x96 pixels: from the disk cache, else downloaded, resized and cached.
/// Runs on worker threads.
pub fn icon_pixels(http: &dyn Http, cache_dir: &Path, url: &str) -> Option<Pixels> {
    if url.is_empty() || url.ends_with(".svg") {
        return None;
    }
    let path = icon_cache_path(cache_dir, url);
    if let Ok(b) = std::fs::read(&path) {
        if let Some(p) = decode(&b) {
            return Some(p);
        }
    }
    let bytes = http.get(url).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let img = img.resize_to_fill(96, 96, image::imageops::FilterType::Triangle);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = img.save_with_format(&path, image::ImageFormat::Png);
    Some(to_pixels(img))
}

/// Fetches icons for many URLs, 6 at a time.
pub fn icons_parallel(http: &dyn Http, cache_dir: &Path, urls: &[String]) -> Vec<Option<Pixels>> {
    let mut out: Vec<Option<Pixels>> = vec![None; urls.len()];
    for (chunk_i, chunk) in urls.chunks(6).enumerate() {
        let results: Vec<Option<Pixels>> = std::thread::scope(|s| {
            let hs: Vec<_> = chunk.iter().map(|u| s.spawn(move || icon_pixels(http, cache_dir, u))).collect();
            hs.into_iter().map(|h| h.join().ok().flatten()).collect()
        });
        for (j, r) in results.into_iter().enumerate() {
            out[chunk_i * 6 + j] = r;
        }
    }
    out
}

/// Thumbnail of a screenshot (or a world icon.png).
pub fn thumb(path: &Path, max: u32) -> Option<Pixels> {
    let b = std::fs::read(path).ok()?;
    decode_fit(&b, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_art_decodes() {
        for (a, b) in ART {
            let p = decode(a).unwrap();
            assert!(p.width() > 400 && p.height() > 200);
            assert!(decode(b).is_some());
        }
        assert_eq!(art_index("meadow"), 2);
        assert_eq!(art_index("unknown"), 0);
    }

    #[test]
    fn square_and_fit() {
        let p = decode_square(ART[0].0, 64).unwrap();
        assert_eq!((p.width(), p.height()), (64, 64));
        let f = decode_fit(ART[0].0, 300).unwrap();
        assert!(f.width() <= 300 && f.height() <= 300);
    }
}
