mod audit;
mod blue;
mod cdbs;
mod compact;
mod export;
mod framing;
mod gpu;
mod highlights;
mod mixing;
mod nearest;
mod palette;
mod preview;
mod reach;
mod shadow;
mod solve;
mod template;

use image::{Rgb, RgbImage};
use palette::{Paint, depth};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    time::Instant,
};
use template::Artwork;

#[derive(Deserialize, Serialize, Debug)]
#[serde(default, deny_unknown_fields)]
struct Config {
    mode: String,
    quality: String,
    ablate: Option<u8>,
    baseline04: bool,
    height: u16,
    backend: String,
    accuracy: f32,
    shadow_detail: bool,
    cost_weight: f32,
    costs: BTreeMap<String, f32>,
    allow: Vec<String>,
    exclude: Vec<String>,
    split: bool,
    distances: Vec<f32>,
    threads: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    frame: Option<framing::Frame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tone: Option<framing::Tone>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            mode: "1:4".into(),
            quality: "high".into(),
            ablate: None,
            baseline04: false,
            height: 32,
            backend: "auto".into(),
            accuracy: 0.70,
            shadow_detail: false,
            cost_weight: 0.,
            costs: BTreeMap::new(),
            allow: Vec::new(),
            exclude: Vec::new(),
            split: false,
            distances: vec![1., 4., 10.],
            threads: 0,
            frame: None,
            tone: None,
        }
    }
}
const HELP: &str = r#"MapWeave   |   Java 26.1.2   |   GPL-3.0-only
mapweave IMAGE [--out DIR] [--mode 1:4|1:1|1:9|both] [--split]
mapweave --demo [--size 64x64] [--out DIR]
  --config FILE          JSON 参数，命令行优先
  --quality fast|high|ultra   1:4 快速 / 高质量（默认）/ 高保真，1:9 高质量 / 高保真
  --frame WxH            求解前重采样至指定像素，未指定 --crop 时使用完整画面
  --crop X,Y,W,H         配合 --frame，输入图像素坐标，可用小数，画外透明留白
  --filter lanczos3|nearest   配合 --frame，线性光 Lanczos3（默认）/ 最近邻
  --exposure EV  --contrast C  --saturation S    曝光、对比度和饱和度
  --shadow-detail         保留暗部色彩；阴影会变亮，色差仍按原目标统计
  --ablate N             复现 0.5 初排，CDBS 平滑惩罚保留 N%（0..100）
  --baseline04           搭配 --ablate，使用 0.4 初排和候选限制
  --backend auto|cpu|vulkan    1:4 近邻预计算后端
  --threads N            CPU 线程数，0 为自动
  --height N             含参考行和水柱的总层数上限，1..384
  --accuracy N           0..1，越大越强调混色精度，默认 0.70
  --allow ID,ID          限用材料，见 materials.txt
  --exclude ID,ID        排除材料
  --cost ID=N            自定义单块成本，可重复，默认 1
  --cost-weight N        非负成本权重，默认 0
  --distances 1,4,10     地图墙观看距离，none 跳过距离图
  --list-materials       输出可选材料及基色编号
默认在输入图片旁新建 <文件名>-MapWeave 目录，不覆盖已有作品。
每个模式的 full.litematic 随附整幅画作的 full.mwtemplate 识别模板。
"#;

fn list(v: &str) -> Vec<String> {
    v.split(',')
        .map(|s| s.trim().trim_start_matches("minecraft:").to_string())
        .collect()
}
fn number<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("参数格式错误 {s}"))
}
fn clean(c: &mut Config) -> Result<(), String> {
    if c.ablate.is_some_and(|v| {
        v > 100 || c.quality != "high" || !matches!(c.mode.as_str(), "1:4" | "both")
    }) || (c.baseline04 && c.ablate.is_none())
    {
        return Err("消融要求 1:4 高质量模式及 --ablate 0..100".into());
    }
    if !matches!(c.quality.as_str(), "fast" | "high" | "ultra") {
        return Err("quality 仅支持 fast、high 或 ultra".into());
    }
    if !["1:1", "1:4", "1:9", "both"].contains(&c.mode.as_str())
        || !["cpu", "auto", "vulkan"].contains(&c.backend.as_str())
    {
        return Err("请检查 mode、backend".into());
    }
    if c.mode == "1:9" && c.quality == "fast" {
        return Err("1:9 请选 high 或 ultra。".into());
    }
    if (c.mode == "1:9" || (c.quality == "ultra" && c.mode != "1:1")) && c.backend == "vulkan" {
        return Err("1:9 和高保真使用 CPU 求解，请选 auto 或 cpu。".into());
    }
    if let Some(frame) = &c.frame {
        frame.validate()?;
    }
    if let Some(tone) = &c.tone {
        tone.validate()?;
    }
    if !(1..=384).contains(&c.height)
        || !(0.0..=1.0).contains(&c.accuracy)
        || c.threads > 1024
        || c.costs
            .values()
            .chain([&c.cost_weight])
            .any(|x| !(0.0..=1e9).contains(x))
        || c.distances
            .iter()
            .any(|&v| !v.is_finite() || v <= 0. || v > 100000.)
    {
        return Err("高度、精度、线程、成本或距离超出范围，请查看 --help".into());
    }
    for s in c.allow.iter_mut().chain(c.exclude.iter_mut()) {
        *s = s.trim_start_matches("minecraft:").to_string();
    }
    c.costs = std::mem::take(&mut c.costs)
        .into_iter()
        .map(|(s, v)| (s.trim_start_matches("minecraft:").to_owned(), v))
        .collect();
    Ok(())
}
fn fixture(w: u32, h: u32) -> RgbImage {
    // Analytic calibration field: continuous ramps, saturated colors,
    // near-grays and sharp borders. No external sample assets.
    RgbImage::from_fn(w, h, |x, z| {
        let u = x as f32 / w as f32;
        let v = z as f32 / h as f32;
        if v < 0.16 {
            return Rgb([(u * 255.).round() as u8; 3]);
        }
        let a = u * std::f32::consts::TAU;
        let k = if v < 0.34 {
            1.
        } else {
            (1. - (v - 0.68).abs() * 2.5).max(0.1)
        };
        let m = if v < 0.34 {
            0.52
        } else {
            0.52 + 0.37 * ((u * 2.0 + v) * std::f32::consts::TAU).sin()
        };
        Rgb([0., -2.094395, 2.094395]
            .map(|d| ((m + k * 0.46 * (a + d).cos()).clamp(0., 1.) * 255.).round() as u8))
    })
}
fn generate(
    p: &Paint,
    c: &Config,
    img: &RgbImage,
    art: &Artwork,
    scale: usize,
    out: &Path,
    studio: bool,
) -> Result<(), String> {
    let mode = format!("1:{}", scale * scale);
    let stage = |name: &str| {
        if studio {
            eprintln!("studio {mode} {name}");
        }
    };
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let start = Instant::now();
    stage("palette");
    let (guide, shadow) = shadow::guide(p, img, c.shadow_detail);
    let fidelity_mode = scale == 3 || (scale == 2 && c.quality == "ultra");
    let table = if scale == 2 && !fidelity_mode {
        let mut index = mixing::Table::build(p, &c.backend)?;
        if c.quality == "high" && !c.baseline04 {
            index.highlights = highlights::plans(p, &guide);
        }
        Some(index)
    } else {
        None
    };
    let lut_time = start.elapsed().as_secs_f64();
    let backend = table.as_ref().map_or("cpu", |v| v.backend);
    eprintln!("{mode} | {backend} | palette {:.3}s", lut_time);
    stage("solve");
    let (mut cols, fidelity): (Vec<_>, Option<solve::FidelityReport>) = if fidelity_mode {
        let (v, report) = solve::fidelity(p, &guide, scale, c.quality == "ultra")?;
        (v, Some(report))
    } else {
        (solve::solve(p, &guide, table.as_ref()), None)
    };
    let solve_time = start.elapsed().as_secs_f64() - lut_time;
    eprintln!("layout {:.3}s", solve_time);
    let refining = Instant::now();
    let stats = if let Some(table) = table.as_ref().filter(|_| c.quality == "high") {
        stage("refine");
        Some(cdbs::refine(p, &guide, table, &mut cols))
    } else {
        None
    };
    let refine_time = refining.elapsed().as_secs_f64();
    let highlight_colors = table.as_ref().map_or(0, |t| t.highlights.len());
    drop(table);
    drop(guide); // The audit, heat map and A/B reference always use the original target.
    if let Some(s) = &stats {
        eprintln!(
            "CDBS {:.3}s | {} replacements, {} pairs, {} groups, {} swaps | energy {:.6} -> {:.6}",
            refine_time,
            s.replacements,
            s.pair_recolors,
            s.group_recolors,
            s.swaps,
            s.initial_energy,
            s.final_energy
        );
    }
    stage("audit");
    let audit_start = Instant::now();
    let fold = compact::compact(&mut cols);
    let check = audit::check(p, img, &cols, scale)?;
    let audit_time = audit_start.elapsed().as_secs_f64();
    let w = cols.len();
    let len = cols[0].len();
    eprintln!(
        "{} x {} | {} layers | OKLab x100 {:.4} | {} wet leaves | replay OK",
        w,
        len - 1,
        check.height,
        check.delta,
        check.water
    );
    stage("export");
    let exporting = Instant::now();
    export::export(
        out,
        [w, check.height, len],
        &p.states,
        c.split,
        |x, z, buf| {
            let cell = cols[x][z];
            let mat = p.material[(cell.code / 4) as usize];
            let count = if z == 0 { 1 } else { depth(cell.code) };
            for dy in 0..count {
                buf.push((cell.y - dy, mat));
            }
        },
    )?;
    art.write(out, &cols, scale)?;
    let export_time = exporting.elapsed().as_secs_f64();
    stage("preview");
    let previewing = Instant::now();
    if studio {
        preview::structure(out, &cols).map_err(|e| e.to_string())?;
    }
    drop(cols);
    check.write_error(out)?;
    preview::write(out, img, &check.indices, p, &check.mixed, &c.distances)?;
    let preview_time = previewing.elapsed().as_secs_f64();
    let elapsed = start.elapsed().as_secs_f64();
    let report = json!({
        "generator_version":env!("CARGO_PKG_VERSION"),"minecraft":"26.1.2","data_version":export::DATA_VERSION,"mode":mode,"backend":backend,
        "original":[img.width(),img.height()],"map_pixels":[w,len-1],"schematic_xyz":[w,check.height,len],
        "map_tiles":[w.div_ceil(template::SIDE),(len-1).div_ceil(template::SIDE)],"image_offset_xyz":template::OFFSET,
        "template":art.report(scale), "relief":fold,
        "manifests":{"tiles":"tiles.csv","supplies":"supplies.csv","slices":c.split.then_some("slices.csv")},
        "available_colors":p.codes.len(),"waterlogged_leaves":check.water,
        "mean_oklab_distance_x100":check.delta,"replayed_pixels":w*(len-1),"tone_mismatches":0,
        "quality":if scale>1{c.quality.as_str()}else{"standard"},"cdbs":stats,"fidelity":fidelity,
        "color_error":check.error, "input": art.input, "shadow_detail": shadow,
        "highlight_colors":highlight_colors,
        "seconds":{"palette":lut_time,"solve":solve_time,"refine":refine_time,"audit":audit_time,"export":export_time,"preview":preview_time,"total":elapsed},
        "settings":c
    });
    fs::write(
        out.join("report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    eprintln!(
        "export {:.3}s | preview {:.3}s | total {:.3}s\n{}",
        export_time,
        preview_time,
        elapsed,
        out.display()
    );
    Ok(())
}
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|s| s == "--help" || s == "-h") {
        println!("{HELP}");
        return Ok(());
    }
    if args.iter().any(|s| s == "--list-materials") {
        print!("{}", palette::MATERIALS);
        return Ok(());
    }
    let mut cfg = Config::default();
    if let Some(idx) = args.iter().position(|s| s == "--config") {
        let raw = fs::read_to_string(args.get(idx + 1).ok_or("缺少配置文件")?)
            .map_err(|e| e.to_string())?;
        cfg = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("JSON {e}"))?;
    }
    let mut input = None;
    let mut output = None;
    let mut demo = false;
    let mut studio = false;
    let mut size = None;
    let mut framing_args = framing::Args::default();
    let mut words = args.iter();
    while let Some(flag) = words.next() {
        let mut val = || words.next().ok_or_else(|| format!("{flag} 缺少值"));
        match flag.as_str() {
            "--config" => {
                val()?;
            }
            "--out" => output = Some(PathBuf::from(val()?)),
            "--demo" => demo = true,
            "--studio" => studio = true,
            "--size" => size = Some(val()?.to_string()),
            "--frame" => framing_args.set_size(val()?)?,
            "--crop" => framing_args.set_crop(val()?)?,
            "--filter" => framing_args.filter = Some(val()?.parse()?),
            "--exposure" => cfg.tone.get_or_insert_default().exposure = number(val()?)?,
            "--contrast" => cfg.tone.get_or_insert_default().contrast = number(val()?)?,
            "--saturation" => cfg.tone.get_or_insert_default().saturation = number(val()?)?,
            "--shadow-detail" => cfg.shadow_detail = true,
            "--no-shadow-detail" => cfg.shadow_detail = false,
            "--split" => cfg.split = true,
            "--mode" => cfg.mode = val()?.to_string(),
            "--quality" => cfg.quality = val()?.to_string(),
            "--ablate" => cfg.ablate = Some(number(val()?)?),
            "--baseline04" => cfg.baseline04 = true,
            "--backend" => cfg.backend = val()?.to_string(),
            "--height" => cfg.height = number(val()?)?,
            "--accuracy" => cfg.accuracy = number(val()?)?,
            "--cost-weight" => cfg.cost_weight = number(val()?)?,
            "--cost" => {
                let (k, v) = val()?.split_once('=').ok_or("请指定 ID=N")?;
                cfg.costs.insert(k.to_owned(), number(v)?);
            }
            "--allow" => cfg.allow = list(val()?),
            "--exclude" => cfg.exclude = list(val()?),
            "--distances" => {
                let s = val()?;
                cfg.distances = if s == "none" {
                    vec![]
                } else {
                    s.split(',').map(number).collect::<Result<_, _>>()?
                };
            }
            "--threads" => cfg.threads = number(val()?)?,
            s if !s.starts_with('-') && input.is_none() => input = Some(PathBuf::from(s)),
            _ => return Err(format!("未知参数 {flag}，请查看 --help")),
        }
    }
    clean(&mut cfg)?;
    if demo == input.is_some() || (!demo && size.is_some()) {
        return Err("请指定一张图片或使用 --demo [--size WxH]".into());
    }
    if cfg.threads > 0 {
        rayon::ThreadPoolBuilder::new()
            .num_threads(cfg.threads)
            .build_global()
            .map_err(|e| e.to_string())?
    }
    let p = Paint::new(&cfg)?;
    let automatic = output.is_none();
    let mut out = output.unwrap_or_else(|| {
        let path = input.clone().unwrap_or_else(|| "demo".into());
        path.with_file_name(format!(
            "{}-MapWeave",
            path.file_stem().unwrap_or_default().to_string_lossy()
        ))
    });
    if automatic && out.exists() {
        let stem = out.file_name().unwrap().to_string_lossy().into_owned();
        for i in 2.. {
            out.set_file_name(format!("{stem}-{i}"));
            if !out.exists() {
                break;
            }
        }
    }
    if out.exists()
        && fs::read_dir(&out)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
    {
        return Err(format!("输出目录非空 {}", out.display()));
    }
    let (source, name, info) = if let Some(path) = input {
        let (raw, info) = framing::decode(&path)?;
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        (raw, name, info)
    } else {
        let (w, h) = size
            .as_deref()
            .unwrap_or("64x64")
            .split_once('x')
            .ok_or("示例尺寸应为 WxH")?;
        let (w, h): (u32, u32) = (number(w)?, number(h)?);
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 100_000_000 {
            return Err("示例尺寸无效".into());
        }
        (
            fixture(w, h).into(),
            "MapWeave Demo".into(),
            framing::SourceInfo::srgb(w, h),
        )
    };
    framing_args.merge(&mut cfg.frame, source.width(), source.height())?;
    let (img, mut art) = framing::prepare(source, name, cfg.frame.as_ref(), cfg.tone.as_ref())?;
    art.input = info;
    if img.width() == 0
        || img.height() == 0
        || img.width() > i32::MAX as u32 / 3
        || img.height() > i32::MAX as u32 / 3
    {
        return Err("不支持的图像尺寸".to_owned());
    }
    eprintln!(
        "MapWeave | {} x {} | {} colors | {} threads",
        img.width(),
        img.height(),
        p.codes.len(),
        rayon::current_num_threads()
    );
    if cfg.mode == "both" {
        generate(&p, &cfg, &img, &art, 1, &out.join("1x1"), studio)?;
        generate(&p, &cfg, &img, &art, 2, &out.join("1x4"), studio)?;
        preview::compare(&out, &img, &cfg.distances)
    } else {
        generate(
            &p,
            &cfg,
            &img,
            &art,
            match cfg.mode.as_str() {
                "1:9" => 3,
                "1:4" => 2,
                _ => 1,
            },
            &out,
            studio,
        )
    }
}
fn main() {
    if let Err(e) = run() {
        eprintln!("MapWeave  {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod integration {
    use super::*;
    #[test]
    fn palette_plateaus_and_water_constraints() {
        let mut cfg = Config::default();
        let p = Paint::new(&cfg).unwrap();
        let table = mixing::Table::build(&p, "cpu").unwrap();
        let img = RgbImage::from_fn(183, 1, |x, _| {
            Rgb(p.colors[p.codes[x as usize] as usize].rgb)
        });
        for t in [None, Some(&table)] {
            let scale = if t.is_some() { 2 } else { 1 };
            let cols = solve::solve(&p, &img, t);
            let result = audit::check(&p, &img, &cols, scale).unwrap();
            assert_eq!(result.mixed, img);
        }
        let field = RgbImage::from_fn(16, 257, |x, _| {
            Rgb(if x % 2 == 0 { [255; 3] } else { [17; 3] })
        });
        let cols = solve::solve(&p, &field, Some(&table));
        let result = audit::check(&p, &field, &cols, 2).unwrap();
        assert!(result.delta < 1.5, "long-run error {}", result.delta);
        let field = fixture(19, 131);
        for cap in [1, 2, 3, 5, 9, 10] {
            cfg.height = cap;
            cfg.allow = vec![
                "oak_leaves".into(),
                "white_wool".into(),
                "black_wool".into(),
            ];
            let p = Paint::new(&cfg).unwrap();
            let table = mixing::Table::build(&p, "cpu").unwrap();
            let cols = solve::solve(&p, &field, Some(&table));
            assert!(audit::check(&p, &field, &cols, 2).unwrap().height <= cap as usize);
        }
    }
}
