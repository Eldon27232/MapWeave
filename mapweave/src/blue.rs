//! Christoph Peters' void-and-cluster rank maps. See vendor/blue-noise.
//! Keep the seed constant across a field. It selects a realization, not a
//! per-pixel random decision. Rank thresholds address whole palette colors.
const DATA: &[u8; 557056] = include_bytes!("../vendor/blue-noise/ranks.bin");
const SMALL: usize = 64 * 64;
#[cfg(test)]
const LARGE: usize = 256 * 256;

#[inline(always)]
fn mix(mut x: u32) -> u32 {
    // Permutation of 32-bit words. Used for tile selection and tie breaks only.
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

#[inline(always)]
fn sample<const N: usize>(start: usize, x: usize, z: usize, h: u32) -> usize {
    // Select an independent texture, a symmetry of the square, then a
    // translation on the texture torus. Each transform preserves every rank.
    let (x, z) = if h & 4 == 0 { (x, z) } else { (z, x) };
    let x = if h & 8 == 0 { x } else { !x };
    let z = if h & 16 == 0 { z } else { !z };
    let u = x.wrapping_add((h >> 8) as usize) & (N - 1);
    let v = z.wrapping_add((h >> 16) as usize) & (N - 1);
    let i = 2 * (start + (h as usize & 3) * N * N + v * N + u);
    let r = u16::from_le_bytes([DATA[i], DATA[i + 1]]) as usize;
    if h & 32 == 0 { r } else { N * N - 1 - r }
}

/// Uniform 32-bit threshold. The upper half is a 16-bit blue-noise rank.
/// Stagger the 256-column patches between rows to avoid aligned tile corners.
#[inline]
pub fn rank(x: usize, z: usize, seed: u32) -> u32 {
    let z = (z as u32).wrapping_add((seed >> 8) & 255);
    let row = mix((z >> 8).wrapping_mul(0x9e37_79b9) ^ seed ^ 0x2ca1_159d);
    let x = (x as u32).wrapping_add(row & 255);
    let h = mix(row ^ (x >> 8).wrapping_mul(0x85eb_ca6b));
    let r = sample::<256>(4 * SMALL, x as usize, z as usize, h) as u32;
    (r << 16) | (mix(h ^ r) & 0xffff)
}

/// Ordered 64×64 row-major offsets for a search pass. Inverting the rank
/// field is linear-time and gives every cell one visit, with no sorting.
pub fn order(seed: u32) -> Vec<usize> {
    let h = mix(seed);
    let mut indices = vec![0; SMALL];
    for pos in 0..SMALL {
        indices[sample::<64>(0, pos % 64, pos / 64, h)] = pos;
    }
    indices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_permutations_and_scan_coverage() {
        for k in 0..4 {
            let mut seen = vec![false; LARGE];
            for p in 0..LARGE {
                let r = sample::<256>(4 * SMALL, p % 256, p / 256, k);
                assert!(!seen[r]);
                seen[r] = true;
            }
            let mut scan = order(k);
            scan.sort_unstable();
            assert!(scan.into_iter().eq(0..SMALL));
        }
        assert_ne!(order(1), order(3));
    }

    #[test]
    fn suppresses_low_frequencies_without_a_repeating_screen() {
        // The standard deviation of an 8×8 white-noise average is ~0.036.
        // Check the lower blue-noise value including seams between patches.
        let mut energy = 0.;
        let mut repeats = 0;
        for z in (0..512).step_by(8) {
            for x in (0..512).step_by(8) {
                let mut s = 0.;
                for j in z..z + 8 {
                    for i in x..x + 8 {
                        let r = rank(i, j, 321);
                        s += r as f64 / 4294967296. - 0.5;
                        repeats += usize::from((r >> 16) == (rank(i + 256, j, 321) >> 16));
                    }
                }
                energy += (s / 64.).powi(2);
            }
        }
        assert!((energy / 4096.).sqrt() < 0.02);
        assert!(repeats < 128);
    }
}
