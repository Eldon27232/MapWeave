//! Stream disjoint 3D Litematica regions in one common coordinate frame.
#[path = "export/partition.rs"]
mod partition;
use arachne_core::litematic::bits_for;
use arachne_core::nbt::{Tag, write_root};
use flate2::{Compression, write::GzEncoder};
use partition::{Bounds, Planner, Prices, Profile};
use rayon::prelude::*;
use std::collections::{BTreeMap, btree_map::Entry};
use std::fs::{File, create_dir_all};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

// A streaming memory bound, independent of the regions written to NBT.
const TILE: usize = 256;
const REFERENCE: usize = 128;
const FILE_X: usize = 1920;
const FILE_Z: usize = 1080;
pub(crate) const DATA_VERSION: i32 = 4790;
type Pos = [usize; 3];

fn vec3([x, y, z]: Pos) -> Tag {
    Tag::compound(vec![
        ("x", Tag::Int(x as i32)),
        ("y", Tag::Int(y as i32)),
        ("z", Tag::Int(z as i32)),
    ])
}

fn block_state(state: &str) -> io::Result<(String, Tag)> {
    let (name, props) = state.split_once('[').unwrap_or((state, ""));
    let id = name.strip_prefix("minecraft:").unwrap_or(name);
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(io::Error::other(format!(
            "Invalid Minecraft block: {state}"
        )));
    }
    let mut fields = vec![("Name", Tag::String(format!("minecraft:{id}")))];
    if !props.is_empty() {
        let mut pairs = Vec::new();
        for pair in props.trim_end_matches(']').split(',') {
            let (k, v) = pair
                .split_once('=')
                .ok_or_else(|| io::Error::other(state.to_owned()))?;
            pairs.push((k.to_owned(), Tag::String(v.to_owned())));
        }
        fields.push(("Properties", Tag::Compound(pairs)));
    }
    Ok((id.to_owned(), Tag::compound(fields)))
}

#[derive(Clone, Copy)]
struct Block {
    xyz: [u16; 3],
    id: u8,
}

struct Material {
    name: String,
    points: Vec<Block>,
    count: u64,
    // Keyed by global (Z,X) window start, in scan order.
    writers: BTreeMap<(usize, usize), Schematic>,
    slices: Vec<Slice>,
}

struct Slice {
    name: String,
    lo: Pos,
    size: Pos,
    count: u64,
}

struct Schematic {
    stream: GzEncoder<BufWriter<File>>,
    name: String,
    lo: Pos,
    end: Pos,
    regions: i32,
    blocks: u64,
    volume: u64,
}

impl Schematic {
    fn new(dir: &Path, name: &str) -> io::Result<Self> {
        let file = File::create_new(dir.join(format!("{name}.litematic")))?;
        let mut stream = GzEncoder::new(BufWriter::new(file), Compression::fast());
        let header = write_root(
            "",
            &Tag::compound(vec![
                ("MinecraftDataVersion", Tag::Int(DATA_VERSION)),
                ("Version", Tag::Int(7)),
                ("SubVersion", Tag::Int(1)),
                ("Regions", Tag::Compound(vec![])),
            ]),
        );
        // Defer both TAG_End bytes. Metadata can then follow the regions,
        // so streaming a gzip file never requires seeking or a counting pass.
        stream.write_all(&header[..header.len() - 2])?;
        Ok(Self {
            stream,
            name: name.to_owned(),
            lo: [usize::MAX; 3],
            end: [0; 3],
            regions: 0,
            blocks: 0,
            volume: 0,
        })
    }

    fn tile(
        &mut self,
        base: Pos,
        blocks: &mut [Block],
        tags: &[Tag],
        planner: &mut Planner,
        prices: Prices,
    ) -> io::Result<()> {
        for leaf in planner.plan(blocks, prices) {
            self.region(base, leaf.bounds, &blocks[leaf.start..leaf.end], tags)?;
        }
        Ok(())
    }

    fn region(
        &mut self,
        base: Pos,
        bounds: Bounds,
        blocks: &[Block],
        tags: &[Tag],
    ) -> io::Result<()> {
        let mut palette = vec![Tag::compound(vec![(
            "Name",
            Tag::String("minecraft:air".into()),
        )])];
        let mut ids = [0u8; 256];
        for p in blocks {
            let idx = p.id as usize;
            if ids[idx] == 0 {
                ids[idx] = palette.len() as u8;
                palette.push(tags[idx - 1].clone());
            }
        }
        self.blocks += blocks.len() as u64;
        let min = bounds.lo.map(usize::from);
        let position: Pos = std::array::from_fn(|i| base[i] + min[i]);
        let size = bounds.size();
        for i in 0..3 {
            self.lo[i] = self.lo[i].min(position[i]);
            self.end[i] = self.end[i].max(position[i] + size[i]);
        }
        let volume = size.iter().product::<usize>();
        self.volume += volume as u64;

        // Arachne/Litematica bit layout, scattering just the non-air entries.
        // Unlike pack(&[u32]), this needs no dense intermediate for every split.
        let bits = bits_for(palette.len()) as usize;
        let mut words = vec![0i64; (volume * bits).div_ceil(64)];
        for &Block { xyz: [x, y, z], id } in blocks {
            let value = ids[id as usize] as u64;
            let row = (y as usize - min[1]) * size[2] + (z as usize - min[2]);
            let bit = (row * size[0] + x as usize - min[0]) * bits;
            let shift = bit % 64;
            words[bit / 64] |= (value << shift) as i64;
            if shift + bits > 64 {
                words[bit / 64 + 1] |= (value >> (64 - shift)) as i64;
            }
        }
        let tag = Tag::compound(vec![
            ("Position", vec3(position)),
            ("Size", vec3(size)),
            ("BlockStatePalette", Tag::list_of(10, palette)),
            ("BlockStates", Tag::LongArray(words)),
            ("TileEntities", Tag::list_of(10, vec![])),
            ("Entities", Tag::list_of(10, vec![])),
            ("PendingBlockTicks", Tag::list_of(10, vec![])),
            ("PendingFluidTicks", Tag::list_of(10, vec![])),
        ]);
        self.regions += 1;
        self.stream
            .write_all(&write_root(&format!("r{}", self.regions), &tag))
    }

    fn finish(mut self) -> io::Result<Slice> {
        // EnclosingSize is a span. Position is relative to the common
        // placement origin. No air markers or local rebase are necessary.
        if self.blocks == 0 {
            return Err(io::Error::other("Empty schematic"));
        }
        let size: Pos = std::array::from_fn(|d| self.end[d] - self.lo[d]);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        // 26.1.2 reads 32-bit fields. Store an exact long for oversized files
        // rather than wrapping to a negative value in readers that support it.
        let count = |n: u64| {
            i32::try_from(n)
                .map(Tag::Int)
                .unwrap_or(Tag::Long(n as i64))
        };
        let metadata = Tag::compound(vec![
            ("Name", Tag::String(self.name.clone())),
            ("Author", Tag::String("MapWeave".into())),
            ("Description", Tag::String("Java 26.1.2".into())),
            ("RegionCount", Tag::Int(self.regions)),
            ("TotalVolume", count(self.volume)),
            ("TotalBlocks", count(self.blocks)),
            ("TimeCreated", Tag::Long(time)),
            ("TimeModified", Tag::Long(time)),
            ("EnclosingSize", vec3(size)),
        ]);
        self.stream.write_all(&[0])?;
        self.stream.write_all(&write_root("Metadata", &metadata))?;
        self.stream.write_all(&[0])?;
        self.stream.finish()?.flush()?;
        Ok(Slice {
            name: self.name,
            lo: self.lo,
            size,
            count: self.blocks,
        })
    }
}

pub fn export<F: Fn(usize, usize, &mut Vec<(u16, u8)>)>(
    out: &Path,
    size: Pos,
    states: &[String],
    split: bool,
    column: F,
) -> Result<(), String> {
    write_files(out, size, states, split, column).map_err(|e| format!("{}: {e}", out.display()))
}

// A material's tight XZ footprint defines its file grid, not its
// coordinate system. Even a small patch spanning a map grid line stays
// in one file. There are no new reference rows in the file writer.
#[derive(Clone, Copy, Default)]
struct Layout {
    first: Option<(usize, usize)>,
    last: (usize, usize),
    profile: Profile,
}
impl Layout {
    fn observe(&mut self, ox: usize, oz: usize, b: Bounds) {
        if b.empty() {
            return;
        }
        self.profile.observe(b);
        let x = ox + usize::from(b.lo[0]);
        let z = oz + usize::from(b.lo[2]);
        let (a, c) = self.first.get_or_insert((x, z));
        *a = (*a).min(x);
        *c = (*c).min(z);
        self.last.0 = self.last.0.max(ox + usize::from(b.hi[0]));
        self.last.1 = self.last.1.max(oz + usize::from(b.hi[2]));
    }
    fn windows(self) -> u64 {
        let (x, z) = self.first.unwrap();
        ((self.last.0 - x) / FILE_X + 1) as u64 * ((self.last.1 - z) / FILE_Z + 1) as u64
    }
    fn key(self, x: usize, z: usize) -> (usize, usize) {
        let (a, b) = self.first.unwrap();
        (b + (z - b) / FILE_Z * FILE_Z, a + (x - a) / FILE_X * FILE_X)
    }
}
impl Material {
    fn flush_tile(
        &mut self,
        dir: &Path,
        layout: Layout,
        base: Pos,
        tags: &[Tag],
        planner: &mut Planner,
    ) -> io::Result<()> {
        if self.points.is_empty() {
            return Ok(());
        }
        let windows = layout.windows();
        let key = |p: &Block| layout.key(base[0] + p.xyz[0] as usize, base[2] + p.xyz[2] as usize);
        // A streaming tile can straddle up to four material windows.
        // No writer is created until its first real block is encountered.
        if windows > 1 {
            self.points.sort_unstable_by_key(key);
        }
        for group in self.points.chunk_by_mut(|a, b| key(a) == key(b)) {
            let (z, x) = key(&group[0]);
            let writer = match self.writers.entry((z, x)) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(e) => {
                    let name = if windows == 1 {
                        self.name.clone()
                    } else {
                        format!("{}__x{x}_z{z}", self.name)
                    };
                    e.insert(Schematic::new(dir, &name)?)
                }
            };
            writer.tile(base, group, tags, planner, layout.profile.prices(windows))?;
        }
        self.points.clear();
        Ok(())
    }
    fn finish_before(&mut self, z: usize) -> io::Result<()> {
        while self
            .writers
            .first_key_value()
            .is_some_and(|(&(start, _), _)| start + FILE_Z <= z)
        {
            self.slices
                .push(self.writers.pop_first().unwrap().1.finish()?);
        }
        Ok(())
    }
}

// The immutable column callback reads the existing solution twice. Only
// small bounding summaries survive this first pass. No color is re-solved.
fn profiles(
    size: Pos,
    states: usize,
    split: bool,
    column: &impl Fn(usize, usize, &mut Vec<(u16, u8)>),
) -> io::Result<Vec<Layout>> {
    let [w, h, l] = size;
    let mut counts = vec![Layout::default(); states];
    let mut bounds = vec![Bounds::EMPTY; states];
    let mut cells = Vec::new();
    for oz in (0..l).step_by(REFERENCE) {
        for ox in (0..w).step_by(REFERENCE) {
            bounds.fill(Bounds::EMPTY);
            for z in oz..l.min(oz + REFERENCE) {
                for x in ox..w.min(ox + REFERENCE) {
                    cells.clear();
                    column(x, z, &mut cells);
                    for &(y, id) in &cells {
                        if id == 0 || id as usize >= states || y as usize >= h {
                            return Err(io::Error::other(format!(
                                "Invalid block {id} at ({x},{y},{z})"
                            )));
                        }
                        let pt = [(x - ox) as u16, y, (z - oz) as u16];
                        bounds[0].add(pt);
                        if split {
                            bounds[id as usize].add(pt);
                        }
                    }
                }
            }
            for (profile, &b) in counts.iter_mut().zip(&bounds) {
                profile.observe(ox, oz, b);
            }
        }
    }
    Ok(counts)
}

fn write_files(
    out: &Path,
    size: Pos,
    states: &[String],
    split: bool,
    column: impl Fn(usize, usize, &mut Vec<(u16, u8)>),
) -> io::Result<()> {
    let [w, h, l] = size;
    if size.iter().any(|&v| v == 0 || v > i32::MAX as usize) || h > 384 {
        return Err(io::Error::other("Invalid schematic dimensions"));
    }
    if !(1..=256).contains(&states.len()) {
        return Err(io::Error::other("Invalid schematic palette"));
    }
    let mut materials = Vec::new();
    let mut tags = Vec::new();
    for state in states.iter().skip(1) {
        let (name, tag) = block_state(state)?;
        tags.push(tag);
        materials.push(Material {
            name,
            points: vec![],
            count: 0,
            writers: BTreeMap::new(),
            slices: vec![],
        });
    }
    let layouts = profiles(size, states.len(), split, &column)?;
    if layouts[0].first.is_none() {
        return Ok(());
    }
    let full_prices = layouts[0].profile.prices(1);
    let mut planner = Planner::new();
    let mut all = Vec::new();
    create_dir_all(out)?;
    let mut full = Schematic::new(out, "full")?;
    let split_dir = out.join("split");
    if split {
        create_dir_all(&split_dir)?;
    }
    let mut cells = Vec::new();
    let mut seen = vec![usize::MAX; h];
    for oz in (0..l).step_by(TILE) {
        for ox in (0..w).step_by(TILE) {
            for z in oz..l.min(oz + TILE) {
                for x in ox..w.min(ox + TILE) {
                    cells.clear();
                    column(x, z, &mut cells);
                    for &(y, id) in &cells {
                        if id == 0
                            || id as usize >= states.len()
                            || y as usize >= h
                            || seen[y as usize] == z * w + x
                        {
                            return Err(io::Error::other(format!(
                                "Invalid or conflicting block {id} at ({x},{y},{z})"
                            )));
                        }
                        seen[y as usize] = z * w + x;
                        let block = Block {
                            xyz: [(x - ox) as u16, y, (z - oz) as u16],
                            id,
                        };
                        all.push(block);
                        let m = &mut materials[id as usize - 1];
                        m.count += 1;
                        if split {
                            m.points.push(block);
                        }
                    }
                }
            }
            let base = [ox, 0, oz];
            if all.is_empty() {
                continue;
            }
            // The full file and each material own independent gzip streams.
            // A bounded fork/join reuses their compression history and keeps
            // deterministic tile order without queueing a second whole wall.
            let mut full_tile = || full.tile(base, &mut all, &tags, &mut planner, full_prices);
            if split {
                let (a, b) = rayon::join(full_tile, || {
                    materials
                        .par_iter_mut()
                        .enumerate()
                        .filter(|(_, m)| !m.points.is_empty())
                        .try_for_each_init(Planner::new, |worker, (i, m)| {
                            m.flush_tile(&split_dir, layouts[i + 1], base, &tags, worker)
                        })
                });
                a?;
                b?;
            } else {
                full_tile()?;
            }
            all.clear();
        }
        if split {
            materials
                .par_iter_mut()
                .try_for_each(|m| m.finish_before(oz + TILE))?;
        }
    }
    let full = full.finish()?;
    if full.count != materials.iter().map(|m| m.count).sum::<u64>() {
        return Err(io::Error::other("Full schematic/material count mismatch"));
    }
    let mut slices = if split {
        materials
            .par_iter_mut()
            .try_for_each(|m| m.finish_before(usize::MAX))?;
        let mut file = BufWriter::new(File::create_new(out.join("slices.csv"))?);
        writeln!(file, "material,projection,count,x,y,z,width,height,length")?;
        Some(file)
    } else {
        None
    };
    let mut csv = BufWriter::new(File::create_new(out.join("materials.csv"))?);
    let mut supplies = BufWriter::new(File::create_new(out.join("supplies.csv"))?);
    writeln!(csv, "material,count,state")?;
    writeln!(
        supplies,
        "material,count,stacks,shulkers,full_shulkers,loose_stacks,loose_items"
    )?;
    for (m, state) in materials.into_iter().zip(states.iter().skip(1)) {
        if m.count > 0 {
            writeln!(csv, "minecraft:{},{},\"{}\"", m.name, m.count, state)?;
            // All materials in the curated catalog stack to 64. Never round
            // up the same material once per spatial slice.
            let n = m.count;
            writeln!(
                supplies,
                "minecraft:{},{},{},{},{},{},{}",
                m.name,
                n,
                n.div_ceil(64),
                n.div_ceil(1728),
                n / 1728,
                n % 1728 / 64,
                n % 64
            )?;
            if let Some(table) = slices.as_mut() {
                if n != m.slices.iter().map(|s| s.count).sum::<u64>() {
                    return Err(io::Error::other(format!(
                        "Split count mismatch: {}",
                        m.name
                    )));
                }
                for s in m.slices {
                    let [x, y, z] = s.lo;
                    let [w, h, l] = s.size;
                    writeln!(
                        table,
                        "minecraft:{},split/{}.litematic,{},{x},{y},{z},{w},{h},{l}",
                        m.name, s.name, s.count
                    )?;
                }
            }
        }
    }
    if let Some(mut file) = slices {
        file.flush()?;
    }
    supplies.flush()?;
    csv.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use arachne_core::{litematic::unpack, nbt::read_root};
    use flate2::read::GzDecoder;
    use std::collections::BTreeMap;
    use std::io::Read;

    fn pos(tag: &Tag) -> Pos {
        ["x", "y", "z"].map(|k| {
            let Tag::Int(v) = tag.get(k).unwrap() else {
                panic!("invalid vector")
            };
            *v as usize
        })
    }

    fn decode(path: &Path, size: Pos) -> BTreeMap<Pos, String> {
        let mut buf = Vec::new();
        GzDecoder::new(File::open(path).unwrap())
            .read_to_end(&mut buf)
            .unwrap();
        let (_, root) = read_root(&buf).unwrap();
        assert_eq!(root.get("MinecraftDataVersion"), Some(&Tag::Int(4790)));
        assert_eq!(root.get("Version"), Some(&Tag::Int(7)));
        let meta = root.get("Metadata").unwrap();
        let Tag::Compound(regions) = root.get("Regions").unwrap() else {
            panic!()
        };
        assert_eq!(
            meta.get("RegionCount"),
            Some(&Tag::Int(regions.len() as i32))
        );
        let mut result = BTreeMap::new();
        let mut lo = size;
        let mut hi = [0; 3];
        let mut total_volume = 0;
        for (_, r) in regions {
            let p = pos(r.get("Position").unwrap());
            let s = pos(r.get("Size").unwrap());
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i] + s[i]);
            }
            let Tag::List(10, palette) = r.get("BlockStatePalette").unwrap() else {
                panic!()
            };
            let Tag::LongArray(words) = r.get("BlockStates").unwrap() else {
                panic!()
            };
            let [w, h, l] = s;
            total_volume += w * h * l;
            let entries = unpack(bits_for(palette.len()), w * h * l, words);
            assert!(entries.iter().any(|&id| id != 0), "Air-only region");
            for (i, id) in entries.into_iter().enumerate().filter(|(_, v)| *v != 0) {
                let cell = [p[0] + i % w, p[1] + i / (w * l), p[2] + (i / w) % l];
                let tag = &palette[id as usize];
                let Tag::String(name) = tag.get("Name").unwrap() else {
                    panic!()
                };
                if name == "minecraft:water" {
                    assert_eq!(
                        tag.get("Properties").unwrap().get("level"),
                        Some(&Tag::String("0".into()))
                    );
                }
                assert!(result.insert(cell, name.clone()).is_none());
            }
        }
        assert!(!result.is_empty());
        let span: Pos = std::array::from_fn(|i| hi[i] - lo[i]);
        assert_eq!(meta.get("EnclosingSize"), Some(&vec3(span)));
        for d in 0..3 {
            assert!(hi[d] <= size[d]);
            assert_eq!(lo[d], result.keys().map(|p| p[d]).min().unwrap());
            assert_eq!(hi[d], 1 + result.keys().map(|p| p[d]).max().unwrap());
        }
        if path.file_name().unwrap() != "full.litematic" {
            assert!(span[0] <= FILE_X && span[2] <= FILE_Z);
        }
        assert_eq!(
            meta.get("TotalVolume"),
            Some(&Tag::Int(total_volume as i32))
        );
        assert_eq!(
            meta.get("TotalBlocks"),
            Some(&Tag::Int(result.len() as i32))
        );
        result
    }

    #[test]
    fn file_windows_are_half_open_and_preserve_the_only_north_row() {
        let dir = std::env::temp_dir().join(format!(
            "mapweave-files-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let states = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:glass",
            "minecraft:dirt",
        ]
        .map(str::to_owned);
        let size = [2200, 384, 1300];
        let cells = [
            // Exactly 1920 x 1080 from a nonzero minimum, straddling both grid lines.
            ([200, 81, 95], 1),
            ([2119, 377, 1174], 1),
            // One over each limit. Only the two diagonal windows are occupied.
            ([200, 15, 0], 2),
            ([2119, 12, 1079], 2),
            ([2120, 382, 1080], 2),
            // An isolated block must remain offset in all three axes.
            ([2140, 383, 1200], 3),
        ];
        export(&dir, size, &states, true, |x, z, v| {
            for ([px, y, pz], id) in cells {
                if x == px && z == pz {
                    v.push((y as u16, id))
                }
            }
        })
        .unwrap();
        let split = dir.join("split");
        assert_eq!(std::fs::read_dir(&split).unwrap().count(), 4);
        let mut merged = BTreeMap::new();
        for name in ["stone", "glass__x200_z0", "glass__x2120_z1080", "dirt"] {
            for (p, m) in decode(&split.join(format!("{name}.litematic")), size) {
                assert!(merged.insert(p, m).is_none());
            }
        }
        assert_eq!(merged.len(), cells.len());
        assert_eq!(merged, decode(&dir.join("full.litematic"), size));
        let slices = std::fs::read_to_string(dir.join("slices.csv")).unwrap();
        assert_eq!(slices.lines().count(), 5);
        assert!(slices.contains("minecraft:stone,split/stone.litematic,2,200,81,95,1920,297,1080"));
        assert!(slices.contains("minecraft:dirt,split/dirt.litematic,1,2140,383,1200,1,1,1"));
        let supplies = std::fs::read_to_string(dir.join("supplies.csv")).unwrap();
        assert!(supplies.contains("minecraft:glass,3,1,1,0,0,3"));
        for (p, id) in cells {
            assert_eq!(merged[&p], states[id as usize]);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn split_reconstructs_sparse_multiregion_full_at_original_height() {
        let dir = std::env::temp_dir().join(format!(
            "mapweave-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let states = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:glass",
            "minecraft:dirt",
            "minecraft:water[level=0]",
        ]
        .map(str::to_owned);
        let size = [TILE + 3, 384, TILE + 2];
        // Four close materials, water near the upper world limit, a
        // vertical pair and points on both sides of a streaming boundary.
        let cells = [
            ([2, 4, 2], 1),
            ([3, 4, 2], 2),
            ([44, 4, 2], 3),
            ([23, 4, 2], 4),
            ([129, 9, 128], 4),
            ([130, 8, 2], 3),
            ([130, 7, 2], 2),
            ([TILE - 1, 382, TILE - 1], 4),
            ([TILE - 1, 383, TILE - 1], 4),
            ([TILE, 0, TILE], 1),
            ([TILE + 1, 15, TILE], 2),
        ];
        export(&dir, size, &states, true, |x, z, column| {
            for ([px, y, pz], id) in cells {
                if x == px && z == pz {
                    column.push((y as u16, id));
                }
            }
        })
        .unwrap();
        let full = decode(&dir.join("full.litematic"), size);
        let mut union = BTreeMap::new();
        for id in ["stone", "glass", "dirt", "water"] {
            for (p, name) in decode(&dir.join(format!("split/{id}.litematic")), size) {
                assert_eq!(name, format!("minecraft:{id}"));
                assert!(union.insert(p, name).is_none());
            }
        }
        assert_eq!(union, full);
        assert_eq!(full.len(), cells.len());
        for (p, id) in cells {
            assert_eq!(full[&p], states[id as usize].split('[').next().unwrap());
        }
        let csv = std::fs::read_to_string(dir.join("materials.csv")).unwrap();
        assert!(csv.contains("minecraft:water,4,\"minecraft:water[level=0]\""));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
