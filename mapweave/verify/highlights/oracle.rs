// SPDX-License-Identifier: GPL-3.0-only
//! Independent lower bounds on a single 2x2 block. Build with
//! rustc -O --edition 2024 oracle.rs, then pipe stdout to oracle.json.
//! No renderer, LUT, heuristic search or game-height solver is used.
use std::array::from_fn;

type V = [f64; 3];
const TARGETS: [&str; 12] = [
    "FBE9E5", "FFF6EE", "F0F6FF", "EAF2FA", "FFE0E9", "F9DDE5", "F5D6C3", "FFE1CC", "F5F0DC",
    "FFF2D5", "EEEEEE", "FFFFFF",
];
const DE: f64 = 0.342;
const EDGE: f64 = 0.164;
const DIAG: f64 = 0.2;
const MAX_SPAN: f64 = 0.27;
const MAX_VAR: f64 = 0.164 * 0.164 / 2.;

fn decode(s: &str) -> V {
    from_fn(|k| {
        let x = u8::from_str_radix(&s[2 * k..2 * k + 2], 16).unwrap() as f64 / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn encode(rgb: V) -> String {
    let [r, g, b] = rgb.map(|v| {
        let v = v.clamp(0., 1.);
        let s = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (s * 255.).round() as u8
    });
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn lab([r, g, b]: V) -> V {
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn de2(x: V, y: V) -> f64 {
    (x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2)
}
fn chroma(lab: V) -> f64 {
    lab[1].hypot(lab[2])
}
fn mean([a, b, c, d]: [usize; 4], p: &[V]) -> V {
    from_fn(|k| (p[a][k] + p[b][k] + p[c][k] + p[d][k]) * 0.25)
}

// All permutations modulo 8 square symmetries, expressed as row-major indices.
// Each of the three pairings can take the two diagonals exactly once.
const ARRANGE: [[usize; 4]; 3] = [[0, 1, 2, 3], [0, 1, 3, 2], [0, 2, 3, 1]];
fn allowed(x: V, y: V) -> u8 {
    let dl = (x[0] - y[0]).abs();
    if de2(x, y) > DE * DE || dl > DIAG {
        2
    } else if dl > EDGE {
        1
    } else {
        0
    }
}
fn orientation(ab_cd: u8, ac_bd: u8, ad_bc: u8) -> Option<usize> {
    // Inputs are bitwise unions over each pair of opposite sides.
    if (ab_cd | ac_bd | ad_bc) & 2 != 0 {
        return None;
    }
    match (ab_cd, ac_bd, ad_bc) {
        (0, 0, _) => Some(0),
        (0, _, 0) => Some(1),
        (_, 0, 0) => Some(2),
        _ => None,
    }
}

fn variance(q: [V; 4]) -> f64 {
    let mean = q.iter().map(|c| c[0]).sum::<f64>() * 0.25;
    q.iter().map(|c| (c[0] - mean).powi(2)).sum::<f64>() * 0.25
}

// 0.5 bounds variance and the worst pair independently of placement.
fn allowed_v05(q: [V; 4]) -> bool {
    if variance(q) > MAX_VAR {
        return false;
    }
    for (i, &a) in q.iter().enumerate() {
        for &b in &q[..i] {
            if (a[0] - b[0]).abs() > MAX_SPAN || de2(a, b) > DE * DE {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Copy)]
struct Best {
    sq: f64,
    set: [usize; 4],
    order: usize,
}
impl Best {
    const EMPTY: Self = Self {
        sq: f64::INFINITY,
        set: [0; 4],
        order: 0,
    };
    fn update(&mut self, sq: f64, set: [usize; 4], order: usize) {
        if sq < self.sq {
            *self = Self { sq, set, order };
        }
    }
    fn json(self, target: V, p: &[V], pl: &[V], codes: &[usize]) -> String {
        let set = ARRANGE[self.order].map(|idx| self.set[idx]);
        let orig = set.map(|idx| encode(p[idx]));
        let ids = set.map(|idx| codes[idx]);
        let mix = mean(self.set, p);
        let l = lab(mix);
        let [dl, da, db] = from_fn(|i| l[i] - target[i]);
        let dc = chroma(l) - chroma(target);
        let de = de2(l, target).sqrt();
        let q = set.map(|idx| pl[idx]);
        let range = |a: usize, b: usize| (q[a][0] - q[b][0]).abs();
        let edge = range(0, 1)
            .max(range(0, 2))
            .max(range(1, 3))
            .max(range(2, 3));
        let diag = range(0, 3).max(range(1, 2));
        let mut pair = 0.0f64;
        for a in q {
            for b in q {
                pair = pair.max(de2(a, b).sqrt());
            }
        }
        format!(
            r##"{{"codes":{ids:?},"colors":{orig:?},"linear_rgb":{mix:?},"mixed":"{}","oklab":{l:?},"de":{de},"de_x100":{},"dL":{dl},"da":{da},"db":{db},"dC":{dc},"L_span":{},"L_rms":{},"max_edge_dL":{edge},"max_diagonal_dL":{diag},"max_pair_de":{pair}}}"##,
            encode(mix),
            100. * de,
            edge.max(diag),
            variance(q).sqrt()
        )
    }
}

fn main() {
    let mut p = vec![];
    let mut codes = vec![];
    for row in include_str!("../../src/vanilla.tsv").lines() {
        let mut parts = row.split_whitespace();
        let id: usize = parts.next().unwrap().parse().unwrap();
        assert_eq!(id, p.len() / 3 + 1);
        let tones: Vec<_> = parts.collect();
        assert_eq!(tones.len(), 3);
        for tone in 0..3 {
            let color = tones[2 - tone];
            let rgb = decode(color);
            assert_eq!(encode(rgb), format!("#{}", color.to_ascii_uppercase()));
            p.push(rgb);
            codes.push(id * 4 + tone);
        }
    }
    let n = p.len();
    assert_eq!(n, 183);
    let pl: Vec<_> = p.iter().copied().map(lab).collect();
    let pair: Vec<Vec<u8>> = pl
        .iter()
        .map(|&a| pl.iter().map(|&b| allowed(a, b)).collect())
        .collect();
    let goals = TARGETS.map(|s| lab(decode(s)));
    let mut global = [Best::EMPTY; TARGETS.len()];
    let mut limited = global;
    let mut v05 = global;
    let mut single = global;
    let mut total = 0u64;
    let mut compatible = 0u64;
    let mut compatible_v05 = 0u64;
    for a in 0..n {
        for (i, goal) in goals.iter().copied().enumerate() {
            single[i].update(de2(pl[a], goal), [a; 4], 0);
        }
        for b in a..n {
            for c in b..n {
                for d in c..n {
                    total += 1;
                    let set = [a, b, c, d];
                    let l = lab(mean(set, &p));
                    let legal = orientation(
                        pair[a][b] | pair[c][d],
                        pair[a][c] | pair[b][d],
                        pair[a][d] | pair[b][c],
                    );
                    compatible += u64::from(legal.is_some());
                    let legal_v05 = allowed_v05(set.map(|idx| pl[idx]));
                    compatible_v05 += u64::from(legal_v05);
                    assert!(legal.is_none() || legal_v05);
                    for (i, goal) in goals.iter().copied().enumerate() {
                        let sq = de2(l, goal);
                        global[i].update(sq, set, 0);
                        if let Some(order) = legal {
                            limited[i].update(sq, set, order);
                        }
                        if legal_v05 {
                            v05[i].update(sq, set, 0);
                        }
                    }
                }
            }
        }
    }
    assert_eq!(total, (n * (n + 1) * (n + 2) * (n + 3) / 24) as u64);
    println!(
        r#"{{"palette_size":{n},"total":{total},"compatible":{compatible},"compatible_v05":{compatible_v05},"thresholds":{{"max_pair_de":{DE},"max_edge_dL":{EDGE},"max_diagonal_dL":{DIAG}}},"thresholds_v05":{{"max_pair_de":{DE},"max_L_span":{MAX_SPAN},"max_L_variance":{MAX_VAR}}},"targets":["#
    );
    for (i, t) in goals.iter().copied().enumerate() {
        assert!(
            global[i].sq <= v05[i].sq
                && v05[i].sq <= limited[i].sq
                && limited[i].sq <= single[i].sq
        );
        let row = |best: Best| best.json(t, &p, &pl, &codes);
        println!(
            r##"{}{{"target":"#{}","target_oklab":{t:?},
 "global":{},
 "limited":{},
 "v05":{},
 "single":{}}}"##,
            if i == 0 { "" } else { "," },
            TARGETS[i],
            row(global[i]),
            row(limited[i]),
            row(v05[i]),
            row(single[i])
        );
    }
    println!("]}}");
}
