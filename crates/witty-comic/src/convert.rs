// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures a browser can't show, made into ones it can: JPEG XL, TIFF, HEIC and JPEG 2000
//! pages become JPEG (pure-Rust decoders, with limits on size and memory), and any page can be made into a small
//! JPEG for a poster. Alpha is laid over white; wide-gamut and grey images are converted to sRGB.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use jpeg_encoder::{ColorType, Encoder};
use jxl_oxide::{AllocTracker, EnumColourEncoding, JxlImage, Moxcms, PixelFormat, RenderingIntent};

use crate::error::{Error, Result};
use crate::proc::Cancel;

/// The most pixels a page may have to be converted: the decoders hold several copies of them.
pub const MAX_PIXELS: u64 = 25_000_000;
/// The most memory a decoder may ask for.
const MAX_ALLOC: u64 = 400 << 20;
/// The quality of a converted page: pages are read, not archived.
const PAGE_QUALITY: u8 = 90;
/// The longest side of a converted page: more is not seen on a screen, and costs the network and the browser's memory.
pub const PAGE_LONG_SIDE: u32 = 2560;
/// The quality of a poster.
const POSTER_QUALITY: u8 = 85;

/// A decoded picture: 8-bit RGB, rows one after the other.
pub struct Raster {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 3` bytes.
    pub rgb: Vec<u8>,
}

fn check_size(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 {
        return Err(Error::Damaged);
    }
    if u64::from(w) * u64::from(h) > MAX_PIXELS || w > 65_535 || h > 65_535 {
        return Err(Error::PageTooBig);
    }
    Ok(())
}

/// Samples with a number of channels (1 grey, 2 grey and alpha, 3 RGB, 4 RGB and alpha) as RGB over white.
fn flatten(w: u32, h: u32, channels: usize, s: &[u8]) -> Result<Raster> {
    let n = w as usize * h as usize;
    if s.len() < n * channels || !(1..=4).contains(&channels) {
        return Err(Error::Damaged);
    }
    let over = |c: u8, a: u8| ((u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a)) + 127) / 255) as u8;
    let mut rgb = Vec::with_capacity(n * 3);
    for p in s.chunks_exact(channels).take(n) {
        match channels {
            1 => rgb.extend([p[0]; 3]),
            2 => rgb.extend([over(p[0], p[1]); 3]),
            3 => rgb.extend(&p[..3]),
            _ => rgb.extend([over(p[0], p[3]), over(p[1], p[3]), over(p[2], p[3])]),
        }
    }
    Ok(Raster { width: w, height: h, rgb })
}

fn from_image(img: DynamicImage) -> Result<Raster> {
    let (w, h) = (img.width(), img.height());
    if img.color().has_alpha() {
        flatten(w, h, 4, img.into_rgba8().as_raw())
    } else {
        Ok(Raster { width: w, height: h, rgb: img.into_rgb8().into_raw() })
    }
}

/// A TIFF, or any picture the `image` crate reads, as RGB, turned upright as its file says.
pub fn decode(bytes: &[u8], format: ImageFormat) -> Result<Raster> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| Error::Damaged)?;
    let (w, h) = decoder.dimensions();
    check_size(w, h)?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|_| Error::Damaged)?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    from_image(img)
}

/// A JPEG XL picture as sRGB.
pub fn decode_jxl(bytes: &[u8]) -> Result<Raster> {
    let mut image =
        JxlImage::builder().alloc_tracker(AllocTracker::with_limit(MAX_ALLOC as usize)).read(bytes).map_err(|_| Error::Damaged)?;
    check_size(image.width(), image.height())?;
    if matches!(image.pixel_format(), PixelFormat::Cmyk | PixelFormat::Cmyka) {
        return Err(Error::Picture);
    }
    image.set_cms(Moxcms);
    image.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    let render = image.render_frame(0).map_err(|_| Error::Damaged)?;
    let mut stream = render.stream();
    let (w, h, channels) = (stream.width(), stream.height(), stream.channels() as usize);
    check_size(w, h)?;
    let mut samples = vec![0u8; w as usize * h as usize * channels];
    stream.write_to_buffer(&mut samples[..]);
    flatten(w, h, channels, &samples)
}

/// A HEIC or AVIF picture as sRGB, turned upright and cropped as its file says.
pub fn decode_heif(bytes: &[u8]) -> Result<Raster> {
    let info = heifer::read_info(bytes).map_err(|_| Error::Damaged)?;
    check_size(info.width, info.height)?;
    // One thread: the tiles of a photo decoded side by side would each hold their own memory.
    let options = heifer::Options::new().with_max_threads(1).with_max_pixels(MAX_PIXELS).with_fallback_to_coded_color(true);
    let img = heifer::decode_srgb_rgba8(bytes, &options).map_err(|_| Error::Damaged)?;
    check_size(img.width, img.height)?;
    flatten(img.width, img.height, 4, &img.data)
}

/// A JPEG 2000 picture (a JP2 file or a bare codestream) as RGB, by its colour profile. It holds
/// itself at several sizes: the smallest that still covers `want` by `want` is decoded.
pub fn decode_jp2(bytes: &[u8], want: u32) -> Result<Raster> {
    let mut settings = hayro_jpeg2000::DecodeSettings::default();
    let whole = hayro_jpeg2000::Image::new(bytes, &settings).map_err(|_| Error::Damaged)?;
    check_size(whole.width(), whole.height())?;
    settings.target_resolution = Some((want.min(whole.width()), want.min(whole.height())));
    let img = hayro_jpeg2000::Image::new(bytes, &settings).map_err(|_| Error::Damaged)?;
    from_image(DynamicImage::from_decoder(img).map_err(|_| Error::Damaged)?)
}

/// JPEG bytes of a raster.
pub fn to_jpeg(r: &Raster, quality: u8) -> Result<Vec<u8>> {
    check_size(r.width, r.height)?;
    let mut out = Vec::new();
    Encoder::new(&mut out, quality).encode(&r.rgb, r.width as u16, r.height as u16, ColorType::Rgb).map_err(|_| Error::Damaged)?;
    Ok(out)
}

/// The longest converting one picture may take.
pub const CONVERT_TIMEOUT: Duration = Duration::from_secs(60);

/// The program that is started to convert, once [`use_worker`] has said.
static WORKER: OnceLock<PathBuf> = OnceLock::new();
/// One conversion at a time, whoever asks: each may take all the memory one may.
static ONE: Mutex<()> = Mutex::new(());

/// From now on pictures are converted in a child of `exe`, with its time and memory limits.
pub fn use_worker(exe: PathBuf) {
    let _ = WORKER.set(exe);
}

/// Converts in the worker when there is one.
fn converted(what: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let began = Instant::now();
    let _one = loop {
        match ONE.try_lock() {
            Ok(one) => break one,
            Err(TryLockError::Poisoned(p)) => break p.into_inner(),
            Err(TryLockError::WouldBlock) if began.elapsed() > CONVERT_TIMEOUT => return Err(Error::TimedOut),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    match WORKER.get() {
        Some(exe) => crate::worker::convert_in_child(exe, what, bytes, CONVERT_TIMEOUT, &Cancel::new()),
        None => in_this_process(what, bytes),
    }
}

/// Converts here. `what` is `page`, or `poster WIDTH HEIGHT`.
pub(crate) fn in_this_process(what: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let mut words = what.split(' ');
    let kind = words.next();
    let mut number = || words.next().and_then(|w| w.parse::<u32>().ok()).ok_or(Error::Damaged);
    let picture = crate::sniff_picture(bytes).ok_or(Error::Picture)?;
    match kind {
        Some("page") => page_here(picture, bytes),
        Some("poster") => {
            let (width, height) = (number()?, number()?);
            poster_here(picture, bytes, width, height).ok_or(Error::Damaged)
        }
        _ => Err(Error::Damaged),
    }
}

/// A page the browser can't show, as JPEG.
pub fn page_jpeg(bytes: &[u8]) -> Result<Vec<u8>> {
    converted("page", bytes)
}

fn page_here(kind: crate::Picture, bytes: &[u8]) -> Result<Vec<u8>> {
    let raster = match kind {
        crate::Picture::Jxl => decode_jxl(bytes)?,
        crate::Picture::Tiff => decode(bytes, ImageFormat::Tiff)?,
        crate::Picture::Heic => decode_heif(bytes)?,
        crate::Picture::Jp2 => decode_jp2(bytes, PAGE_LONG_SIDE)?,
        _ => return Err(Error::Picture),
    };
    to_jpeg(&fit(raster, PAGE_LONG_SIDE, PAGE_LONG_SIDE, image::imageops::FilterType::Triangle)?, PAGE_QUALITY)
}

/// A JPEG that fits in `max_width` by `max_height` (never larger than the picture), for a poster: from
/// anything a page can be (JPEG, PNG, GIF, WebP, AVIF, BMP, TIFF, JPEG XL, HEIC, JPEG 2000). `None` when it can't be decoded.
pub fn poster_jpeg(bytes: &[u8], max_width: u32, max_height: u32) -> Option<Vec<u8>> {
    converted(&format!("poster {max_width} {max_height}"), bytes).ok()
}

fn poster_here(kind: crate::Picture, bytes: &[u8], max_width: u32, max_height: u32) -> Option<Vec<u8>> {
    let raster = match kind {
        crate::Picture::Jxl => decode_jxl(bytes).ok()?,
        crate::Picture::Jpeg => decode(bytes, ImageFormat::Jpeg).ok()?,
        crate::Picture::Png => decode(bytes, ImageFormat::Png).ok()?,
        crate::Picture::Gif => decode(bytes, ImageFormat::Gif).ok()?,
        crate::Picture::WebP => decode(bytes, ImageFormat::WebP).ok()?,
        crate::Picture::Bmp => decode(bytes, ImageFormat::Bmp).ok()?,
        crate::Picture::Tiff => decode(bytes, ImageFormat::Tiff).ok()?,
        crate::Picture::Avif | crate::Picture::Heic => decode_heif(bytes).ok()?,
        crate::Picture::Jp2 => decode_jp2(bytes, max_width.max(max_height)).ok()?,
    };
    to_jpeg(&fit(raster, max_width, max_height, image::imageops::FilterType::Lanczos3).ok()?, POSTER_QUALITY).ok()
}

/// The raster made to fit in the box, keeping its proportions; never made larger.
fn fit(raster: Raster, max_width: u32, max_height: u32, filter: image::imageops::FilterType) -> Result<Raster> {
    let (w, h) = (raster.width, raster.height);
    if w <= max_width && h <= max_height {
        return Ok(raster);
    }
    let scale = (f64::from(max_width) / f64::from(w)).min(f64::from(max_height) / f64::from(h));
    let (nw, nh) = (((f64::from(w) * scale).round() as u32).max(1), ((f64::from(h) * scale).round() as u32).max(1));
    let rgb = image::RgbImage::from_raw(w, h, raster.rgb).ok_or(Error::Damaged)?;
    let small = image::imageops::resize(&rgb, nw, nh, filter);
    Ok(Raster { width: nw, height: nh, rgb: small.into_raw() })
}
