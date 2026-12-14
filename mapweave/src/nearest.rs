//! The same additive-penalty nearest-8 query as pairs.comp.
//! Point indices ascend, so equal distances always retain the earlier pair.
use rayon::prelude::*;

struct Hits {
    scores: [f32; 8],
    ids: [u32; 8],
}
impl Hits {
    fn empty() -> Self {
        Self {
            scores: [f32::INFINITY; 8],
            ids: [u32::MAX; 8],
        }
    }
    #[inline(always)]
    fn add(&mut self, i: u32, d: f32) {
        if d >= self.scores[7] {
            return;
        }
        let mut n = 7;
        while n > 0 && d < self.scores[n - 1] {
            self.scores[n] = self.scores[n - 1];
            self.ids[n] = self.ids[n - 1];
            n -= 1;
        }
        self.scores[n] = d;
        self.ids[n] = i;
    }
}
fn scalar(points: &[[f32; 4]], q: [f32; 4]) -> [u32; 8] {
    let mut hits = Hits::empty();
    for (i, p) in points.iter().enumerate() {
        let x = p[0] - q[0];
        let y = p[1] - q[1];
        let z = p[2] - q[2];
        hits.add(i as u32, x * x + y * y + z * z + p[3]);
    }
    hits.ids
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn vector(groups: &[[[f32; 8]; 4]], q: [f32; 4]) -> [u32; 8] {
    use std::arch::x86_64::*;
    let mut hits = Hits::empty();
    let [x, y, z, _] = q.map(|v| _mm256_set1_ps(v));
    for (i, g) in groups.iter().enumerate() {
        // All loads/stores have exactly eight f32 elements. No alignment required.
        let [a, b, c, p] = g.each_ref().map(|v| unsafe { _mm256_loadu_ps(v.as_ptr()) });
        let sq = |a, b| {
            let d = _mm256_sub_ps(a, b);
            _mm256_mul_ps(d, d)
        };
        let d = _mm256_add_ps(
            _mm256_add_ps(_mm256_add_ps(sq(a, x), sq(b, y)), sq(c, z)),
            p,
        );
        let mut mask = _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_LT_OQ>(
            d,
            _mm256_set1_ps(hits.scores[7]),
        )) as u32;
        if mask != 0 {
            let mut ds = [0.; 8];
            unsafe {
                _mm256_storeu_ps(ds.as_mut_ptr(), d);
            }
            while mask != 0 {
                let lane = mask.trailing_zeros();
                hits.add(i as u32 * 8 + lane, ds[lane as usize]);
                mask &= mask - 1;
            }
        }
    }
    hits.ids
}

pub fn cpu(points: &[[f32; 4]], queries: &[[f32; 4]]) -> Vec<[u32; 8]> {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        eprintln!("CPU AVX2 / {} threads", rayon::current_num_threads());
        let groups: Vec<_> = points
            .chunks(8)
            .map(|chunk| {
                std::array::from_fn(|c| {
                    std::array::from_fn(|i| chunk.get(i).map_or(f32::INFINITY, |p| p[c]))
                })
            })
            .collect();
        return queries
            .par_iter()
            .map(|&q| unsafe { vector(&groups, q) })
            .collect();
    }
    eprintln!("CPU scalar / {} threads", rayon::current_num_threads());
    queries.par_iter().map(|&q| scalar(points, q)).collect()
}

#[test]
fn vector_matches_scalar() {
    for n in [1, 7, 8, 19, 122] {
        let points: Vec<_> = (0..n).map(|i| [(i % 17) as f32, 0.4, 0.1, 0.2]).collect();
        let q = [[7., 0.6, 0.3, 0.]; 2];
        assert_eq!(cpu(&points, &q), vec![scalar(&points, q[0]); 2]);
    }
}
