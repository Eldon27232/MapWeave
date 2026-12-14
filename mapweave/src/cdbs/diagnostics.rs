//! Rebuild the before/after diagnostics with the actual height solver,
//! including a replay of 0.4 by disabling the new sparse highlight index.
//! The regular application does not include these fixtures or exports.
use super::*;
use crate::{audit, highlights, mixing};
use arachne_core::color::{OkLab, linear_to_srgb};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

type Ids = [u8; 4];
type Rgb = [u8; 3];
const NAMES: [&str; 12] = [
    "暖白",
    "暖白",
    "冷白",
    "冷白",
    "浅粉",
    "浅粉",
    "浅肤色",
    "浅肤色",
    "米白",
    "米白",
    "中性对照",
    "中性对照",
];
const BLOCK: usize = 64;
const TERMS: [&str; 7] = [
    "anchor", "noise", "cost", "edges", "spatial", "dc", "checker",
];
fn hex(c: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}
fn parse(c: &str) -> Rgb {
    std::array::from_fn(|i| u8::from_str_radix(&c[1 + 2 * i..3 + 2 * i], 16).unwrap())
}
fn sorted(mut ids: Ids) -> Ids {
    ids.sort_unstable();
    ids
}
fn mean(p: &Paint, ids: Ids) -> [f32; 3] {
    // Same summation order as the audit/export path.
    std::array::from_fn(|j| {
        [0, 2, 1, 3]
            .iter()
            .map(|&i| p.colors[ids[i] as usize].lin[j])
            .sum::<f32>()
            * 0.25
    })
}
fn shape(p: &Paint, ids: Ids, t: OkLab) -> Value {
    let lin = mean(p, ids);
    let lab = linear_to_oklab(lin);
    let ls = ids.map(|c| p.colors[c as usize].lab[0]);
    let l = ls.iter().sum::<f32>() * 0.25;
    let sd = (ls.iter().map(|&v| (v - l).powi(2)).sum::<f32>() * 0.25).sqrt();
    json!({"codes":ids,"colors":ids.map(|c|hex(p.colors[c as usize].rgb)),
           "mixed":hex(linear_to_srgb(lin)),"linear_rgb":lin,"de_x100":100.*oklab_dist2(t,lab).sqrt(),
           "span":ls.into_iter().fold(0.,f32::max)-ls.into_iter().fold(1.,f32::min),"rms_L":sd})
}
#[derive(Default)]
struct RangeStats {
    moments: [f64; 3],
    errors: f64,
    count: usize,
    frequency: BTreeMap<Rgb, usize>,
    combinations: BTreeMap<Ids, usize>,
    terms: [f64; 7],
}
impl RangeStats {
    // Spatial energies are signed e_i (K e)_i contributions. Count each
    // undirected edge once, at its northern or western endpoint.
    fn accumulate(&mut self, m: &Model, tile: &Tile, i: usize) {
        let g = &tile.groups[gid(i)];
        let pos = [i, i + 1, i + SIDE, i + SIDE + 1];
        let ids = pos.map(|j| tile.ids[j]);
        let lin = mean(m.p, ids);
        let delta = oklab_dist2(g.lab, linear_to_oklab(lin)).sqrt();
        self.count += 1;
        self.errors += delta as f64;
        for j in 0..3 {
            self.moments[j] += lin[j] as f64;
        }
        *self.frequency.entry(linear_to_srgb(lin)).or_default() += 1;
        *self.combinations.entry(ids).or_default() += 1;
        let mut sum = [0.; 4];
        self.terms[0] += g.loss as f64;
        for j in pos {
            let id = tile.ids[j];
            let c = m.p.colors[id as usize];
            self.terms[1] += (m.site::<true>(g, id) - c.penalty) as f64;
            self.terms[2] += c.penalty as f64;
            let k = pad(j);
            for nb in [k + 1, k + STRIDE] {
                self.terms[3] += edge_loss(
                    &tile.limits,
                    k,
                    nb,
                    tile.light[k],
                    tile.light[nb],
                    tile.knee,
                ) as f64;
            }
            let e = diff(m.lms[id as usize], lms_y(g.target), g.adapt, j);
            sum = add(sum, e);
            self.terms[4] += dot(scale(e, g.visibility), tile.grad[k]) as f64;
        }
        let grad = tile.low_grad[coarse(i)];
        self.terms[5] += (0..3).map(|k| (sum[k] * grad[k]) as f64).sum::<f64>();
        self.terms[6] += (sum[3] * grad[3]) as f64;
    }
    fn report(&self, p: &Paint, t: OkLab, id: &str) -> Value {
        let n = self.count as f64;
        let avg = self.moments.map(|v| (v / n) as f32);
        let col = linear_to_oklab(avg);
        let (&rgb, &frequency) = self.frequency.iter().max_by_key(|e| e.1).unwrap();
        let (&ids, &oriented_count) = self
            .combinations
            .iter()
            .filter(|(ids, _)| linear_to_srgb(mean(p, **ids)) == rgb)
            .max_by_key(|e| e.1)
            .unwrap();
        let mut loss = json!({});
        for (term, &v) in TERMS.iter().zip(&self.terms) {
            loss[*term] = json!(v / n);
        }
        loss["total"] = json!(self.terms.iter().sum::<f64>() / n);
        let chroma = |v: OkLab| v[1].hypot(v[2]);
        let hue = |v: OkLab| v[2].atan2(v[1]).to_degrees();
        let dh = (chroma(col).min(chroma(t)) >= 0.003)
            .then(|| (hue(col) - hue(t) + 540.).rem_euclid(360.) - 180.);
        json!({"id":id,"mixed":hex(rgb),"colors":ids.map(|c|hex(p.colors[c as usize].rgb)),"codes":ids,
          "frequency":frequency,"oriented_count":oriented_count,"groups":self.count,"average":hex(linear_to_srgb(avg)),
          "linear_rgb":avg,"dL":col[0]-t[0],"da":col[1]-t[1],"db":col[2]-t[2],"dC":chroma(col)-chroma(t),"dh":dh,
          "de_x100":oklab_dist2(col,t).sqrt()*100.,"mean_de_x100":100.*self.errors/n,"loss":loss})
    }
}
fn collect(m: &Model, cols: &[Column], n: usize) -> Vec<RangeStats> {
    let mut result: Vec<RangeStats> = (0..n).map(|_| RangeStats::default()).collect();
    let mut energy = 0.;
    for (x, w) in spans(cols.len(), 0) {
        for (z, h) in spans(cols[0].len() - 1, 0) {
            let (tile, value) = Tile::new(m, cols, x, z, w, h, &[], true);
            energy += value;
            let k = (z / (2 * BLOCK)) * 6 + x / (2 * BLOCK);
            for j in (0..h).step_by(2) {
                for i in (0..w).step_by(2) {
                    result[k].accumulate(m, &tile, j * SIDE + i);
                }
            }
        }
    }
    let check = result.iter().flat_map(|v| v.terms).sum::<f64>();
    assert!((check - energy).abs() < 1e-5 * energy.max(1.));
    result
}

#[test]
fn srgb_round_trip_and_linear_means() {
    let p = Paint::new(&Default::default()).unwrap();
    for i in 0..=255u8 {
        let t = f64::from(i) / 255.;
        let linear = if t <= 0.04045 {
            t / 12.92
        } else {
            ((t + 0.055) / 1.055).powf(2.4)
        };
        let decoded = p.lin[i as usize];
        assert!((linear - decoded as f64).abs() < 3e-7);
        assert_eq!(linear_to_srgb([decoded; 3]), [i; 3]);
    }
    let oracle: Value =
        serde_json::from_str(include_str!("../../verify/highlights/oracle.json")).unwrap();
    for case in oracle["targets"].as_array().unwrap() {
        for key in ["global", "limited", "v05", "single"] {
            let result = &case[key];
            let ids: Ids = serde_json::from_value(result["codes"].clone()).unwrap();
            let lin = mean(&p, ids);
            for j in 0..3 {
                assert!((lin[j] as f64 - result["linear_rgb"][j].as_f64().unwrap()).abs() < 3e-7);
            }
            assert_eq!(hex(linear_to_srgb(lin)), result["mixed"]);
        }
    }
}

#[test]
#[ignore = "explicit 12-swatch end-to-end diagnostic and optional report generation"]
fn highlight_diagnostics() {
    let root = Path::new("verify/highlights");
    let oracle: Value =
        serde_json::from_slice(&fs::read(root.join("oracle.json")).unwrap()).unwrap();
    let cases = oracle["targets"].as_array().unwrap();
    let rgbs: Vec<_> = cases
        .iter()
        .map(|o| parse(o["target"].as_str().unwrap()))
        .collect();
    let chart = RgbImage::from_fn(384, 128, |x, y| {
        image::Rgb(rgbs[(y / 64 * 6 + x / 64) as usize])
    });
    let one: Vec<_> = rgbs
        .iter()
        .map(|&rgb| RgbImage::from_pixel(1, 1, image::Rgb(rgb)))
        .collect();
    let mut p = Paint::new(&crate::Config {
        ablate: Some(100),
        ..Default::default()
    })
    .unwrap();
    let mut table = Table::build(&p, "cpu").unwrap();
    let mut retained = Vec::new();
    let quads = mixing::quad_index_traced(&p, |items| retained = items.to_vec());
    let mut rows: Vec<_> = rgbs
        .iter()
        .enumerate()
        .map(|(i, &rgb)| {
            let limited =
                sorted(serde_json::from_value(cases[i]["limited"]["codes"].clone()).unwrap());
            let query = table.address(rgb.map(|v| p.lin[v as usize]));
            let rank = quads.grid[query]
                .iter()
                .position(|&q| sorted(q) == limited)
                .map(|j| j + 1);
            let after_bin = retained.iter().any(|r| sorted(r.ids) == limited);
            let through_pair = table
                .neighbors(rgb)
                .into_iter()
                .flatten()
                .any(|r| sorted(r.ids) == limited);
            json!({"name":NAMES[i],"target":hex(rgb),"old_index_hit":rank.is_some(),"old_rank":rank,
            "old_retained":after_bin,"old_pair_hit":through_pair,"stages":[],"single":[]})
        })
        .collect();
    let mut csv = String::from(
        "target,stage,sample,mixed,average,frequency,groups,NW,NE,SW,SE,dL,da,db,dC,dh_deg,de_x100,mean_de_x100,anchor,noise,cost,edges,spatial,loss_dc,checker,total\n",
    );
    let mut combos = String::from("target,stage,count,mixed,NW,NE,SW,SE,id_NW,id_NE,id_SW,id_SE\n");
    let mut stats = Vec::new();
    for (version, labels) in [
        ("v04", ["old_init", "old"]),
        ("v05", ["init", "final"]),
        ("v06", ["adaptive_init", "adaptive_final"]),
    ] {
        if version == "v06" {
            p = Paint::new(&Default::default()).unwrap();
            table = Table::build(&p, "cpu").unwrap();
            table.highlights = highlights::plans(&p, &chart);
            for (i, &rgb) in rgbs.iter().enumerate() {
                let h = table.highlights[&rgb];
                let exact = shape(&p, h.exact.ids, p.target(rgb));
                let err = exact["de_x100"].as_f64().unwrap();
                let lower = cases[i]["global"]["de_x100"].as_f64().unwrap();
                let prior = cases[i]["v05"]["de_x100"].as_f64().unwrap();
                assert!(err + 0.0001 >= lower && err <= prior + 0.0001);
                if i == 0 {
                    assert!((err - lower).abs() < 0.0001);
                }
                rows[i]["adaptive_exact"] = exact;
            }
        }
        if version == "v05" {
            table.highlights = highlights::plans(&p, &chart);
            assert_eq!(table.highlights.len(), rgbs.len());
            for (i, &rgb) in rgbs.iter().enumerate() {
                let h = table.highlights[&rgb];
                let exact = shape(&p, h.exact.ids, p.target(rgb));
                let expected = cases[i]["v05"]["de_x100"].as_f64().unwrap();
                assert!(
                    (exact["de_x100"].as_f64().unwrap() - expected).abs() < 0.0001,
                    "{} {} vs {expected}",
                    hex(rgb),
                    exact
                );
                rows[i]["exact"] = exact;
                rows[i]["budget"] = json!(h.budget);
                if h.fraction > 0. {
                    rows[i]["partner"] = shape(&p, h.partner.ids, p.target(rgb));
                    rows[i]["partner_probability"] = json!(h.fraction);
                }
                rows[i]["nearest_scored"] = shape(&p, h.near[0].ids, p.target(rgb));
            }
        }
        let index = if version == "v06" {
            table.quads(&p)
        } else {
            &quads
        };
        let mut m = Model::with_index(&p, &chart, &table, index);
        for (sample, img) in
            std::iter::once((None, &chart)).chain(one.iter().enumerate().map(|(i, p)| (Some(i), p)))
        {
            m.img = img;
            if let Some(i) = sample {
                // Evaluate the same ordered chips with both objectives, even
                // for a candidate that the hard constraint would have rejected.
                for key in ["global", "limited", "v05"] {
                    let ids: Ids = serde_json::from_value(cases[i][key]["codes"].clone()).unwrap();
                    let forced: Vec<_> = (0..2)
                        .map(|x| solve::heights(&p, &[ids[x], ids[x + 2]]))
                        .collect();
                    rows[i]["counterfactual"][version][key] =
                        collect(&m, &forced, 1)[0].report(&p, p.target(rgbs[i]), key);
                }
            }
            let mut cols = solve::solve(&p, img, Some(&table));
            let mut rep = Report::default();
            for stage in 0..2 {
                if stage == 1 {
                    rep = optimize(&m, &mut cols);
                }
                let label = labels[stage];
                let audit = audit::check(&p, img, &cols, 2).unwrap();
                if stage == 1 && sample.is_none() {
                    // Hash decoded RGB, not PNG bytes: these Windows GNU
                    // reference runs predate the current PNG writer. Other
                    // platforms can use different libm implementations.
                    let fingerprint = |pixels: &RgbImage| {
                        pixels.as_raw().iter().fold(0xcbf29ce484222325u64, |a, &v| {
                            (a ^ v as u64).wrapping_mul(0x100000001b3)
                        })
                    };
                    let actual = [fingerprint(&audit.actual), fingerprint(&audit.mixed)];
                    if cfg!(all(
                        target_arch = "x86_64",
                        target_os = "windows",
                        target_env = "gnu"
                    )) {
                        match version {
                            "v04" => assert_eq!(actual, [0x239931fe32c2203b, 0x733b24f2a9f1411c]),
                            "v05" => assert_eq!(actual, [0x3441daa99967c085, 0xe4db6ab7a7bd3639]),
                            _ => {}
                        }
                    }
                    // Reproduce the entire solve on one worker, including
                    // the adaptive path, without relying on bundled previews.
                    let single_thread = rayon::ThreadPoolBuilder::new()
                        .num_threads(1)
                        .build()
                        .unwrap()
                        .install(|| {
                            let mut again = solve::solve(&p, img, Some(&table));
                            optimize(&m, &mut again);
                            audit::check(&p, img, &again, 2).unwrap()
                        });
                    assert!(
                        single_thread.actual == audit.actual,
                        "{version} map differs across workers"
                    );
                    assert!(
                        single_thread.mixed == audit.mixed,
                        "{version} mixture differs across workers"
                    );
                    let recomputed = energy(&m, &cols);
                    assert!((rep.final_energy - recomputed).abs() < 1e-4 * recomputed.max(1.));
                    stats.push(json!({"version":version,"cdbs":rep,"fresh_energy":recomputed}));
                }
                let sums = collect(&m, &cols, if sample.is_some() { 1 } else { rgbs.len() });
                for (k, part) in sums.iter().enumerate() {
                    let i = sample.unwrap_or(k);
                    let rgb = rgbs[i];
                    let a = part.report(&p, p.target(rgb), label);
                    if version != "v04" && stage == 1 && i == 0 {
                        if version == "v06" && sample.is_some() {
                            assert_eq!(a["mixed"], cases[0]["global"]["mixed"]);
                        }
                        let max_error = if sample.is_some() { 1.3 } else { 0.6 };
                        assert!(
                            a["de_x100"].as_f64().unwrap() < max_error,
                            "warm white lost chroma"
                        );
                    }
                    let key = if sample.is_some() { "single" } else { "stages" };
                    let mut fields = vec![
                        hex(rgb),
                        label.to_string(),
                        key.to_string(),
                        a["mixed"].as_str().unwrap().into(),
                        a["average"].as_str().unwrap().into(),
                        a["frequency"].to_string(),
                        a["groups"].to_string(),
                    ];
                    fields.extend(
                        a["colors"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|x| x.as_str().unwrap().to_string()),
                    );
                    for field in ["dL", "da", "db", "dC", "dh", "de_x100", "mean_de_x100"] {
                        fields.push(if a[field].is_null() {
                            String::new()
                        } else {
                            a[field].to_string()
                        });
                    }
                    for field in TERMS.into_iter().chain(["total"]) {
                        fields.push(a["loss"][field].to_string());
                    }
                    writeln!(csv, "{}", fields.join(",")).unwrap();
                    if sample.is_none() {
                        for (&ids, count) in &part.combinations {
                            let [a, b, c, d] = ids;
                            let colors = ids.map(|x| hex(p.colors[x as usize].rgb)).join(",");
                            writeln!(
                                combos,
                                "{},{label},{count},{},{colors},{a},{b},{c},{d}",
                                hex(rgb),
                                hex(linear_to_srgb(mean(&p, ids)))
                            )
                            .unwrap();
                        }
                    }
                    rows[i][key].as_array_mut().unwrap().push(a);
                }
            }
        }
    }
    let data = json!({"targets":rows,"runs":stats,"retained_bins":retained.len()});
    // The checked-in 0.4–0.6 diagnostics are historical evidence, not
    // scratch output. Opt in with a fresh directory outside the fixtures.
    if let Some(folder) = std::env::var_os("MAPWEAVE_DIAGNOSTICS_DIR").filter(|d| !d.is_empty()) {
        let out = Path::new(&folder);
        fs::create_dir(out)
            .expect("MAPWEAVE_DIAGNOSTICS_DIR must be a new directory with an existing parent");
        fs::write(
            out.join("data.json"),
            serde_json::to_vec_pretty(&data).unwrap(),
        )
        .unwrap();
        fs::write(out.join("losses.csv"), csv).unwrap();
        fs::write(out.join("combinations.csv"), combos).unwrap();
    }
}
