//! The pictures as another decoder sees them.

use mapache_core::jpeg::{Encoder, HEIGHT, Planes, WIDTH};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

const STRENGTHS: [f32; 4] = [0.2, 0.69, 1.8, 8.0];

fn picture(pixel: impl Fn(usize, usize) -> [u8; 3]) -> Planes {
    let mut rgba = vec![255; WIDTH * HEIGHT * 4];
    for (i, out) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        out[..3].copy_from_slice(&pixel(i % WIDTH, i / WIDTH));
    }
    let mut planes = Planes::default();
    planes.fill_from_rgba(&rgba);
    planes
}

/// Slanted roads and a white and black panel over a dark ground, moved by `shift`.
fn map(shift: usize) -> Planes {
    picture(|x, y| match (x + shift + y / 3) % 90 {
        _ if (20..160).contains(&x) && (20..50).contains(&y) => {
            [if x / 6 % 2 == y / 8 % 2 { 255 } else { 0 }; 3]
        }
        0..8 => [0x30, 0x98, 0xFD],
        40..44 => [0x3D, 0x4B, 0x57],
        _ => [0x0F, 0x16, 0x1B],
    })
}

fn noise() -> Planes {
    let mut planes = Planes::default();
    let mut state = 1u32;
    let samples = planes
        .y
        .iter_mut()
        .chain(planes.cb.iter_mut())
        .chain(planes.cr.iter_mut());
    for sample in samples {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = (state >> 24) as u8;
    }
    planes
}

/// Root mean square error of the luma, after decoding.
fn error(jpeg: &[u8], planes: &Planes) -> f64 {
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .jpeg_set_out_colorspace(ColorSpace::YCbCr);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let pixels = decoder.decode().expect("a valid picture");
    assert_eq!(decoder.dimensions(), Some((WIDTH, HEIGHT)));
    let pairs = pixels.as_chunks::<3>().0.iter().zip(planes.y.iter());
    let sum: f64 = pairs
        .map(|(p, &y)| (f64::from(p[0]) - f64::from(y)).powi(2))
        .sum();
    (sum / (WIDTH * HEIGHT) as f64).sqrt()
}

#[test]
fn any_picture_decodes_at_any_strength() {
    let mut encoder = Encoder::default();
    let mut jpeg = Vec::new();
    for (planes, limits) in [
        (map(0), [5.0, 9.0, 15.0, 30.0]),
        (noise(), [8.0, 20.0, 60.0, 80.0]),
        (map(7), [5.0, 9.0, 15.0, 30.0]),
    ] {
        for (strength, limit) in STRENGTHS.into_iter().zip(limits) {
            encoder.encode(&planes, strength, &mut jpeg);
            let error = error(&jpeg, &planes);
            assert!(error < limit, "error {error} at strength {strength}");
        }
    }
}

#[test]
fn flat_colours_on_the_grid_are_exact() {
    let mut encoder = Encoder::default();
    let mut jpeg = Vec::new();
    for level in [0, 20, 128, 240, 255] {
        let mut planes = Planes::default();
        planes.y.fill(level);
        for strength in STRENGTHS {
            encoder.encode(&planes, strength, &mut jpeg);
            assert_eq!(error(&jpeg, &planes), 0.0);
        }
    }
}

#[test]
fn size_follows_the_target() {
    let mut encoder = Encoder::default();
    let mut jpeg = Vec::new();
    let mut check = |planes: &Planes, target: usize| {
        encoder.encode_to_size(planes, target, &mut jpeg);
        let ratio = jpeg.len() as f64 / target as f64;
        assert!(
            (0.85..1.1).contains(&ratio),
            "{} bytes for {target}",
            jpeg.len()
        );
        encoder.strength()
    };
    check(&map(0), 5000);
    check(&map(1), 2500);
    let steady: Vec<f32> = (2..40).map(|shift| check(&map(shift), 2500)).collect();
    for pair in steady.windows(2) {
        assert!(
            (pair[1] / pair[0] - 1.0).abs() < 0.05,
            "quality pumps: {steady:?}"
        );
    }

    // An empty picture cannot fill the target, and must not spoil the one after it.
    encoder.encode_to_size(&Planes::default(), 2500, &mut jpeg);
    assert!(jpeg.len() < 1000);
    encoder.encode_to_size(&map(0), 2500, &mut jpeg);
    assert!(jpeg.len() < 2750, "{} bytes", jpeg.len());
}
