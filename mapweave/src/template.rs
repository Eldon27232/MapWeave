//! MW template v1. Stream one fixed-size record per level-0 map from the
//! same audited, full-resolution columns that feed the Litematic writer.
use crate::{
    export::DATA_VERSION,
    palette::{depth, wet},
    solve::{Cell, Column},
};
use image::DynamicImage;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::Path;

const FILE: &str = "full.mwtemplate";
const VERSION: u16 = 1;
pub const SIDE: usize = 128;
pub const OFFSET: [usize; 3] = [0, 0, 1]; // north reference row at Z=0
const PIXELS: usize = SIDE * SIDE;

#[derive(Default)]
struct Tile {
    blocks: usize,
    wet_leaves: usize,
    min_y: u16,
    max_y: u16,
}

impl Tile {
    fn add(&mut self, cell: Cell, reference: bool) {
        let count = if reference { 1 } else { depth(cell.code) };
        self.blocks += count as usize;
        if wet(cell.code) {
            self.wet_leaves += count as usize;
        }
        self.min_y = self.min_y.min(cell.y + 1 - count);
        self.max_y = self.max_y.max(cell.y);
    }
}

pub struct Artwork {
    id: [u8; 16],
    pub input: crate::framing::SourceInfo,
    name: String,
    original: (u32, u32),
    coverage: Option<Vec<u8>>,
}

impl Artwork {
    pub fn new(name: String, original: (u32, u32)) -> Result<Self, String> {
        let mut id = [0; 16];
        getrandom::fill(&mut id).map_err(|e| format!("无法生成画作 ID   {e}"))?;
        Ok(Self {
            id,
            input: crate::framing::SourceInfo::srgb(original.0, original.1),
            name,
            original,
            coverage: None,
        })
    }

    pub(crate) fn set_coverage(&mut self, mask: Vec<u8>) {
        debug_assert_eq!(
            mask.len(),
            (self.original.0 as usize * self.original.1 as usize).div_ceil(8)
        );
        self.coverage = Some(mask);
    }

    // Capture coverage before white compositing or conversion to 8-bit RGB.
    // In both LA and RGBA the last channel is alpha, including 16-bit PNGs.
    pub fn capture_alpha(&mut self, src: &DynamicImage) {
        let format = src.color();
        let stride = format.bytes_per_pixel() as usize;
        let alpha = stride - stride / format.channel_count() as usize;
        let pixels = src.as_bytes().chunks_exact(stride);
        let mut mask = vec![0u8; pixels.len().div_ceil(8)];
        for (i, px) in pixels.enumerate() {
            if px[alpha..].iter().any(|&b| b != 0) {
                mask[i / 8] |= 1 << (i % 8);
            }
        }
        self.coverage = Some(mask);
    }

    pub fn report(&self, n: usize) -> Value {
        json!({
            "file": FILE, "format_version": VERSION, "name": self.name,
            "artwork_id": format!("{:032x}", u128::from_be_bytes(self.id)),
            "spec": format!("MW{}", n * n), "scale": n
        })
    }

    pub fn write(&self, out: &Path, cols: &[Column], n: usize) -> Result<(), String> {
        let path = out.join(FILE);
        let file = File::create_new(&path).map_err(|e| format!("{}  {e}", path.display()))?;
        let tiles =
            File::create_new(out.join("tiles.csv")).map_err(|e| format!("tiles.csv: {e}"))?;
        self.encode(BufWriter::new(file), BufWriter::new(tiles), cols, n)
            .map_err(|e| {
                let _ = fs::remove_file(&path);
                format!("写入识别模板失败 {}  {e}", path.display())
            })
    }

    fn encode(
        &self,
        mut dst: impl Write,
        mut tiles: impl Write,
        cols: &[Column],
        n: usize,
    ) -> io::Result<()> {
        writeln!(
            tiles,
            "row,column,x,z,width,height,valid_pixels,blocks,wet_leaves,min_y,max_y"
        )?;
        let (sw, sh) = self.original;
        let (width, height) = (sw as usize * n, sh as usize * n);
        let (nx, nz) = (width.div_ceil(SIDE), height.div_ceil(SIDE));
        dst.write_all(b"MWTMPL\0\0")?;
        for v in [VERSION, SIDE as u16, n as u16, (n * n) as u16] {
            dst.write_all(&v.to_le_bytes())?;
        }
        dst.write_all(&self.id)?;
        for v in [sw, sh, width as u32, height as u32, nx as u32, nz as u32] {
            dst.write_all(&v.to_le_bytes())?;
        }
        for v in OFFSET {
            dst.write_all(&(v as u32).to_le_bytes())?;
        }
        dst.write_all(&DATA_VERSION.to_le_bytes())?;
        dst.write_all(&(self.name.len() as u32).to_le_bytes())?;
        dst.write_all(self.name.as_bytes())?;

        for row in 0..nz {
            let z0 = row * SIDE;
            for col in 0..nx {
                let x0 = col * SIDE;
                for v in [row + 1, col + 1, OFFSET[0] + x0, OFFSET[2] + z0] {
                    dst.write_all(&(v as u32).to_le_bytes())?;
                }
                let mut colors = [0u8; PIXELS];
                let mut valid = [0u8; PIXELS / 8];
                let mut stats = Tile {
                    min_y: u16::MAX,
                    ..Tile::default()
                };
                for x in x0..width.min(x0 + SIDE) {
                    let column = &cols[x];
                    // Charge the single north reference row exactly once,
                    // without pretending it is an extra display pixel.
                    if row == 0 {
                        stats.add(column[0], true);
                    }
                    for z in z0..height.min(z0 + SIDE) {
                        let i = (z - z0) * SIDE + (x - x0);
                        // audit::check verified both the placed material and the
                        // terrain/water shade, including across tile boundaries.
                        let cell = column[OFFSET[2] + z];
                        colors[i] = cell.code;
                        stats.add(cell, false);
                        if self.coverage.as_ref().is_none_or(|bits| {
                            let src = (z / n) * sw as usize + x / n;
                            bits[src / 8] & (1 << (src % 8)) != 0
                        }) {
                            valid[i / 8] |= 1 << (i % 8);
                        }
                    }
                }
                dst.write_all(&colors)?;
                dst.write_all(&valid)?;
                let active: u32 = valid.iter().map(|b| b.count_ones()).sum();
                writeln!(
                    tiles,
                    "{},{},{},{},{},{},{},{},{},{},{}",
                    row + 1,
                    col + 1,
                    x0 + OFFSET[0],
                    z0 + OFFSET[2],
                    SIDE.min(width - x0),
                    SIDE.min(height - z0),
                    active,
                    stats.blocks,
                    stats.wet_leaves,
                    stats.min_y,
                    stats.max_y
                )?;
            }
        }
        tiles.flush()?;
        dst.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solve::Cell;
    use image::{ImageBuffer, LumaA};

    #[test]
    fn physical_grid_and_alpha_are_independent_of_color() {
        // The same gray can be opaque, almost transparent or absent. Position
        // 42 straddles the first map boundary at a 3x physical scale.
        let img = DynamicImage::ImageLumaA16(ImageBuffer::from_fn(131, 129, |x, y| {
            let a = match (x, y) {
                (0, 0) | (42, 42) | (64, 64) => 0,
                (130, 128) => 1,
                _ => u16::MAX,
            };
            LumaA([32000, a])
        }));
        let mut art = Artwork::new("灰色".into(), (131, 129)).unwrap();
        art.capture_alpha(&img);
        for n in [1, 2, 3] {
            let (w, h) = (131 * n, 129 * n);
            let code = |x: usize, z: usize| {
                let id = (4 + (7 * x + z) % 240) as u8;
                if id == 51 { 50 } else { id }
            };
            let cols: Vec<Column> = (0..w)
                .map(|x| {
                    std::iter::once(Cell::default())
                        .chain((0..h).map(|z| Cell {
                            y: 9,
                            code: code(x, z),
                        }))
                        .collect()
                })
                .collect();
            let mut raw = Vec::new();
            let mut table = Vec::new();
            art.encode(&mut raw, &mut table, &cols, n).unwrap();
            let table = String::from_utf8(table).unwrap();
            let rows: Vec<Vec<usize>> = table
                .lines()
                .skip(1)
                .map(|line| {
                    line.split(',')
                        .map(|field| field.parse().unwrap())
                        .collect()
                })
                .collect();
            assert_eq!(rows.iter().map(|r| r[6]).sum::<usize>(), w * h - 3 * n * n);
            assert_eq!(
                rows.iter().map(|r| r[7]).sum::<usize>(),
                w + cols
                    .iter()
                    .flat_map(|col| &col[1..])
                    .map(|cell| depth(cell.code) as usize)
                    .sum::<usize>()
            );
            assert_eq!(
                rows.iter().map(|r| r[8]).sum::<usize>(),
                cols.iter()
                    .flat_map(|col| &col[1..])
                    .filter(|cell| wet(cell.code))
                    .map(|cell| depth(cell.code) as usize)
                    .sum::<usize>()
            );
            assert_eq!(&raw[..8], b"MWTMPL\0\0");
            assert_eq!(&raw[16..32], &art.id);
            let word = |i: usize| u32::from_le_bytes(raw[i..i + 4].try_into().unwrap()) as usize;
            let (nx, nz) = (w.div_ceil(128), h.div_ceil(128));
            assert_eq!([word(48), word(52)], [nx, nz]);
            let start = 76 + word(72);
            assert_eq!(&raw[76..start], "灰色".as_bytes());
            assert_eq!(raw.len(), start + nx * nz * 18448);
            for (k, rec) in raw[start..].chunks_exact(18448).enumerate() {
                let (x0, z0) = (128 * (k % nx), 128 * (k / nx));
                assert_eq!(
                    &rows[k][..6],
                    &[
                        1 + k / nx,
                        1 + k % nx,
                        x0,
                        z0 + 1,
                        SIDE.min(w - x0),
                        SIDE.min(h - z0)
                    ]
                );
                let off = start + k * 18448;
                assert_eq!(
                    [word(off), word(off + 4), word(off + 8), word(off + 12)],
                    [1 + k / nx, 1 + k % nx, x0, z0 + 1]
                );
                for i in 0..16384 {
                    let (x, z) = (x0 + i % 128, z0 + i / 128);
                    let inside = x < w && z < h;
                    let valid = inside && !matches!((x / n, z / n), (0, 0) | (42, 42) | (64, 64));
                    assert_eq!(rec[16 + i], if inside { code(x, z) } else { 0 });
                    assert_eq!((rec[16400 + i / 8] >> (i % 8)) & 1, valid as u8);
                }
            }
        }
    }
}
