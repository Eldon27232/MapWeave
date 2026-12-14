//! Optional reproducibility check for the discrete MW4 pointwise limit.
//! This deliberately removes height coupling and texture/cost preferences.
//! The selected cells are a mathematical witness, not a buildable layout.
use super::{Paint, Quality, cloud, dictionary, distance, recipe};
use arachne_core::color::linear_to_oklab;
use serde_json::json;
use std::{env, path::PathBuf};

#[test]
#[ignore = "exhaustive MW4 colour benchmark, uses MAPWEAVE_FLOOR_INPUT or the demo"]
fn unconstrained_mw4() {
    let input = env::var_os("MAPWEAVE_FLOOR_INPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/demo/original.png"));
    // Use the already colour-managed, oriented and composited original.png,
    // not a camera image with pending EXIF/ICC or an alpha channel.
    let image = image::open(input).expect("read original.png");
    assert!(
        !image.color().has_alpha(),
        "use the opaque target original.png"
    );
    let image = image.into_rgb8();
    let (width, height) = (image.width() as usize, image.height() as usize);
    let pixels = width * height;
    assert!(pixels > 0);
    let paint = Paint::new(&crate::Config {
        height: 128,
        ..Default::default()
    })
    .unwrap();
    let q = Quality {
        grain: 0.,
        extremes: 0.,
        ultra: true,
        flash: 0.,
        chroma: 0.,
    };
    assert_eq!(paint.codes.len(), 183);
    assert!(
        paint
            .codes
            .iter()
            .all(|&id| paint.colors[id as usize].penalty == 0.)
    );
    let (keys, labels) = dictionary(&image);
    let targets: Vec<_> = keys.iter().map(|&rgb| paint.target(rgb)).collect();
    let hits = recipe::search_four::<1>(&paint, q, &targets).unwrap();
    let mut values = Vec::with_capacity(keys.len());
    for ((rgb, &t), [hit]) in keys.iter().zip(&targets).zip(hits) {
        let src = rgb.map(|u| paint.lin[u as usize]);
        let mut dst = [0.; 3];
        for id in hit.ink {
            let v = paint.colors[id as usize].lin;
            for k in 0..3 {
                dst[k] += v[k] * 0.25;
            }
        }
        let sample = linear_to_oklab(dst);
        let de = distance(t, sample);
        assert!((de - hit.score).abs() < 1e-6);
        values.push((
            src,
            dst,
            de.sqrt() * 100.,
            f64::from(t[0] - sample[0]).powi(2),
            f64::from(t[1].hypot(t[2]) - sample[1].hypot(sample[2])).powi(2),
        ));
    }
    let mut errors = Vec::with_capacity(pixels);
    let (mut sum, mut dl, mut dc) = (0f64, 0f64, 0f64);
    for &key in &labels {
        let (_, _, e, l, c) = values[key as usize];
        errors.push(e);
        sum += f64::from(e);
        dl += l;
        dc += c;
    }
    let [p50, p90, p95, p99, max] = [50usize, 90, 95, 99, 100].map(|percent| {
        let i = (pixels * percent).div_ceil(100) - 1;
        *errors.select_nth_unstable_by(i, f32::total_cmp).1
    });
    let windows = |side: usize| {
        let mut total = 0.;
        for z in (0..height).step_by(side) {
            for x in (0..width).step_by(side) {
                let mut src = [0f64; 3];
                let mut dst = [0f64; 3];
                for row in z..(z + side).min(height) {
                    for col in x..(x + side).min(width) {
                        let (a, b, ..) = values[labels[row * width + col] as usize];
                        for i in 0..3 {
                            src[i] += f64::from(a[i]);
                            dst[i] += f64::from(b[i]);
                        }
                    }
                }
                let n = ((width - x).min(side) * (height - z).min(side)) as f64;
                let a = linear_to_oklab(src.map(|v| (v / n) as f32));
                let b = linear_to_oklab(dst.map(|v| (v / n) as f32));
                total += 100. * f64::from(distance(a, b).sqrt());
            }
        }
        total / (width.div_ceil(side) * height.div_ceil(side)) as f64
    };
    // Box measurements describe this particular pointwise minimizer;
    // they are NOT lower bounds on regional or perceptual errors.
    println!(
        "MW4_FLOOR {}",
        json!({
          "width":width,"height":height,"pixels":pixels,"unique_inputs":keys.len(),
          "palette_codes":paint.codes.len(),"recipes":cloud::count(paint.codes.len(),4),
          "mean":sum/pixels as f64,"p50":p50,"p90":p90,"p95":p95,"p99":p99,"max":max,
          "rms_lightness":100.*(dl/pixels as f64).sqrt(),
          "rms_chroma":100.*(dc/pixels as f64).sqrt(),
          "box2":windows(2),"box4":windows(4),"box8":windows(8),"box16":windows(16)
        })
    );
}
