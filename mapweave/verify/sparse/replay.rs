//! Regression fixture for the original MapWeave emerald split, without the
//! source image or any color, slope or terrain solver. Only accepts this fixture.
#[path = "../../src/export.rs"]
mod export;
use arachne_core::nbt::{Tag, read_root};
use flate2::read::GzDecoder;
use std::{
    collections::{BTreeMap, HashSet},
    env,
    fs::File,
    io::Read,
    path::Path,
};

type Pos = [usize; 3];
fn pos(t: &Tag, k: &str) -> Pos {
    let v = t.get(k).unwrap();
    ["x", "y", "z"].map(|a| match v.get(a).unwrap() {
        Tag::Int(n) => usize::try_from(*n).unwrap(),
        _ => panic!("invalid coordinate"),
    })
}
fn read(file: &Path) -> (Pos, Vec<Pos>, Vec<(Pos, Pos)>) {
    let mut data = Vec::new();
    GzDecoder::new(File::open(file).unwrap())
        .read_to_end(&mut data)
        .unwrap();
    let (_, root) = read_root(&data).unwrap();
    drop(data);
    let size = pos(root.get("Metadata").unwrap(), "EnclosingSize");
    let Tag::Compound(rs) = root.get("Regions").unwrap() else {
        panic!("Regions")
    };
    let mut points = Vec::new();
    let mut boxes = Vec::new();
    for (_, r) in rs {
        let p = pos(r, "Position");
        let s = pos(r, "Size");
        boxes.push((p, std::array::from_fn(|i| p[i] + s[i] - 1)));
        let Tag::List(10, pal) = r.get("BlockStatePalette").unwrap() else {
            panic!("palette")
        };
        assert!((1..=2).contains(&pal.len()));
        for (i, tag) in pal.iter().enumerate() {
            let name = ["minecraft:air", "minecraft:emerald_block"][i];
            assert_eq!(
                tag,
                &Tag::compound(vec![("Name", Tag::String(name.into()))])
            );
        }
        let Tag::LongArray(words) = r.get("BlockStates").unwrap() else {
            panic!("BlockStates")
        };
        let v = s.iter().product::<usize>();
        assert_eq!(words.len(), v.div_ceil(32));
        for (i, &word) in words.iter().enumerate() {
            let mut bits = word as u64;
            while bits != 0 {
                let k = bits.trailing_zeros() as usize;
                assert!(k % 2 == 0 && pal.len() == 2);
                let n = i * 32 + k / 2;
                assert!(n < v);
                let a = [
                    p[0] + n % s[0],
                    p[1] + n / s[0] / s[2],
                    p[2] + n / s[0] % s[2],
                ];
                assert!(a[0] < 7680 && a[1] < 128 && a[2] < 4321);
                points.push(a);
                bits &= bits - 1;
            }
        }
    }
    points.sort_unstable();
    assert!(!points.windows(2).any(|p| p[0] == p[1]));
    (size, points, boxes)
}
fn measure(name: &str, boxes: &[(Pos, Pos)]) {
    let mut v = 0;
    let mut bytes = 0;
    let mut hits = 0;
    let mut sec = 0;
    let mut chunks = HashSet::new();
    let mut shifted = HashSet::new();
    for &(a, b) in boxes {
        let volume = (0..3).map(|i| 1 + b[i] - a[i]).product::<usize>();
        v += volume;
        bytes += 8 * volume.div_ceil(32);
        for x in a[0] / 16..=b[0] / 16 {
            for z in a[2] / 16..=b[2] / 16 {
                chunks.insert((x, z));
                hits += 1;
                sec += 1 + b[1] / 16 - a[1] / 16;
            }
            for z in (a[2] + 15) / 16..=(b[2] + 15) / 16 {
                shifted.insert((x, z));
            }
        }
    }
    let n = boxes.len();
    println!(
        "{name},{n},{v},{bytes},{hits},{sec},{},{},{},{}",
        chunks.len(),
        n * chunks.len(),
        shifted.len(),
        n * shifted.len()
    );
}
fn main() {
    let args: Vec<_> = env::args_os().collect();
    assert_eq!(
        args.len(),
        3,
        "sparse-replay INPUT.litematic NEW_OUTPUT_DIRECTORY"
    );
    let (size, points, boxes) = read(Path::new(&args[1]));
    assert_eq!(size, [7680, 128, 4321]);
    assert_eq!(points.len(), 53111);
    println!(
        "plan,regions,volume,state_bytes,chunk_intersections,section_intersections,chunks,region_chunk_pairs,chunks_z_minus_1,pairs_z_minus_1"
    );
    measure("original", &boxes);
    for step in [
        [16, 16, 16],
        [32, 16, 32],
        [64, 16, 64],
        [128, 16, 128],
        [128, 32, 128],
        [128, 64, 128],
    ] {
        let mut grid = BTreeMap::new();
        for &p in &points {
            let key: Pos = std::array::from_fn(|d| p[d] / step[d]);
            let (lo, hi) = grid.entry(key).or_insert((p, p));
            for d in 0..3 {
                lo[d] = lo[d].min(p[d]);
                hi[d] = hi[d].max(p[d]);
            }
        }
        let b: Vec<_> = grid.into_values().collect();
        measure(&format!("{}x{}x{}", step[0], step[1], step[2]), &b);
    }
    let out = Path::new(&args[2]);
    assert!(!out.exists());
    let mut cols = std::collections::HashMap::<(usize, usize), Vec<(u16, u8)>>::new();
    for &[x, y, z] in &points {
        cols.entry((x, z)).or_default().push((y as u16, 1));
    }
    let states = ["minecraft:air".into(), "minecraft:emerald_block".into()];
    let column = |x: usize, z: usize, v: &mut Vec<(u16, u8)>| {
        if let Some(c) = cols.get(&(x, z)) {
            v.extend_from_slice(c)
        }
    };
    export::export(out, size, &states, true, column).unwrap();
    let (_, complete, _) = read(&out.join("full.litematic"));
    assert!(complete == points, "coordinates changed in full file");
    let mut union = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(out.join("split"))
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect();
    files.sort();
    for path in files {
        let (s, p, b) = read(&path);
        assert!(!p.is_empty() && s[0] <= 1920 && s[2] <= 1080);
        for d in 0..3 {
            let lo = p.iter().map(|xyz| xyz[d]).min().unwrap();
            let hi = p.iter().map(|xyz| xyz[d]).max().unwrap();
            assert_eq!(hi + 1 - lo, s[d]);
        }
        union.extend(p);
        measure(path.file_stem().unwrap().to_str().unwrap(), &b);
    }
    union.sort_unstable();
    assert!(union == points, "coordinates changed in material files");
}
