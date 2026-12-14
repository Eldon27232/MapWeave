//! Constrained Color Direct Binary Search.
//! F acts on a linear-light opponent residual, not on the output bitmaps.
//! Keep g = FᵀF e, score replacements and exchanges against that same g,
//! then scatter the accepted deltas into g before considering the next move.
use crate::{
    blue,
    mixing::{Table, excess},
    palette::Paint,
    reach::Reach,
    solve::{self, Column},
};
use arachne_core::{
    color::{linear_to_oklab, oklab_dist2},
    dbs::autocorr,
    metric::{Viewing, opponent_kernels},
};
use image::RgbImage;
use rayon::prelude::*;
use serde::Serialize;

mod assignment;
mod filter;
const SIDE: usize = 64;
const R: usize = 6;
const D: usize = 2 * R + 1;
const HALO: usize = 2 * R;
const STRIDE: usize = SIDE + 2 * HALO;
const SMALL: usize = STRIDE / 2;
const PASSES: usize = 3;
type Vector = [f32; 4]; // Y, RG, BY, demodulated linear luminance
// Scale by the RMS ratio of independent samples across the support:
// 14x14 physical pixels for DC, 7x7 independent group phases for the
// diagonal luminance carrier.
const SCALE: f32 = (R + 1) as f32;
const DC: Vector = [2. * SCALE, 2. * SCALE, 2. * SCALE, SCALE];
pub(crate) const GROUP_DC: f32 = 4. * DC[0];
pub(crate) fn fidelity(p: &Paint) -> f32 {
    16. * (0.35 + 1.2 * p.accuracy)
}
type Kernel = [[Vector; D]; D];

#[derive(Serialize, Debug, Default)]
pub struct Report {
    pub passes: usize,
    pub replacements: usize,
    pub pair_recolors: usize,
    pub group_recolors: usize,
    pub swaps: usize,
    pub cross_group_swaps: usize,
    pub initial_energy: f64,
    pub final_energy: f64,
    pub pass_energy: Vec<f64>,
}
#[derive(Default)]
struct Changes {
    count: usize,
    pairs: usize,
    groups: usize,
    swaps: usize,
    cross: usize,
    delta: f64,
}

// Adapted from rscolorq, color/rgb.rs::calculate_filter_weights and
// quant/utility.rs::compute_b_array, commit 220a506c. See vendor/rscolorq-LICENSE-MIT.txt.
// One scalar radial filter suffices here because geometry is shared across channels.
fn radial_b(dithering_level: f64) -> [[f32; D]; D] {
    let mut f = [[0f64; 5]; 5];
    let mut sum = 0.;
    for (z, row) in f.iter_mut().enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            *v = (-(x as f64 - 2.).hypot(z as f64 - 2.) / dithering_level.powi(2)).exp();
            sum += *v;
        }
    }
    f.iter_mut().flatten().for_each(|v| *v /= sum);
    let mut b = [[0.; D]; D];
    for (jz, row) in b.iter_mut().enumerate() {
        for (jx, out) in row.iter_mut().enumerate() {
            for (kz, frow) in f.iter().enumerate() {
                for (kx, &v) in frow.iter().enumerate() {
                    if (jx..jx + 5).contains(&(kx + R)) && (jz..jz + 5).contains(&(kz + R)) {
                        *out += (v * f[kz + R - jz][kx + R - jx]) as f32;
                    }
                }
            }
        }
    }
    b
}
fn make_kernel(soft: f32) -> Kernel {
    let a = opponent_kernels(Viewing::framed(7.), R / 2).map(|k| autocorr(&k));
    let b = radial_b(1.);
    // Squared local Fourier coefficients of the error at (π,0),(0,π),
    // (π,π). Modulating a sliding window's autocorrelation shifts its
    // frequency response without choosing any phase for the output.
    let smooth = autocorr(&[1. / 7.; 7]);
    std::array::from_fn(|z| {
        std::array::from_fn(|x| {
            let sx = if x % 2 == 0 { 1. } else { -1. };
            let sz = if z % 2 == 0 { 1. } else { -1. };
            let window = smooth[z] * smooth[x];
            let alias = (sx + sz + sx * sz) * window;
            std::array::from_fn(|c| {
                if c == 3 {
                    0.
                } else {
                    0.65 * a[c][x] * a[c][z] + 0.35 * b[z][x] + window + 0.26 * soft * alias
                }
            })
        })
    })
}

// The reconstruction error is measured at all phases of a 2x2 pixel
// aperture, not just within the four chips of a source pixel. Integrate
// squared responses, not kernels, so distances cannot cancel one another.
// The carrier monitor uses the visible response of a *raw* map at Nyquist,
// since an exact 2x2 aperture alone would be blind to periodic screens.
fn reconstruction(views: &[f32]) -> (Kernel, f32) {
    let mut out = [[[0.; 4]; D]; D];
    let mut checker = 0.;
    let win = autocorr(&[1. / 7.; 7]);
    for &distance in views {
        let filters = opponent_kernels(Viewing::framed(distance), (R - 1) / 2);
        for (c, filter) in filters.iter().enumerate() {
            let nyquist = filter
                .iter()
                .enumerate()
                .map(|(i, &v)| if i % 2 == 0 { v } else { -v })
                .sum::<f32>()
                .powi(2);
            if c == 0 {
                checker += nyquist.powi(2);
            }
            let mut aperture = [0.; R + 1];
            for (j, &v) in filter.iter().enumerate() {
                aperture[j] += v * 0.5;
                aperture[j + 1] += v * 0.5;
            }
            // Interpolate the two samples along each axis at offsets
            // uniformly spanning +/- half a map chip from the footprint
            // center. The weights are 1/2 +/- offset/2. Their expected
            // autocorrelation is 11/12 box power + 1/12 native power.
            // Integrate each axis independently, before forming the 2D
            // response. This covers near-Nyquist leakage, not just peaks.
            let mut native = [0.; R + 1];
            native[..filter.len()].copy_from_slice(filter);
            let raw = autocorr(&native);
            let mut ac = autocorr(&aperture);
            for i in 0..D {
                ac[i] += (raw[i] - ac[i]) / 12.;
            }
            for z in 0..D {
                for x in 0..D {
                    let sx = if x % 2 == 0 { nyquist } else { -nyquist };
                    let sz = if z % 2 == 0 { nyquist } else { -nyquist };
                    out[z][x][c] += (ac[x] * ac[z] + (sx + sz + sx * sz) * win[x] * win[z])
                        / views.len() as f32;
                }
            }
        }
    }
    (out, checker / views.len() as f32)
}
// Use the tangent of OKLab at the local illuminant for the linear part of CDBS.
// LMS derivatives are held fixed within each footprint so the mean of
// the residuals equals the residual of the physical linear-light mean.
// The group anchor still evaluates the nonlinear transform exactly.
#[inline]
fn lms_y([r, g, b]: [f32; 3]) -> Vector {
    [
        0.41222146 * r + 0.53633255 * g + 0.051445995 * b,
        0.2119035 * r + 0.6806995 * g + 0.10739696 * b,
        0.08830246 * r + 0.28171885 * g + 0.6299787 * b,
        0.2126729 * r + 0.7151522 * g + 0.072175 * b,
    ]
}
#[inline]
fn tangent([l, a, b]: [f32; 3]) -> Vector {
    let lms_root = [
        l + 0.39633778 * a + 0.21580376 * b,
        l - 0.105561346 * a - 0.06385417 * b,
        l - 0.08948418 * a - 1.2914855 * b,
        l,
    ];
    lms_root.map(|v| 1. / (3. * (v * v).max(0.08)))
}
#[inline]
fn linear_bias(v: Vector, adapt: Vector) -> [f32; 3] {
    let [l, a, b, _] = std::array::from_fn::<_, 4, _>(|i| v[i] / DC[i]);
    let x = (l + 0.39633778 * a + 0.21580376 * b) / adapt[0];
    let y = (l - 0.105561346 * a - 0.06385417 * b) / adapt[1];
    let z = (l - 0.08948418 * a - 1.2914855 * b) / adapt[2];
    [
        4.0767417 * x - 3.3077116 * y + 0.23096994 * z,
        -1.268438 * x + 2.6097574 * y - 0.3413194 * z,
        -0.0041960863 * x - 0.7034186 * y + 1.7076147 * z,
    ]
}
#[inline(always)]
fn diff(a: Vector, b: Vector, adapt: Vector, i: usize) -> Vector {
    let [x, y, z, v] = std::array::from_fn::<_, 4, _>(|c| (a[c] - b[c]) * adapt[c]);
    [
        0.21045426 * x + 0.7936178 * y - 0.004072047 * z,
        1.9779985 * x - 2.4285922 * y + 0.4505937 * z,
        0.025904037 * x + 0.78277177 * y - 0.80867577 * z,
        if (i ^ (i / SIDE)) & 1 == 0 { v } else { -v },
    ]
}
#[inline(always)]
fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}
#[inline(always)]
fn bilinear(a: Vector, b: Vector, k: Vector) -> f32 {
    a[0] * b[0] * k[0] + a[1] * b[1] * k[1] + a[2] * b[2] * k[2] + a[3] * b[3] * k[3]
}
#[inline(always)]
fn add_scaled(dst: &mut [Vector], src: &[Vector], weight: Vector) {
    for (d, s) in dst.iter_mut().zip(src) {
        for c in 0..4 {
            d[c] += s[c] * weight[c];
        }
    }
}
#[inline(always)]
fn scale(a: Vector, s: f32) -> Vector {
    a.map(|v| v * s)
}
// Row sum of the finite 7-tap box autocorrelation on the real image.
// Each missing prefix/suffix is a triangle; artificial tile edges do not
// reduce support. At 1x1 the joint mass is 1/49, at full support it is 1.
fn support(x: u32, n: u32) -> f32 {
    let missing = |d: u32| {
        let k = (R as u32).saturating_sub(d);
        (k * (k + 1) / 2) as f32
    };
    1. - (missing(x) + missing(n - 1 - x)) / (SCALE * SCALE)
}
#[inline(always)]
fn gid(i: usize) -> usize {
    (i / 128) * 32 + (i % 64) / 2
}
#[inline(always)]
fn pad(i: usize) -> usize {
    (i / SIDE + HALO) * STRIDE + i % SIDE + HALO
}
#[inline(always)]
fn coarse(i: usize) -> usize {
    (i / (2 * SIDE) + R) * SMALL + (i % SIDE) / 2 + R
}
#[inline(always)]
fn add(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|j| a[j] + b[j])
}
#[derive(Clone, Copy, Default)]
struct Group {
    visibility: f32,
    highlight: Option<[u8; 3]>,
    target: [f32; 3],
    lab: [f32; 3],
    adapt: Vector,
    local: f32,
    mean: [f32; 3],
    loss: f32,
    near: [u8; 8],
}
struct Model<'a> {
    p: &'a Paint,
    img: &'a RgbImage,
    table: &'a Table,
    lms: [Vector; 256],
    kernel: Kernel,
    low: Kernel,
    quads: &'a crate::mixing::QuadIndex,
    fidelity: f32,
    soft: f32,
}
impl<'a> Model<'a> {
    fn new(p: &'a Paint, img: &'a RgbImage, table: &'a Table) -> Self {
        Self::with_index(p, img, table, table.quads(p))
    }
    fn with_index(
        p: &'a Paint,
        img: &'a RgbImage,
        table: &'a Table,
        quads: &'a crate::mixing::QuadIndex,
    ) -> Self {
        // Additional sliding DC loss on 7x7 *source* means.  Each chip
        // contributes 1/4 of its error. Price the mean per physical site.
        let dc = autocorr(&[1. / 7.; 7]);
        let soft = p.ablate.unwrap_or(0) as f32 / 100.;
        let (kernel, checker) = if p.ablate.is_some() {
            (make_kernel(soft), soft)
        } else {
            reconstruction(&p.views)
        };
        let mut gains = DC;
        gains[3] *= checker;
        Self {
            p,
            img,
            table,
            lms: p.colors.map(|c| lms_y(c.lin)),
            kernel,
            soft,
            low: std::array::from_fn(|z| {
                std::array::from_fn(|x| gains.map(|w| w * dc[x] * dc[z] * 0.25))
            }),
            quads,
            // Anchor the four-site mean at source resolution, including
            // fine features where averaging nearby residuals is misleading.
            fidelity: fidelity(p),
        }
    }
    #[inline]
    fn site<const LEGACY: bool>(&self, g: &Group, id: u8) -> f32 {
        let c = self.p.colors[id as usize];
        if !LEGACY {
            return c.penalty;
        }
        let dl = c.lab[0] - g.lab[0];
        self.soft * self.p.noise * (0.55 * dl * dl + 0.45 * oklab_dist2(c.lab, g.lab)) + c.penalty
    }
    #[inline]
    fn mean_after(&self, g: &Group, a: u8, b: u8) -> [f32; 3] {
        let u = self.p.colors[a as usize].lin;
        let v = self.p.colors[b as usize].lin;
        std::array::from_fn(|c| g.mean[c] + (v[c] - u[c]) * 0.25)
    }
    #[inline]
    fn loss(&self, g: &Group, mean: [f32; 3]) -> f32 {
        self.fidelity * g.local * oklab_dist2(linear_to_oklab(mean), g.lab)
    }
}

// Construct a tile with the *current* neighboring columns as halo, including
// previous tiles in this band. No padding at internal image boundaries.
struct Tile {
    w: usize,
    h: usize,
    z0: usize,
    ids: Vec<u8>,
    groups: Vec<Group>,
    grad: Vec<Vector>,
    low_grad: Vec<Vector>,
    light: Vec<f32>,
    limits: Vec<f32>,
    knee: EdgePenalty,
}
#[derive(Clone, Copy)]
struct EdgePenalty {
    threshold: f32,
    gain: f32,
}
// Use one identical, source-dependent edge function in the full energy
// and every incremental delta. A minimum-contrast allowance is shared by
// both endpoints. It never changes the lightness residual or map colors.
#[inline(always)]
fn edge_loss(limits: &[f32], i: usize, j: usize, a: f32, b: f32, knee: EdgePenalty) -> f32 {
    if knee.gain == 0. {
        return 0.;
    }
    let budget = limits[i].max(limits[j]);
    if budget <= knee.threshold {
        return knee.gain * excess(a, b, knee.threshold);
    }
    let d = (a - b).abs();
    knee.gain * ((d - budget).max(0.).powi(2) + 4. * (d * d - budget.max(0.14).powi(2)).max(0.))
}
impl Tile {
    // Estimate the adaptation point in linear light at the same scale as
    // the DC filter. The source itself is never replaced by this mean.
    // A rolling vertical/horizontal box sum includes real image neighbors
    // even at a band boundary. Return a local contrast normalization too.
    fn adaptation(m: &Model, x0: usize, z0: usize, w: usize, h: usize) -> Vec<Vector> {
        const B: usize = R / 2;
        let (iw, ih) = (m.img.width() as usize, m.img.height() as usize);
        let (left, top) = (x0.saturating_sub(R), z0.saturating_sub(R));
        let (right, bottom) = ((x0 + w + R).min(iw), (z0 + h + R).min(ih));
        let mut out = vec![[0.; 4]; SMALL * SMALL];
        // Keep rolling moments in double precision. Cancellation in
        // nearly flat fields otherwise changes the contrast at band seams.
        let mut rows = vec![[0f64; 4]; (SMALL + 2 * B) * SMALL];
        let combine = |a: [f64; 4], b: [f64; 4]| std::array::from_fn::<_, 4, _>(|i| a[i] + b[i]);
        let read = |x: usize, z: usize| {
            let [r, g, b] = m
                .img
                .get_pixel(x as u32, z as u32)
                .0
                .map(|c| m.p.lin[c as usize] as f64);
            [r, g, b, r * r + g * g + b * b]
        };
        for z in top.saturating_sub(B)..(bottom + B).min(ih) {
            let mut sum = [0.; 4];
            for u in left.saturating_sub(B)..(left + B).min(iw) {
                sum = combine(sum, read(u, z));
            }
            for x in left..right {
                if x + B < iw {
                    sum = combine(sum, read(x + B, z));
                }
                rows[(z + B + R - z0) * SMALL + x + R - x0] = sum;
                if x >= B {
                    sum = combine(sum, read(x - B, z).map(|v| -v));
                }
            }
        }
        for z in top..bottom {
            let len = (z + B + 1).min(ih) - z.saturating_sub(B);
            for x in left..right {
                let i = (z + R - z0) * SMALL + x + R - x0;
                let mut s = [0.; 4];
                for y in 0..=2 * B {
                    s = combine(s, rows[i + y * SMALL]);
                }
                let n = len * ((x + B + 1).min(iw) - x.saturating_sub(B));
                let [r, g, b, sq] = s.map(|v| v / n as f64);
                let power = r * r + g * g + b * b;
                let variance = (sq - power).max(0.);
                let ratio = (variance / sq.max(0.005)).sqrt() as f32;
                let mut scale = tangent(linear_to_oklab([r, g, b].map(|v| v as f32)));
                // Protect chromatic DC in textured areas where the
                // detail anchor otherwise dominates. Match the coherent
                // checker channel at the actual source lightness below.
                let boost = (1. + (SCALE - 1.) * ratio).sqrt();
                for k in &mut scale[..3] {
                    *k *= boost;
                }
                out[i] = scale;
            }
        }
        out
    }
    fn new(
        m: &Model,
        cols: &[Column],
        x0: usize,
        z0: usize,
        w: usize,
        h: usize,
        reaches: &[Reach],
        energy: bool,
    ) -> (Self, f64) {
        let mut ids = vec![0; SIDE * SIDE];
        let mut groups = vec![Group::default(); SIDE * SIDE / 4];
        let mut e = vec![[0.; 4]; STRIDE * STRIDE];
        let mut grad = vec![[0.; 4]; STRIDE * STRIDE];
        let mut sums = vec![[0.; 4]; SMALL * SMALL];
        let mut low_grad = vec![[0.; 4]; SMALL * SMALL];
        let mut limits = vec![0.; STRIDE * STRIDE];
        let mut light = vec![f32::NAN; STRIDE * STRIDE];
        let knee = EdgePenalty {
            threshold: m.p.light_span * std::f32::consts::FRAC_1_SQRT_2,
            gain: m.soft,
        };
        let mut value = 0f64;
        let adaptation = Self::adaptation(m, x0 / 2, z0 / 2, w / 2, h / 2);
        // The source stencil shares four of its five conversions with
        // neighboring stencils. Decode each row once, including the real
        // one-pixel rim outside this tile's halo. A three-row ring keeps
        // memory independent of the input resolution.
        let left = x0.saturating_sub(HALO) / 2;
        let top = z0.saturating_sub(HALO) / 2;
        let right = (x0 + w + HALO).min(cols.len()) / 2;
        let bottom = (z0 + h + HALO).min(cols[0].len() - 1) / 2;
        let mut source = [[[0.; 3]; SMALL + 2]; 3];
        let decode = |row: &mut [[f32; 3]; SMALL + 2], v: usize| {
            let v = v.min(m.img.height() as usize - 1) as u32;
            for (i, col) in row[..right - left + 2].iter_mut().enumerate() {
                let u = (left + i).saturating_sub(1).min(m.img.width() as usize - 1);
                *col = m.p.target(m.img.get_pixel(u as u32, v).0);
            }
        };
        decode(&mut source[0], top.saturating_sub(1));
        decode(&mut source[1], top);
        for v in top..bottom {
            let row = v - top;
            decode(&mut source[(row + 2) % 3], v + 1);
            let (above, here, below) = (
                &source[row % 3],
                &source[(row + 1) % 3],
                &source[(row + 2) % 3],
            );
            for u in left..right {
                let (x, z) = (2 * u, 2 * v);
                let (u, v) = (u as u32, v as u32);
                let rgb = m.img.get_pixel(u, v).0;
                let target = rgb.map(|c| m.p.lin[c as usize]);
                let j = u as usize + 1 - left;
                let lab = here[j];
                let mut adapt = adaptation[((z + HALO - z0) / 2) * SMALL + (x + HALO - x0) / 2];
                adapt[3] = tangent(lab)[3];
                // At transitions anchor the actual pixel more strongly:
                // residuals on either side can cancel in a low-pass cost
                // even when both sides are inaccurate. Use the original
                // image, including across tile boundaries.
                let mut edge = 0f32;
                let mut texture = 0f32;
                for neighbor in [here[j - 1], here[j + 1], above[j], below[j]] {
                    let contrast = oklab_dist2(lab, neighbor);
                    edge = edge.max(contrast);
                    texture += contrast;
                }
                let mut local = 1. + (SCALE - 1.) * edge / (edge + (m.p.light_span * 0.5).powi(2));

                // Local divisive masking. Original edges already charge more
                // for pixel error. Keep DC unmasked even on texture.
                let visibility = if m.p.ablate.is_some() {
                    1.
                } else {
                    // Restore missing flat-field DC gain at the nonlinear
                    // color anchor. Charge texture only over observed support.
                    let mass = support(u, m.img.width()) * support(v, m.img.height());
                    local += (1. - mass) * GROUP_DC / m.fidelity;
                    (mass / (1. + texture / m.p.light_span.powi(2))).sqrt()
                };
                adapt[3] *= visibility;
                let orig = lms_y(target);
                let hplan = m.table.highlights.get(&rgb);
                let budget = hplan.map_or(0., |h| h.budget);
                let inside = (x0..x0 + w).contains(&x) && (z0..z0 + h).contains(&z);
                let mut mean = [0.; 3];
                for j in 0..4 {
                    let xx = x + j % 2;
                    let zz = z + j / 2;
                    let id = if (x0..x0 + w).contains(&xx) && !reaches.is_empty() {
                        reaches[xx - x0].codes()[zz]
                    } else {
                        cols[xx][zz + 1].code
                    };
                    let v = diff(m.lms[id as usize], orig, adapt, j % 2 + SIDE * (j / 2));
                    e[(zz + HALO - z0) * STRIDE + xx + HALO - x0] = scale(v, visibility);
                    light[(zz + HALO - z0) * STRIDE + xx + HALO - x0] =
                        m.p.colors[id as usize].lab[0] - lab[0];
                    limits[(zz + HALO - z0) * STRIDE + xx + HALO - x0] = budget;
                    let k = ((z + HALO - z0) / 2) * SMALL + (x + HALO - x0) / 2;
                    sums[k] = add(sums[k], v);
                    if inside {
                        ids[(zz - z0) * SIDE + xx - x0] = id;
                        let lin = m.p.colors[id as usize].lin;
                        for k in 0..3 {
                            mean[k] += lin[k] * 0.25;
                        }
                    }
                }
                if inside {
                    let g = &mut groups[gid((z - z0) * SIDE + x - x0)];
                    // The same source mask is used on both sides of every tile boundary.
                    *g = Group {
                        visibility,
                        highlight: hplan.map(|_| rgb),
                        target,
                        lab,
                        adapt,
                        local,
                        mean,
                        loss: 0.,
                        near: m.table.local(rgb),
                    };
                    g.loss = m.loss(g, mean);
                    if energy {
                        value += g.loss as f64;
                    }
                }
            }
        }
        filter::correlate::<SMALL>(
            &mut low_grad[R * (SMALL + 1)..],
            &sums,
            &m.low,
            w / 2,
            h / 2,
        );
        filter::correlate::<STRIDE>(
            &mut grad[HALO * (STRIDE + 1)..],
            &e[(HALO - R) * (STRIDE + 1)..],
            &m.kernel,
            w,
            h,
        );
        if energy {
            for z in 0..h / 2 {
                let a = (z + R) * SMALL + R;
                for x in 0..w / 2 {
                    value += dot(sums[a + x], low_grad[a + x]) as f64;
                }
            }
            for z in 0..h {
                let a = (z + HALO) * STRIDE + HALO;
                for x in 0..w {
                    let i = z * SIDE + x;
                    value += dot(e[a + x], grad[a + x]) as f64
                        + m.site::<true>(&groups[gid(i)], ids[i]) as f64;
                    let k = a + x;
                    value += (edge_loss(&limits, k, k + 1, light[k], light[k + 1], knee)
                        + edge_loss(&limits, k, k + STRIDE, light[k], light[k + STRIDE], knee))
                        as f64;
                }
            }
        }
        (
            Self {
                w,
                h,
                z0,
                ids,
                groups,
                grad,
                low_grad,
                light,
                limits,
                knee,
            },
            value,
        )
    }
    #[inline(always)]
    fn spikes(&self, k: usize, v: f32) -> f32 {
        let l = &self.light;
        let f = |j| edge_loss(&self.limits, k, j, v, l[j], self.knee);
        f(k - 1) + f(k + 1) + f(k - STRIDE) + f(k + STRIDE)
    }
    #[inline(always)]
    fn joint_spikes<const LEGACY: bool>(&self, k: usize, a: f32, j: usize, b: f32) -> f32 {
        if !LEGACY {
            return 0.;
        }
        let u = self.light[k];
        let v = self.light[j];
        let mut delta =
            self.spikes(k, a) - self.spikes(k, u) + self.spikes(j, b) - self.spikes(j, v);
        if matches!(j.abs_diff(k), 1 | STRIDE) {
            let f = |x, y| edge_loss(&self.limits, k, j, x, y, self.knee);
            delta += f(a, b) + f(u, v) - f(a, v) - f(b, u);
        }
        delta
    }
    #[inline(always)]
    fn valid<const LEGACY: bool>(&self, m: &Model, i: usize, id: u8) -> bool {
        if LEGACY && self.groups[gid(i)].highlight.is_some() {
            return crate::highlights::allowed(
                m.p,
                [id, self.ids[i ^ 1], self.ids[i ^ 64], self.ids[i ^ 65]],
            );
        }
        let ok = &m.p.compatible[id as usize];
        ok[self.ids[i ^ 1] as usize]
            && ok[self.ids[i ^ 64] as usize]
            && m.p.diagonal[id as usize][self.ids[i ^ 65] as usize]
    }
    fn apply(&mut self, m: &Model, i: usize, to: u8, update_mean: bool) {
        let old = self.ids[i];
        let g = &mut self.groups[gid(i)];
        let d = diff(m.lms[to as usize], m.lms[old as usize], g.adapt, i);
        self.ids[i] = to;
        self.light[pad(i)] = m.p.colors[to as usize].lab[0] - g.lab[0];
        if update_mean {
            g.mean = m.mean_after(g, old, to);
            g.loss = m.loss(g, g.mean);
        }
        let begin = pad(i) - R * (STRIDE + 1);
        let start = coarse(i) - R * (SMALL + 1);
        for (z, row) in m.kernel.iter().enumerate() {
            let j = begin + z * STRIDE;
            add_scaled(&mut self.grad[j..j + D], row, scale(d, g.visibility));
            let k = start + z * SMALL;
            add_scaled(&mut self.low_grad[k..k + D], &m.low[z], d);
        }
    }
    // Cost of the twelve distinct edges touching a 2x2 footprint. Count
    // the four internal edges just once, even during a simultaneous move.
    #[inline(always)]
    fn block_edges<const LEGACY: bool>(&self, k: usize, v: [f32; 4]) -> f32 {
        if !LEGACY {
            return 0.;
        }
        let l = &self.light;
        let f = |a, b| edge_loss(&self.limits, k, k, a, b, self.knee);
        let outer = |a, j| edge_loss(&self.limits, k, j, a, l[j], self.knee);
        let [a, b, c, d] = v;
        f(a, b)
            + f(a, c)
            + f(b, d)
            + f(c, d)
            + outer(a, k - 1)
            + outer(a, k - STRIDE)
            + outer(b, k + 2)
            + outer(b, k + 1 - STRIDE)
            + outer(c, k + STRIDE - 1)
            + outer(c, k + 2 * STRIDE)
            + outer(d, k + STRIDE + 2)
            + outer(d, k + 2 * STRIDE + 1)
    }
    // Jump across disconnected components of the palette compatibility
    // graph without ever committing an invalid intermediate color/height.
    fn block_move<const LEGACY: bool>(
        &mut self,
        m: &Model,
        reach: &mut [Reach],
        i: usize,
        pass: usize,
        stats: &mut Changes,
    ) {
        let g = &self.groups[gid(i)];
        let center = &m.quads.grid[m.table.address(g.target)];
        let low = self.low_grad[coarse(i)];
        let bias = linear_bias(low, g.adapt);
        let goal = std::array::from_fn(|c| g.target[c] - [1., 3., SCALE][pass] * bias[c]);
        let guided = &m.quads.grid[m.table.address(goal)];
        let pos = [i, i + 1, i + SIDE, i + SIDE + 1];
        let old = pos.map(|a| self.ids[a]);
        let existing = old.map(|id| m.lms[id as usize]);
        let phi = pos.map(|j| add(scale(self.grad[pad(j)], g.visibility), low));
        let dl = |id: u8| m.p.colors[id as usize].lab[0] - g.lab[0];
        let base = g.loss
            + old.iter().map(|&id| m.site::<LEGACY>(g, id)).sum::<f32>()
            + self.block_edges::<LEGACY>(pad(i), old.map(dl));
        let x = i % SIDE;
        let z = self.z0 + i / SIDE;
        // Effective spatial Hessian is M K M. The coarse branch is
        // independent, including in simultaneous swaps across groups.
        let block = |z: usize, x: usize| {
            add(
                scale(m.kernel[z][x], g.visibility * g.visibility),
                m.low[R][R],
            )
        };
        let k0 = block(R, R);
        let k1 = block(R, R + 1);
        let k2 = block(R + 1, R + 1);
        let assignment = assignment::Assignment::new(existing, g.adapt, phi, k0, k1, k2);
        let mut best = -1e-8;
        let mut chosen = old;
        // Rotate shortlist positions so later sweeps can reach a different
        // shade inventory. No color has a reserved location in a footprint.
        let special = g.highlight.and_then(|rgb| m.table.highlights.get(&rgb));
        let additions = special
            .into_iter()
            .flat_map(|plan| {
                plan.near
                    .iter()
                    .chain(&plan.reset)
                    .chain([&plan.exact, &plan.partner])
            })
            .map(|r| &r.ids);
        let detail = m.quads.detail(g.lab, pass);
        for &ids in center[..2]
            .iter()
            .chain(center[2 + 2 * pass..4 + 2 * pass].iter())
            .chain(guided[..3].iter().filter(|v| !center[..2].contains(v)))
            .chain(additions)
            .chain(detail.iter())
        {
            if ids[0] == 0 {
                continue;
            }
            if LEGACY && special.is_some() && !crate::highlights::allowed(m.p, ids) {
                continue;
            }
            let cs = ids.map(|a| m.p.colors[a as usize]);
            let mean = std::array::from_fn(|c| {
                (cs[0].lin[c] + cs[1].lin[c] + cs[2].lin[c] + cs[3].lin[c]) * 0.25
            });
            let fixed =
                m.loss(g, mean) + ids.iter().map(|&id| m.site::<LEGACY>(g, id)).sum::<f32>() - base;
            let mut v = ids;
            v.sort_unstable();
            // For at most two distinct chips (≤6 permutations) computing
            // the bound costs more than the direct loop.
            if !LEGACY && v[0] != v[2] && v[1] != v[3] && (v[0] != v[1] || v[2] != v[3]) {
                let bound = assignment.lower_bound(v.map(|id| m.lms[id as usize]));
                // Do not prune near a floating-point tie. The exact path
                // below keeps its original arithmetic and height tests.
                let margin = 2e-5 * (1. + fixed.abs() + bound.abs());
                if fixed + bound > best + margin {
                    continue;
                }
            }
            loop {
                let ds: [Vector; 4] = std::array::from_fn(|j| {
                    diff(m.lms[v[j] as usize], existing[j], g.adapt, pos[j])
                });
                let [a, b, c, d] = ds;
                // Horizontal and vertical couplings are identical. Combine
                // the four side terms by crossing the two diagonals.
                let cross =
                    bilinear(add(a, d), add(b, c), k1) + bilinear(a, d, k2) + bilinear(b, c, k2);
                let mut delta = fixed + 2. * cross;
                for j in 0..4 {
                    delta += 2. * dot(phi[j], ds[j]) + bilinear(ds[j], ds[j], k0);
                }
                if delta < best
                    && (!LEGACY
                        || special.is_some()
                        || [0, 3].into_iter().all(|j| {
                            let ok = &m.p.compatible[v[j] as usize];
                            ok[v[1] as usize] && ok[v[2] as usize]
                        }))
                {
                    delta += self.block_edges::<LEGACY>(pad(i), v.map(dl));
                    if delta < best
                        && v != old
                        && reach[x].permits_two(z, v[0], z + 1, v[2])
                        && reach[x + 1].permits_two(z, v[1], z + 1, v[3])
                    {
                        best = delta;
                        chosen = v;
                    }
                }
                if !solve::advance(&mut v) {
                    break;
                }
            }
        }
        if chosen == old {
            return;
        }
        for dx in 0..2 {
            reach[x + dx].commit_two(z, chosen[dx], z + 1, chosen[dx + 2]);
        }
        for j in 0..4 {
            if chosen[j] != old[j] {
                self.apply(m, pos[j], chosen[j], true);
            }
        }
        stats.groups += 1;
        stats.delta += best as f64;
    }
    // The historical objective has extra edge terms and two different
    // pair constraints. Specialize once per tile instead of branching on
    // that mode at every proposal. The adaptive path still enforces the
    // same bound on all six pairs of every 2×2 footprint.
    fn sweep<const LEGACY: bool>(
        &mut self,
        m: &Model,
        reach: &mut [Reach],
        order: &[usize],
        pass: usize,
        stats: &mut Changes,
    ) {
        for &i in order {
            let x = i % SIDE;
            let z = i / SIDE;
            if x >= self.w || z >= self.h {
                continue;
            }
            if i & (SIDE + 1) == 0 {
                self.block_move::<LEGACY>(m, reach, i, pass, stats);
            }
            let y = self.z0 + z;
            let id = self.ids[i];
            let g = &self.groups[gid(i)];
            let a = m.lms[id as usize];
            let grad = add(
                scale(self.grad[pad(i)], g.visibility),
                self.low_grad[coarse(i)],
            );
            let k0 = add(
                scale(m.kernel[R][R], g.visibility * g.visibility),
                m.low[R][R],
            );
            let base = m.site::<LEGACY>(g, id);
            let spikes = if LEGACY {
                self.spikes(pad(i), self.light[pad(i)])
            } else {
                0.
            };
            let light = |u: u8| m.p.colors[u as usize].lab[0];
            let mut best = -1e-9f32;
            let mut replace = id;
            let mut partner = None;
            // Add an index query steered by the current low-frequency
            // residual (one vector in linear light). It changes the proposal
            // set, never the original target or the acceptance criterion.
            let old = m.p.colors[id as usize].lin;
            let bias = linear_bias(self.low_grad[coarse(i)], g.adapt);
            let conditional: [f32; 3] =
                std::array::from_fn(|c| old[c] + (g.target[c] - g.mean[c]) * 2.);
            let residual = m.table.residual(conditional);
            let guided = m
                .table
                .residual(std::array::from_fn(|c| conditional[c] - 2. * bias[c]));
            let mut seen = [0u64; 4];
            for &cand in g
                .near
                .iter()
                .chain(residual.iter().take(5))
                .chain(guided.iter().take(5))
            {
                if cand == 0 || cand == id {
                    continue;
                }
                let mask = 1u64 << (cand % 64);
                let used = &mut seen[(cand / 64) as usize];
                if *used & mask != 0 {
                    continue;
                }
                *used |= mask;
                if !self.valid::<LEGACY>(m, i, cand) {
                    continue;
                }
                let d = diff(m.lms[cand as usize], a, g.adapt, i);
                let fixed = 2. * dot(d, grad) + bilinear(d, d, k0) + m.site::<LEGACY>(g, cand)
                    - base
                    - g.loss;
                if fixed - spikes >= best || !reach[x].permits(y, cand) {
                    continue;
                }
                let delta = if LEGACY {
                    fixed + self.spikes(pad(i), light(cand) - g.lab[0]) - spikes
                } else {
                    fixed
                };
                if delta >= best {
                    continue;
                }
                let delta = delta + m.loss(g, m.mean_after(g, id, cand));
                if delta < best {
                    best = delta;
                    replace = cand;
                }
            }
            // Moore neighborhood. A true exchange includes the cross term
            // and the exact group-mean change on both sides of an edge.
            for nz in z.saturating_sub(1)..=(z + 1).min(self.h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(self.w - 1) {
                    let j = nz * SIDE + nx;
                    let cand = self.ids[j];
                    if cand == id {
                        continue;
                    }
                    let same = gid(i) == gid(j);
                    if LEGACY
                        && same
                        && g.highlight.is_none()
                        && i ^ j != 65
                        && (!m.p.compatible[id as usize][self.ids[i ^ 65] as usize]
                            || !m.p.compatible[cand as usize][self.ids[j ^ 65] as usize])
                    {
                        continue;
                    }
                    if !same
                        && (!self.valid::<LEGACY>(m, i, cand) || !self.valid::<LEGACY>(m, j, id))
                    {
                        continue;
                    }
                    let other = &self.groups[gid(j)];
                    let b = m.lms[cand as usize];
                    let d = diff(b, a, g.adapt, i);
                    let s = diff(a, b, other.adapt, j);
                    let kij = add(
                        scale(
                            m.kernel[R + nz - z][R + nx - x],
                            g.visibility * other.visibility,
                        ),
                        m.low[R + nz / 2 - z / 2][R + nx / 2 - x / 2],
                    );
                    let other_grad = add(
                        scale(self.grad[pad(j)], other.visibility),
                        self.low_grad[coarse(j)],
                    );
                    let kjj = add(
                        scale(m.kernel[R][R], other.visibility * other.visibility),
                        m.low[R][R],
                    );
                    let mut delta = 2. * (dot(d, grad) + dot(s, other_grad) + bilinear(d, s, kij))
                        + bilinear(d, d, k0)
                        + bilinear(s, s, kjj);
                    delta += self.joint_spikes::<LEGACY>(
                        pad(i),
                        light(cand) - g.lab[0],
                        pad(j),
                        light(id) - other.lab[0],
                    );
                    if !same {
                        delta += m.site::<LEGACY>(g, cand) - base + m.site::<LEGACY>(other, id)
                            - m.site::<LEGACY>(other, cand)
                            - g.loss
                            - other.loss;
                        if delta >= best {
                            continue;
                        }
                        let first = m.loss(g, m.mean_after(g, id, cand));
                        if delta + first >= best {
                            continue;
                        }
                        delta += first + m.loss(other, m.mean_after(other, cand, id));
                    }
                    if delta >= best {
                        continue;
                    }
                    let z2 = self.z0 + nz;
                    let feasible = if nx == x {
                        reach[x].permits_two(y, cand, z2, id)
                    } else {
                        reach[x].permits(y, cand) && reach[nx].permits(z2, id)
                    };
                    if feasible {
                        best = delta;
                        replace = cand;
                        partner = Some((j, id, true));
                    }
                }
            }
            // Change two colors atomically. The closest legal pair to
            // 2*T - (the other pair)/2 can escape a one-flip local minimum.
            // All six pairs and both orientations are covered in 3 sweeps.
            let mask = [1, 64, 65][pass];
            let j = i ^ mask;
            if i < j {
                let b = self.ids[j];
                let lin_b = m.p.colors[b as usize].lin;
                let pair_target = std::array::from_fn(|c| {
                    (old[c] + lin_b[c]) * 0.5 + 2. * (g.target[c] - g.mean[c])
                });
                let nx = j % SIDE;
                let nz = j / SIDE;
                let z2 = self.z0 + nz;
                let other_grad = add(
                    scale(self.grad[pad(j)], g.visibility),
                    self.low_grad[coarse(j)],
                );
                let kij = add(
                    scale(
                        m.kernel[R + nz - z][R + nx - x],
                        g.visibility * g.visibility,
                    ),
                    m.low[R][R],
                );
                let t = if mask == 1 { 64 } else { 1 };
                let f = self.ids[i ^ t] as usize;
                let h = self.ids[j ^ t] as usize;
                let guided = m
                    .table
                    .completion(std::array::from_fn(|c| pair_target[c] - 2. * bias[c]));
                let direct = m.table.completion(pair_target);
                for &[u, v] in direct
                    .iter()
                    .chain(guided.iter().take(4).filter(|v| !direct.contains(v)))
                {
                    if u == 0 {
                        break;
                    }
                    if LEGACY && g.highlight.is_some() {
                        if !crate::highlights::allowed(m.p, [u, v, f as u8, h as u8]) {
                            continue;
                        }
                    } else if ![u, v].into_iter().all(|q| {
                        let ok = &m.p.compatible[q as usize];
                        ok[f] && ok[h]
                    }) {
                        continue;
                    }
                    // Both orientations share the same nonlinear term.
                    // Its lower bound is zero, so first screen against the
                    // cheap spatial terms and calculate it at most once.
                    let loss = |anchor: f32| {
                        anchor - g.loss + m.site::<LEGACY>(g, u) + m.site::<LEGACY>(g, v)
                            - base
                            - m.site::<LEGACY>(g, b)
                    };
                    let mut exact = None;
                    for (r, s) in [(u, v), (v, u)] {
                        if r == id || s == b || (r == b && s == id) {
                            continue;
                        }
                        let d = diff(m.lms[r as usize], a, g.adapt, i);
                        let e = diff(m.lms[s as usize], m.lms[b as usize], g.adapt, j);
                        let with_spatial = |start: f32| {
                            start
                                + 2. * (dot(d, grad) + dot(e, other_grad) + bilinear(d, e, kij))
                                + bilinear(d, d, k0)
                                + bilinear(e, e, k0)
                                + self.joint_spikes::<LEGACY>(
                                    pad(i),
                                    light(r) - g.lab[0],
                                    pad(j),
                                    light(s) - g.lab[0],
                                )
                        };
                        if with_spatial(loss(0.)) >= best {
                            continue;
                        }
                        let term = exact.get_or_insert_with(|| {
                            let mean = m.mean_after(g, id, u);
                            let lin_v = m.p.colors[v as usize].lin;
                            loss(m.loss(
                                g,
                                std::array::from_fn(|c| mean[c] + (lin_v[c] - lin_b[c]) * 0.25),
                            ))
                        });
                        let delta = with_spatial(*term);
                        if delta < best
                            && if nx == x {
                                reach[x].permits_two(y, r, z2, s)
                            } else {
                                reach[x].permits(y, r) && reach[nx].permits(z2, s)
                            }
                        {
                            best = delta;
                            replace = r;
                            partner = Some((j, s, false));
                        }
                        if u == v {
                            break;
                        }
                    }
                }
            }
            if replace == id {
                continue;
            }
            stats.delta += best as f64;
            if let Some((j, to, swap)) = partner {
                stats.swaps += swap as usize;
                stats.pairs += (!swap) as usize;
                let cross = gid(i) != gid(j);
                stats.cross += cross as usize;
                let nx = j % SIDE;
                let z2 = self.z0 + j / SIDE;
                if nx == x {
                    reach[x].commit_two(y, replace, z2, to)
                } else {
                    reach[x].commit(y, replace);
                    reach[nx].commit(z2, to)
                }
                self.apply(m, i, replace, cross || !swap);
                self.apply(m, j, to, cross || !swap);
            } else {
                stats.count += 1;
                reach[x].commit(y, replace);
                self.apply(m, i, replace, true);
            }
        }
    }
}

// Shift both sets of boundaries between passes. An even/odd band barrier
// separates writes by more than the kernel support. Within a band, vertical
// tiles are serialized because feasibility can propagate arbitrarily far.
fn spans(n: usize, shift: usize) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < n {
        let w = (if i == 0 && shift > 0 { shift } else { SIDE }).min(n - i);
        ranges.push((i, w));
        i += w;
    }
    ranges
}
fn energy(m: &Model, cols: &[Column]) -> f64 {
    let rows = spans(cols[0].len() - 1, 0);
    let parts: Vec<f64> = spans(cols.len(), 0)
        .into_par_iter()
        .map(|(x, w)| {
            rows.iter()
                .map(|&(z, h)| Tile::new(m, cols, x, z, w, h, &[], true).1)
                .sum()
        })
        .collect();
    parts.into_iter().sum()
}
pub fn refine(p: &Paint, img: &RgbImage, table: &Table, cols: &mut [Column]) -> Report {
    let m = Model::new(p, img, table);
    optimize(&m, cols)
}
fn optimize(m: &Model, cols: &mut [Column]) -> Report {
    let p = m.p;
    let mut report = Report::default();
    report.initial_energy = energy(m, cols);
    report.final_energy = report.initial_energy;
    for pass in 0..PASSES {
        eprintln!("cdbs pass {}/{}", pass + 1, PASSES);
        let bands = spans(cols.len(), [0, 22, 46][pass]);
        let rows = spans(cols[0].len() - 1, [0, 42, 18][pass]);
        for phase in 0..2 {
            let batches: Vec<_> = bands
                .par_iter()
                .enumerate()
                .filter(|(i, _)| (i + pass) % 2 == phase)
                .map(|(_, &(x, w))| {
                    let mut reach: Vec<_> = cols[x..x + w]
                        .iter()
                        .map(|col| {
                            let codes: Vec<_> = col[1..].iter().map(|c| c.code).collect();
                            Reach::new(&codes, p.max_y)
                        })
                        .collect();
                    let mut changes = Changes::default();
                    for j in 0..rows.len() {
                        let (z, h) = rows[if pass % 2 == 0 { j } else { rows.len() - 1 - j }];
                        let seed = (x as u32).wrapping_mul(0x456779d)
                            ^ (z as u32).wrapping_mul(0xab25191)
                            ^ pass as u32;
                        let mut tile = Tile::new(m, cols, x, z, w, h, &reach, false).0;
                        let order = blue::order(seed);
                        if p.ablate.is_some() {
                            tile.sweep::<true>(m, &mut reach, &order, pass, &mut changes);
                        } else {
                            tile.sweep::<false>(m, &mut reach, &order, pass, &mut changes);
                        }
                    }
                    let codes: Vec<_> = reach.iter().map(|r| r.codes().to_vec()).collect();
                    (x, codes, changes)
                })
                .collect();
            for (x, codes, changes) in batches {
                report.pair_recolors += changes.pairs;
                report.group_recolors += changes.groups;
                report.replacements += changes.count;
                report.swaps += changes.swaps;
                report.cross_group_swaps += changes.cross;
                report.final_energy += changes.delta;
                for (col, ids) in cols[x..].iter_mut().zip(codes) {
                    for (cell, id) in col[1..].iter_mut().zip(ids) {
                        cell.code = id
                    }
                }
            }
        }
        report.passes += 1;
        report.pass_energy.push(report.final_energy);
    }
    // Recover heights from the already feasible colors. This only assigns
    // elevations; no palette entry can be repaired or substituted here.
    cols.par_iter_mut().for_each(|col| {
        let ids: Vec<_> = col[1..].iter().map(|c| c.code).collect();
        *col = solve::heights(p, &ids);
    });
    report
}

#[cfg(test)]
mod diagnostics;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn warm_residual_roundtrip_and_checker_phase() {
        let target = [0.95, 0.32, 0.15];
        let alt = [0.78, 0.45, 0.17];
        let adapt = tangent(linear_to_oklab(target));
        let r = |i| diff(lms_y(alt), lms_y(target), adapt, i);
        let restored = linear_bias(std::array::from_fn(|c| r(0)[c] * DC[c]), adapt);
        for c in 0..3 {
            assert!((target[c] + restored[c] - alt[c]).abs() < 2e-6);
            assert_eq!(r(0)[c], r(1)[c]);
        }
        assert_eq!(r(0)[3], -r(1)[3]);
        assert_eq!(r(0)[3], -r(SIDE)[3]);
        assert_eq!(r(0)[3], r(SIDE + 1)[3]);
        assert!(r(0)[3].abs() > 0.);
    }
    #[test]
    fn scale_dependent_and_local_masking() {
        for n in [1, 2, 6, 7, 13, 64, 201] {
            for x in 0..n {
                let direct = (0..n)
                    .map(|j: u32| (R as u32 + 1).saturating_sub(j.abs_diff(x)))
                    .sum::<u32>() as f32
                    / (SCALE * SCALE);
                assert!((support(x, n) - direct).abs() < 1e-6);
            }
        }
        let (close, near_carrier) = reconstruction(&[1.]);
        let (far, far_carrier) = reconstruction(&[10.]);
        let (both, _) = reconstruction(&[1., 10.]);
        assert!(near_carrier > far_carrier);
        for c in 0..3 {
            assert!(close[R][R][c] > far[R][R][c]);
            for z in 0..D {
                for x in 0..D {
                    assert!((both[z][x][c] - 0.5 * (close[z][x][c] + far[z][x][c])).abs() < 1e-6);
                }
            }
        }
    }
    #[test]
    fn incremental_search_matches_full_energy_and_replay() {
        let p = Paint::new(&crate::Config {
            height: 10,
            ..Default::default()
        })
        .unwrap();
        let table = Table::build(&p, "cpu").unwrap();
        let img = crate::fixture(71, 49);
        let mut cols = solve::solve(&p, &img, Some(&table));
        let report = refine(&p, &img, &table, &mut cols);
        let model = Model::new(&p, &img, &table);
        let fresh = energy(&model, &cols);
        let (tile, _) = Tile::new(&model, &cols, 0, 0, SIDE, SIDE, &[], true);
        let mut masks = tile.groups.iter().map(|g| g.visibility);
        assert!(masks.clone().any(|v| v < 0.5) && masks.any(|v| v > 0.9));
        assert!(
            (fresh - report.final_energy).abs() < fresh.max(1.) * 1e-4,
            "{report:?} vs {fresh}"
        );
        assert!(report.final_energy < report.initial_energy && report.group_recolors > 0);
        assert!(report.pass_energy.windows(2).all(|e| e[1] <= e[0]));
        assert!(
            report.replacements > 0 && report.cross_group_swaps > 0 && report.pair_recolors > 0
        );
        crate::audit::check(&p, &img, &cols, 2).unwrap();
        for pair in cols.chunks_exact(2) {
            for z in (1..pair[0].len()).step_by(2) {
                let ids = [
                    pair[0][z].code,
                    pair[1][z].code,
                    pair[0][z + 1].code,
                    pair[1][z + 1].code,
                ];
                for (i, &a) in ids.iter().enumerate() {
                    for (j, &b) in ids.iter().enumerate() {
                        assert!(p.diagonal[a as usize][b as usize]);
                        assert!((i ^ j) == 3 || p.compatible[a as usize][b as usize]);
                        let dl = (p.colors[a as usize].lab[0] - p.colors[b as usize].lab[0]).abs();
                        assert!(dl <= 0.35);
                        assert!(
                            oklab_dist2(p.colors[a as usize].lab, p.colors[b as usize].lab)
                                <= 0.45f32.powi(2)
                        );
                    }
                }
            }
        }
    }
}
