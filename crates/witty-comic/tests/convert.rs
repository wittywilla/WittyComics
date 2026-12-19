// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pages a browser can't show: JPEG XL and TIFF come out as JPEG, made-up ones.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, RgbImage, RgbaImage};
use witty_comic::convert::{MAX_PIXELS, poster_jpeg};
use witty_comic::{Error, Page, sniff_picture};
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
use zune_jpegxl::JxlSimpleEncoder;

/// A picture of a left half of one colour and a right half of another.
fn halves(w: u32, h: u32, left: [u8; 3], right: [u8; 3]) -> RgbImage {
    RgbImage::from_fn(w, h, |x, _| image::Rgb(if x < w / 2 { left } else { right }))
}

fn tiff(img: DynamicImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Tiff).unwrap();
    out.into_inner()
}

fn jxl(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    JxlSimpleEncoder::new(rgb, EncoderOptions::new(w, h, ColorSpace::RGB, BitDepth::Eight)).encode(&mut out).unwrap();
    out
}

fn decoded(jpeg: &[u8]) -> RgbImage {
    image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg).unwrap().to_rgb8()
}

fn near(p: &image::Rgb<u8>, want: [u8; 3]) -> bool {
    p.0.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 12)
}

#[test]
fn a_tiff_page_comes_out_as_a_jpeg_with_its_colours() {
    let t = tiff(DynamicImage::ImageRgb8(halves(64, 48, [200, 30, 30], [20, 40, 220])));
    assert_eq!(sniff_picture(&t).unwrap().content_type(), "image/tiff");
    let p = Page::new(t).unwrap();
    assert_eq!(p.content_type, "image/jpeg");
    let img = decoded(&p.bytes);
    assert_eq!(img.dimensions(), (64, 48));
    assert!(near(img.get_pixel(8, 24), [200, 30, 30]) && near(img.get_pixel(56, 24), [20, 40, 220]));
}

#[test]
fn a_transparent_tiff_page_lies_on_white() {
    let img = RgbaImage::from_fn(16, 16, |x, _| image::Rgba(if x < 8 { [0, 0, 0, 0] } else { [0, 0, 0, 255] }));
    let p = Page::new(tiff(DynamicImage::ImageRgba8(img))).unwrap();
    let out = decoded(&p.bytes);
    assert!(near(out.get_pixel(2, 8), [255, 255, 255]) && near(out.get_pixel(13, 8), [0, 0, 0]));
}

#[test]
fn a_grey_sixteen_bit_tiff_page_is_shown() {
    let img = image::ImageBuffer::<image::Luma<u16>, _>::from_fn(20, 20, |x, _| image::Luma([if x < 10 { 0 } else { 65535 }]));
    let p = Page::new(tiff(DynamicImage::ImageLuma16(img))).unwrap();
    let out = decoded(&p.bytes);
    assert!(near(out.get_pixel(2, 2), [0, 0, 0]) && near(out.get_pixel(17, 2), [255, 255, 255]));
}

#[test]
fn a_jpeg_xl_page_comes_out_as_a_jpeg_with_its_colours() {
    let (w, h) = (40usize, 30usize);
    let rgb: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [10, 200, 30] } else { [220, 220, 20] }).collect();
    let x = jxl(w, h, &rgb);
    assert_eq!(sniff_picture(&x).unwrap().content_type(), "image/jxl");
    let p = Page::new(x).unwrap();
    assert_eq!(p.content_type, "image/jpeg");
    let img = decoded(&p.bytes);
    assert_eq!(img.dimensions(), (40, 30));
    assert!(near(img.get_pixel(5, 15), [10, 200, 30]) && near(img.get_pixel(35, 15), [220, 220, 20]));
}

#[test]
fn pages_that_lie_or_break_are_damaged_not_a_crash() {
    let good = jxl(8, 8, &[100; 8 * 8 * 3]);
    // The first bytes say JPEG XL or TIFF, the rest says nothing.
    for b in [&good[..good.len() / 2], &[0xff, 0x0a, 1, 2, 3, 4, 5, 6][..], b"II*\0\x08\0\0\0 and nothing else", &good[..2]] {
        let e = Page::new(b.to_vec()).unwrap_err();
        assert!(matches!(e, Error::Damaged | Error::Picture), "{e:?}");
    }
}

#[test]
fn a_large_page_is_made_to_fit_two_and_a_half_thousand_pixels() {
    let t = tiff(DynamicImage::ImageRgb8(halves(3200, 1600, [200, 30, 30], [20, 40, 220])));
    let p = Page::new(t).unwrap();
    assert_eq!(decoded(&p.bytes).dimensions(), (2560, 1280));
}

#[test]
fn a_page_with_too_many_pixels_is_refused_by_its_header() {
    let t = tiff(DynamicImage::ImageLuma8(image::GrayImage::new(8000, 4000)));
    const { assert!(8000 * 4000 > MAX_PIXELS) };
    assert_eq!(Page::new(t).unwrap_err(), Error::PageTooBig);
}

#[test]
fn a_heic_page_is_known_but_not_read_here() {
    let heic = [0, 0, 0, 0x18, b'f', b't', b'y', b'p', b'h', b'e', b'i', b'c', 0, 0, 0, 0, b'm', b'i', b'f', b'1', b'h', b'e', b'i', b'c'];
    assert_eq!(sniff_picture(&heic).unwrap().content_type(), "image/heic");
    assert_eq!(Page::new(heic.to_vec()).unwrap_err(), Error::Picture);
}

#[test]
fn a_poster_is_a_small_jpeg_that_keeps_the_proportions() {
    let big = {
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(halves(1200, 1800, [200, 30, 30], [20, 40, 220])).write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let small = poster_jpeg(&big, 600, 900).unwrap();
    let img = decoded(&small);
    assert_eq!(img.dimensions(), (600, 900));
    assert!(near(img.get_pixel(100, 450), [200, 30, 30]) && near(img.get_pixel(500, 450), [20, 40, 220]));
    assert!(small.len() < big.len());
    // A small picture is not made larger; a TIFF and a JPEG XL work too; what isn't a picture gives nothing.
    let tiny = tiff(DynamicImage::ImageRgb8(halves(30, 20, [1, 2, 3], [4, 5, 6])));
    assert_eq!(decoded(&poster_jpeg(&tiny, 600, 900).unwrap()).dimensions(), (30, 20));
    assert!(poster_jpeg(&jxl(8, 8, &[50; 192]), 600, 900).is_some());
    assert!(poster_jpeg(b"nothing", 600, 900).is_none());
}
