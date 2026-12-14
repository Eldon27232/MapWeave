use super::{
    Paint, Quality, RgbImage,
    cloud::{self, Candidate, Cloud, Point},
    distance, fidelity,
};
use crate::{Config, audit};
use image::Rgb;

fn limited(height: u16) -> Paint {
    Paint::new(&Config {
        height,
        allow: [
            "stone",
            "oak_leaves",
            "black_wool",
            "redstone_block",
            "white_wool",
        ]
        .map(str::to_owned)
        .into(),
        costs: [("redstone_block".to_owned(), 3.5)].into(),
        cost_weight: 1.,
        ..Default::default()
    })
    .unwrap()
}

#[test]
fn bounded_search_matches_exhaustive_with_ties_and_paging() {
    assert_eq!(cloud::count(183, 4), 48_277_230);
    assert_eq!(cloud::count(183, 3), 1_038_220);
    let mut p = limited(10);
    // Deliberately duplicate a code's appearance, retaining separate IDs.
    p.colors[p.codes[2] as usize] = p.colors[p.codes[0] as usize];
    let q = Quality::new(&p, true);
    let n = p.codes.len();
    let a = Cloud::partition::<4>(&p, q, 0, n / 2).unwrap();
    let b = Cloud::partition::<4>(&p, q, n / 2, n).unwrap();
    let all = Cloud::partition::<4>(&p, q, 0, n).unwrap();
    for rgb in [
        [0, 0, 0],
        [245, 240, 235],
        [91, 106, 121],
        [255, 0, 0],
        p.colors[p.codes[0] as usize].rgb,
    ] {
        let t = p.target(rgb);
        let mut direct = vec![];
        for i in 0..n {
            for j in i..n {
                for k in j..n {
                    for h in k..n {
                        let ids = [i, j, k, h].map(|m| p.codes[m]);
                        let z = Point::new::<4>(&p, q, ids);
                        direct.push((distance(z.lab, t) + z.penalty, ids));
                    }
                }
            }
        }
        direct.sort_unstable_by(|x, y| x.partial_cmp(y).unwrap());
        let mut hits = [Candidate::EMPTY; 10];
        b.update(t, &mut hits);
        a.update(t, &mut hits);
        for result in [hits, all.nearest::<10>(t)] {
            for (v, expected) in result.iter().zip(&direct) {
                assert_eq!((v.score, v.ink), *expected);
            }
        }
    }
}

#[test]
fn tight_height_replay_crosses_128_without_restarting_groups() {
    for (scale, ultra, height) in [
        (2, true, 2),
        (3, false, 1),
        (3, true, 2),
        (3, true, 5),
        (3, true, 10),
    ] {
        let p = limited(height);
        let size = 128 / scale as u32 + 3;
        let img = RgbImage::from_fn(size, size + 2, |x, y| {
            Rgb(match x % 5 {
                0 => [255; 3],
                1 => [0; 3],
                2 => [48, 54, 190],
                3 => [233, 21, 46],
                _ => [(y * 13) as u8, (x * 11) as u8, 77],
            })
        });
        let run = |threads| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| {
                    let (cols, report) = fidelity(&p, &img, scale, ultra).unwrap();
                    let replay = audit::check(&p, &img, &cols, scale).unwrap();
                    assert!(replay.height <= height as usize);
                    assert!(
                        replay
                            .indices
                            .as_raw()
                            .iter()
                            .all(|code| p.codes.contains(code))
                    );
                    if height == 2 {
                        assert!(report.constrained_groups > 0);
                    }
                    (replay.indices, report.constrained_groups)
                })
        };
        assert_eq!(run(1), run(3));
    }
}

#[test]
fn single_ink_and_exact_palette_endpoint() {
    let p = Paint::new(&Config {
        height: 1,
        allow: vec!["oak_leaves".into()],
        ..Default::default()
    })
    .unwrap();
    assert_eq!(p.codes.len(), 1);
    let img = RgbImage::from_pixel(1, 1, Rgb(p.colors[p.codes[0] as usize].rgb));
    for (s, ultra) in [(2, true), (3, false), (3, true)] {
        let (cols, report) = fidelity(&p, &img, s, ultra).unwrap();
        assert_eq!(report.recipes, 1);
        let check = audit::check(&p, &img, &cols, s).unwrap();
        assert_eq!(check.mixed, img);
        // The north reference row uses the only available material too.
        assert_eq!(check.water, (s * (s + 1)) as u64);
    }
    assert!(fidelity(&p, &img, 1, true).is_err());
    assert!(fidelity(&p, &RgbImage::new(0, 1), 3, true).is_err());
}

#[test]
fn cost_is_not_lost_when_optimizing_combined_recipes() {
    let p = Paint::new(&Config {
        allow: vec!["stone".into(), "redstone_block".into()],
        costs: [("redstone_block".to_owned(), 1e6)].into(),
        cost_weight: 1.,
        ..Default::default()
    })
    .unwrap();
    let img = RgbImage::from_pixel(3, 5, Rgb([255, 0, 0]));
    for (s, ultra) in [(2, true), (3, false), (3, true)] {
        let (cols, _) = fidelity(&p, &img, s, ultra).unwrap();
        let check = audit::check(&p, &img, &cols, s).unwrap();
        assert!(check.indices.as_raw().iter().all(|code| code >> 2 == 11));
    }
}

// A perfectly phase-locked pattern is the adversarial case. Verify
// conservation of each footprint rather than just global counts.
#[test]
fn parity_feedback_cancels_stripes_without_changing_any_mixture() {
    use super::{Plan, parity};
    let p = limited(3);
    let white = *p
        .codes
        .iter()
        .max_by(|&&a, &&b| p.colors[a as usize].lab[0].total_cmp(&p.colors[b as usize].lab[0]))
        .unwrap();
    let black = *p
        .codes
        .iter()
        .min_by(|&&a, &&b| p.colors[a as usize].lab[0].total_cmp(&p.colors[b as usize].lab[0]))
        .unwrap();
    let w = 21;
    let h = 15;
    let ids = [white, black, white, black, 0, 0, 0, 0, 0];
    let mut map = vec![ids; w * h];
    let contrast = |map: &[[u8; 9]]| {
        map.iter()
            .map(|cell| {
                cell[..4]
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        let v = p.colors[v as usize].lab[0];
                        if i % 2 == 0 { v } else { -v }
                    })
                    .sum::<f32>()
            })
            .sum::<f32>()
            .abs()
    };
    let before = contrast(&map);
    parity::cancel(&p, 2, &mut map, &vec![0; w * h], &[Plan::default()], w);
    assert!(before > 0. && contrast(&map) < before * 0.5);
    let mut expected = ids;
    expected.sort_unstable();
    for mut group in map {
        group.sort_unstable();
        assert_eq!(expected, group);
    }
}

#[test]
fn transport_is_local_and_reduces_point_errors_on_partial_windows() {
    use super::{Plan, transport};
    let p = limited(10);
    let ids = [p.codes[0], p.codes[p.codes.len() - 1]];
    let plans = ids.map(|v| Plan {
        lab: p.colors[v as usize].lab,
        ..Default::default()
    });
    let w: usize = 19;
    let h: usize = 11;
    let labels: Vec<u32> = (0..w * h).map(|i| (i % w % 2) as u32).collect();
    let mut map: Vec<_> = labels.iter().map(|&k| [ids[1 - k as usize]; 9]).collect();
    let errors = |map: &[[u8; 9]]| {
        labels
            .iter()
            .zip(map)
            .filter(|(k, cell)| ids[**k as usize] != cell[0])
            .count()
    };
    let histogram = |map: &[[u8; 9]]| {
        let mut counts = vec![0; w.div_ceil(8) * h.div_ceil(8)];
        for (i, cell) in map.iter().enumerate() {
            let loc = i / w / 8 * w.div_ceil(8) + i % w / 8;
            counts[loc] += usize::from(cell[0] == ids[0]);
        }
        counts
    };
    let before = (errors(&map), histogram(&map));
    transport::assign(&p, 3, &mut map, &labels, &plans, w);
    assert!(errors(&map) < before.0);
    assert_eq!(histogram(&map), before.1);
}
