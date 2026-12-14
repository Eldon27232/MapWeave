use crate::Config;
use arachne_core::{
    color::*,
    data::BlockData,
    palette::{Palette, Tone},
};

pub const MATERIALS: &str = include_str!("../materials.txt");
pub const WATER: u8 = 12;
pub const fn wet(code: u8) -> bool {
    code >> 2 == WATER
}
pub const fn depth(code: u8) -> u16 {
    if wet(code) {
        [10, 5, 1, 0][(code & 3) as usize]
    } else {
        1
    }
}
#[derive(Clone, Copy, Default)]
pub struct Color {
    pub rgb: [u8; 3],
    pub lin: LinRgb,
    pub lab: OkLab,
    pub penalty: f32,
}
pub struct Paint {
    pub colors: [Color; 256],
    pub codes: Vec<u8>,
    pub states: Vec<String>,
    pub material: [u8; 64],
    pub reference: u8,
    pub max_y: u16,
    pub noise: f32,
    pub adaptive: bool,
    pub ablate: Option<u8>,
    pub views: Vec<f32>,
    pub accuracy: f32,
    pub compatible: Vec<[bool; 256]>,
    pub diagonal: Vec<[bool; 256]>,
    pub light_span: f32,
    pub lin: [f32; 256],
}
impl Paint {
    pub fn target(&self, rgb: [u8; 3]) -> OkLab {
        linear_to_oklab(rgb.map(|x| self.lin[x as usize]))
    }
    pub fn new(cfg: &Config) -> Result<Self, String> {
        let data = BlockData::from_json(include_str!("../vendor/arachne/data/blocks-26.2.json"))
            .map_err(|e| e.to_string())?;
        if data.data_version_for(Some("26.1.2")) != 4790 {
            return Err("Missing Java 26.1.2 data".into());
        }
        let mut best = [None; 64];
        let mut names = Vec::new();
        for row in MATERIALS.lines() {
            let (id, state) = row.split_once(' ').unwrap();
            let id: usize = id.parse().unwrap();
            let name = state.split('[').next().unwrap();
            names.push(name);
            if (!cfg.allow.is_empty() && !cfg.allow.iter().any(|s| s == name))
                || cfg.exclude.iter().any(|s| s == name)
            {
                continue;
            }
            let cost = cfg.costs.get(name).copied().unwrap_or(1.);
            if best[id].is_none_or(|(_, c)| cost < c) {
                best[id] = Some((state, cost));
            }
        }
        for name in cfg.allow.iter().chain(&cfg.exclude).chain(cfg.costs.keys()) {
            if !names.contains(&name.as_str()) {
                return Err(format!("材料不在安全清单中 {name}，请查看 materials.txt"));
            }
        }
        let mut states = vec!["minecraft:air".into()];
        let mut material = [0; 64];
        let mut ids = Vec::new();
        let mut unit = [0.; 64];
        for (i, item) in best.iter().enumerate() {
            if let Some((state, cost)) = item {
                material[i] = states.len() as u8;
                states.push(format!("minecraft:{state}"));
                ids.push(i as u8);
                unit[i] = *cost;
            }
        }
        let reference = ids
            .iter()
            .copied()
            .min_by(|&a, &b| {
                unit[a as usize]
                    .total_cmp(&unit[b as usize])
                    .then_with(|| (a != 11).cmp(&(b != 11)))
            })
            .ok_or("材料清单为空")?;
        let min = unit[reference as usize];
        let reference = reference * 4 + 2;
        let mut colors = [Color::default(); 256];
        let mut codes = Vec::new();
        for e in Palette::build(&data, &ids, &[Tone::Dark, Tone::Normal, Tone::Light]).entries {
            let code = e.color_id * 4 + e.tone.mapdat_offset();
            if depth(code) > cfg.height || (!wet(code) && cfg.height == 1 && code & 3 != 1) {
                continue;
            }
            let units = unit[e.color_id as usize] * depth(code) as f32;
            colors[code as usize] = Color {
                rgb: e.srgb,
                lin: e.linear,
                lab: e.oklab,
                penalty: (units - min) * cfg.cost_weight * 0.0001,
            };
            codes.push(code);
        }
        // Physical lightness and perceptual gamut bounds apply even at
        // maximum accuracy. A singleton is always admissible.
        let mut compatible = vec![[false; 256]; 256];
        let mut diagonal = vec![[false; 256]; 256];
        let light_span = 0.08 + 0.12 * cfg.accuracy;
        // Only the spatial optimizer checks *edges* of a candidate against
        // both the footprint and its neighbors. Allow it a diagonal
        // shoulder, with an absolute ceiling for all six pairs.
        let high = cfg.quality == "high";
        // In reconstruction mode the old edge and diagonal tests only
        // survive as a last-resort guard against extreme flashes. E.g.
        // three whites + vanilla orange must be considered, black + white
        // must not. No per-edge cost is added to the reconstruction loss.
        let adaptive = high && cfg.ablate.is_none();
        let max_span = if adaptive {
            0.35
        } else if high {
            (light_span * std::f32::consts::SQRT_2).min(0.20)
        } else {
            light_span
        };
        let max_color = if adaptive {
            0.45
        } else {
            0.16 + if high { 0.26 } else { 0.20 } * cfg.accuracy
        };
        for &a in &codes {
            for &b in &codes {
                let u = colors[a as usize].lab;
                let v = colors[b as usize].lab;
                let hue = oklab_dist2(u, v) <= max_color.powi(2);
                let dist = (u[0] - v[0]).abs();
                compatible[a as usize][b as usize] =
                    dist <= (if adaptive { max_span } else { light_span }) && hue;
                diagonal[a as usize][b as usize] = dist <= max_span && hue;
            }
        }
        Ok(Self {
            colors,
            codes,
            states,
            material,
            reference,
            // A palette with water requires room to count below the lowest
            // source. MapItem stops scanning fluid near the world's minimum Y.
            max_y: cfg.height.min(if material[12] != 0 { 382 } else { 384 }) - 1,
            adaptive,
            noise: if adaptive {
                0.
            } else {
                0.008 + 0.12 * (1. - cfg.accuracy).powi(2)
            },
            ablate: cfg.ablate,
            views: if cfg.distances.is_empty() {
                vec![1., 4., 10.]
            } else {
                cfg.distances.clone()
            },
            compatible,
            diagonal,
            light_span,
            accuracy: cfg.accuracy,
            lin: std::array::from_fn(|v| srgb_channel_to_linear(v as u8)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_26_1_2_registry() {
        let p = Paint::new(&Config::default()).unwrap();
        assert_eq!(p.codes.len(), 183);
        for row in include_str!("vanilla.tsv").lines() {
            let mut fields = row.split_whitespace();
            let base = fields.next().unwrap().parse::<usize>().unwrap();
            for (tone, hex) in (0..3).rev().zip(fields) {
                let [r, g, b] = p.colors[base * 4 + tone].rgb;
                assert_eq!(format!("{r:02x}{g:02x}{b:02x}"), hex);
            }
        }
    }
    #[test]
    fn costs_and_whitelist() {
        let mut c = Config::default();
        c.allow = vec!["white_concrete".into(), "white_wool".into()];
        c.costs.insert("white_concrete".into(), 0.5);
        let p = Paint::new(&c).unwrap();
        assert_eq!(p.states[1], "minecraft:white_concrete");
        assert_eq!(p.codes.len(), 3);
    }
}
