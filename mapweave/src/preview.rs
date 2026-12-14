//! Distance is for a framed map, with one 128-pixel tile per block.
use crate::palette::{Color, Paint};
use arachne_core::color::linear_to_srgb;
use arachne_core::metric::{Viewing, convolve, opponent_kernels, opponent_of};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, GrayImage, ImageEncoder, RgbImage};
use rayon::prelude::*;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

const RADIUS: usize = 32;
const MAX_PREVIEW: u64 = 1536 * 1536;

fn encode_column(column: &crate::solve::Column, z: usize) -> [u8; 4] {
    let c = column[z];
    let [lo, hi] = c.y.to_le_bytes();
    let depth = if z == 0 {
        1
    } else {
        crate::palette::depth(c.code) as u8
    };
    [lo, hi, c.code, depth]
}

// Only the host reads this cache. One request = one exact tile (64 KiB),
// including the north auxiliary row. The final tile is padded, not rescaled.
fn detail(dst: &mut impl Write, cols: &[crate::solve::Column]) -> std::io::Result<()> {
    const SIDE: usize = crate::template::SIDE;
    let mut data = vec![0u8; SIDE * SIDE * 4];
    let len = cols[0].len();
    for z0 in (0..len).step_by(SIDE) {
        for columns in cols.chunks(SIDE) {
            if columns.len() < SIDE || z0 + SIDE > len {
                data.fill(0);
            }
            for (x, column) in columns.iter().enumerate() {
                for z in z0..len.min(z0 + SIDE) {
                    let i = ((z - z0) * SIDE + x) * 4;
                    data[i..i + 4].copy_from_slice(&encode_column(column, z));
                }
            }
            dst.write_all(&data)?;
        }
    }
    dst.flush()
}

/// WebGL view of the final columns, including the north reference row.
/// Bound GPU working size independently of full-resolution output.
pub fn structure(out: &Path, cols: &[crate::solve::Column]) -> std::io::Result<()> {
    let (w, l) = (cols.len(), cols[0].len());
    let mut step = 1usize;
    while w.div_ceil(step) * l.div_ceil(step) > 1_048_576 {
        step *= 2;
    }
    let mut f = BufWriter::new(File::create_new(out.join("structure.bin"))?);
    for value in [w.div_ceil(step), l.div_ceil(step), step] {
        f.write_all(&(value as u32).to_le_bytes())?;
    }
    for z in (0..l).step_by(step) {
        for col in cols.iter().step_by(step) {
            f.write_all(&encode_column(col, z))?;
        }
    }
    f.flush()?;
    if step > 1 {
        detail(&mut File::create_new(out.join("detail.bin"))?, cols)?;
    }
    Ok(())
}

fn png(path: &Path, img: &RgbImage) -> image::ImageResult<()> {
    let mut file = BufWriter::new(File::create_new(path)?);
    PngEncoder::new_with_quality(&mut file, CompressionType::Fast, FilterType::Sub).write_image(
        img.as_raw(),
        img.width(),
        img.height(),
        ExtendedColorType::Rgb8,
    )?;
    file.flush()?;
    Ok(())
}

fn indexed_map(
    writer: impl Write,
    indices: &GrayImage,
    colors: &[Color; 256],
) -> Result<(), png::EncodingError> {
    let mut enc = png::Encoder::new(writer, indices.width(), indices.height());
    enc.set_color(png::ColorType::Indexed);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_palette(colors.iter().flat_map(|c| c.rgb).collect::<Vec<u8>>());
    enc.set_deflate_compression(png::DeflateCompression::Level(1));
    enc.set_filter(png::Filter::NoFilter);
    let mut writer = enc.write_header()?;
    writer.write_image_data(indices.as_raw())?;
    writer.finish()
}

// Inverse of OPP_FROM_XYZ * XYZ_FROM_LINEAR in arachne_core::metric.
pub(crate) fn from_opponent([l, r, b]: [f32; 3]) -> [f32; 3] {
    [
        0.73337454 * l - 6.7285266 * r + 0.19759549 * b,
        1.3318512 * l + 2.9698884 * r - 0.09155288 * b,
        1.1140136 * l + 0.9880262 * r + 2.1943564 * b,
    ]
}

fn stride(image: &GrayImage) -> u32 {
    dimensions_stride(image.width(), image.height())
}
fn dimensions_stride(w: u32, h: u32) -> u32 {
    let mut s = 1;
    while u64::from(w.div_ceil(s)) * u64::from(h.div_ceil(s)) > MAX_PREVIEW {
        s *= 2;
    }
    s
}

// Area-average in linear light before optional thumbnail filtering. Even
// strides cover whole 2x2 cells. Partial edge cells keep their actual weight.
fn planes(
    img: &GrayImage,
    colors: &[Color; 256],
    step: u32,
    width: usize,
    height: usize,
) -> [Vec<f32>; 3] {
    let opp: Vec<_> = (0..width * height)
        .into_par_iter()
        .map(|i| {
            let x = (i % width) as u32 * step;
            let y = (i / width) as u32 * step;
            let right = img.width().min(x + step);
            let bottom = img.height().min(y + step);
            let mut lin = [0.0; 3];
            for z in y..bottom {
                for col in x..right {
                    let pixel = colors[img.get_pixel(col, z).0[0] as usize].lin;
                    for channel in 0..3 {
                        lin[channel] += pixel[channel];
                    }
                }
            }
            let scale = 1.0 / ((right - x) * (bottom - y)) as f32;
            opponent_of(lin.map(|v| v * scale))
        })
        .collect();
    std::array::from_fn(|c| opp.iter().map(|p| p[c]).collect())
}

fn distance_view(
    planes: &[Vec<f32>; 3],
    w: usize,
    h: usize,
    stride: u32,
    distance: f32,
) -> RgbImage {
    let mut view = Viewing::framed(distance);
    view.samples_per_degree /= stride as f32;
    let kernels = opponent_kernels(view, RADIUS);
    let filtered: Vec<_> = planes
        .par_iter()
        .zip(kernels.par_iter())
        .map(|(p, k)| convolve(p, w, h, k))
        .collect();
    let mut result = RgbImage::new(w as u32, h as u32);
    result
        .as_mut()
        .par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(i, rgb)| {
            let opp = std::array::from_fn(|c| filtered[c][i]);
            rgb.copy_from_slice(&linear_to_srgb(from_opponent(opp)));
        });
    result
}

pub fn write(
    out: &Path,
    original: &RgbImage,
    actual: &GrayImage,
    paint: &Paint,
    mixed: &RgbImage,
    distances: &[f32],
) -> Result<(), String> {
    let mut entries: Vec<Entry> = vec![
        (
            "original.png".into(),
            "原图".into(),
            original.width(),
            original.height(),
        ),
        (
            "map.png".into(),
            "实际地图像素".into(),
            actual.width(),
            actual.height(),
        ),
        (
            "mixed.png".into(),
            "线性混色".into(),
            mixed.width(),
            mixed.height(),
        ),
    ];
    let (map, (src, mix)) = rayon::join(
        || -> Result<_, png::EncodingError> {
            let mut file = BufWriter::new(File::create_new(out.join("map.png"))?);
            indexed_map(&mut file, actual, &paint.colors)?;
            Ok(file.flush()?)
        },
        || {
            rayon::join(
                || png(&out.join("original.png"), original),
                || png(&out.join("mixed.png"), mixed),
            )
        },
    );
    map.map_err(|e| format!("map.png: {e}"))?;
    src.map_err(|e| format!("original.png: {e}"))?;
    mix.map_err(|e| format!("mixed.png: {e}"))?;
    let step = stride(actual);
    let mut note = String::new();
    if !distances.is_empty() {
        let w = actual.width().div_ceil(step);
        let h = actual.height().div_ceil(step);
        let channels = planes(actual, &paint.colors, step, w as usize, h as usize);
        for (i, &distance) in distances.iter().enumerate() {
            if !distance.is_finite() || !(distance > 0.0 && distance <= 100000.0) {
                return Err(format!("无效的预览距离 {distance}"));
            }
            let img = distance_view(&channels, w as usize, h as usize, step, distance);
            let name = format!("distance-{}.png", i + 1);
            png(&out.join(&name), &img).map_err(|e| format!("{name}: {e}"))?;
            entries.push((name, format!("距地图墙 {distance} 格"), w, h));
        }
        note = format!(
            "距离预览按正视地图墙估算。采用 S-CIELAB 的亮度、红绿、蓝黄分通道滤波，卷积半径上限 {RADIUS} 像素。假设垂直视场 70°、屏高 29.9 厘米、眼距 60 厘米。"
        );
        if step > 1 {
            note.push_str(&format!(
                "为控制内存，仅距离预览先按 {step}×{step} 线性平均缩小。"
            ));
        }
    }
    page(out, &entries, &note, 0)
}

type Entry = (String, String, u32, u32);

pub fn compare(out: &Path, img: &RgbImage, distances: &[f32]) -> Result<(), String> {
    let (w, h) = img.dimensions();
    let mut entries = vec![
        ("1x4/original.png".into(), "原图".into(), w, h),
        (
            "1x4/map.png".into(),
            "1:4 · 实际地图像素".into(),
            2 * w,
            2 * h,
        ),
        ("1x4/mixed.png".into(), "1:4 · 线性混色".into(), w, h),
        ("1x1/map.png".into(), "1:1 · 实际地图像素".into(), w, h),
    ];
    for (mode, k) in [("1x1", 1), ("1x4", 2)] {
        let s = dimensions_stride(w * k, h * k);
        for (i, d) in distances.iter().enumerate() {
            entries.push((
                format!("{mode}/distance-{}.png", i + 1),
                format!("{} · 距地图墙 {d} 格", mode.replace('x', ":")),
                (w * k).div_ceil(s),
                (h * k).div_ceil(s),
            ));
        }
    }
    page(
        out,
        &entries,
        "左右按相同原图范围显示。1:4 对应的地图墙宽高各为 1:1 的两倍。这里的地图 1× 以 1:4 的地图像素为准。距离图为 S-CIELAB 分通道滤波近似，参数见各模式的预览页。",
        3,
    )
}

fn page(out: &Path, entries: &[Entry], note: &str, start: usize) -> Result<(), String> {
    let html = PAGE
        .replace(
            "{{DATA}}",
            &serde_json::to_string(&entries).map_err(|e| e.to_string())?,
        )
        .replace("{{NOTE}}", note)
        .replace("{{START}}", &start.to_string());
    let mut file = File::create_new(out.join("index.html")).map_err(|e| e.to_string())?;
    file.write_all(html.as_bytes()).map_err(|e| e.to_string())
}

const PAGE: &str = r#"<!doctype html>
<html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>MapWeave · 地图画对照</title>
<style>
*{box-sizing:border-box}body{background:#15181d;color:#f3f5f7;font:15px/1.6 system-ui,sans-serif;margin:auto;padding:2.4vw}
header,section,aside{display:flex;align-items:center;justify-content:space-between;gap:10px}
h1{font-size:21px;font-weight:600;margin:0}h1 span,a{color:#95e3c8}header{margin-bottom:20px}
select{color:inherit;background:#252b33;border:1px solid #414955;border-radius:5px;font:inherit;padding:5px}
section{align-items:start;gap:16px}article{flex:1;min-width:0}aside{margin-bottom:10px}
figure{margin:0;background:#0e1115;height:64vh;overflow:auto;display:flex}
img{margin:auto;flex:none;image-rendering:pixelated}p{max-width:88ch;color:#bbc4d0;font-size:14px}
@media(max-width:760px){section{display:block}figure{height:34vh}article{margin-bottom:16px}header{flex-wrap:wrap}}
</style>
<header><h1><span>MapWeave</span>　地图画对照</h1><label>显示比例　
<select id="zoom"><option value="0">适应窗口</option><option value="1">地图 1×</option><option value="2">地图 2×</option><option value="4">地图 4×</option><option value="8">地图 8×</option></select></label></header>
<section></section>
<p>两侧可独立切换视图。放大后滚动以同步查看局部，点击尺寸可打开 PNG 原图。地图 1× 将一个地图像素显示为一个网页像素。</p>
<p>{{NOTE}}</p>
<script>
const views={{DATA}}, zoom=document.querySelector('#zoom'), panels=[];
function size(){
  const f=panels[0].box, w=views[1][2], h=views[1][3];
  const scale=+zoom.value || Math.min(f.clientWidth/w,f.clientHeight/h);
  for(const panel of panels){
    panel.img.style.width=Math.max(1,Math.floor(w*scale))+'px';
    panel.img.style.height=Math.max(1,Math.floor(h*scale))+'px';
  }
}
for(const start of [{{START}},2]){
  const a=document.createElement('article');
  a.innerHTML='<aside><select></select><a target="_blank" rel="noopener"></a></aside><figure><img></figure>';
  document.querySelector('section').append(a);
  const select=a.querySelector('select'), link=a.querySelector('a'), box=a.querySelector('figure'), img=a.querySelector('img');
  panels.push({box,img});
  views.forEach((v,i)=>select.add(new Option(v[1],i)));
  select.setAttribute('aria-label',start===2?'右侧视图':'左侧视图');
  select.onchange=()=>{
    const [url,label,w,h]=views[select.value];
    img.alt=label; img.src=url; link.href=url; link.textContent=w+' × '+h+' ↗';
  };
  select.value=start; select.onchange();
  box.onscroll=()=>{
    const other=panels.find(p=>p.box!==box).box;
    if(other.scrollLeft!==box.scrollLeft || other.scrollTop!==box.scrollTop)
      other.scrollTo(box.scrollLeft,box.scrollTop);
  };
}
zoom.onchange=size; window.onresize=size; size();
</script></html>"#;

#[cfg(test)]
mod tests {
    use super::*;
    use arachne_core::color::srgb_to_linear;

    #[test]
    fn indexed_png_round_trips_every_game_color() {
        let paint = Paint::new(&crate::Config::default()).unwrap();
        let bytes = paint.codes.clone();
        let indices = GrayImage::from_raw(bytes.len() as u32, 1, bytes.clone()).unwrap();
        let mut file = Vec::new();
        indexed_map(&mut file, &indices, &paint.colors).unwrap();
        let decoded = image::load_from_memory(&file).unwrap().into_rgb8();
        for (pixel, &code) in decoded.pixels().zip(&bytes) {
            assert_eq!(pixel.0, paint.colors[code as usize].rgb);
        }
        let mut reader = png::Decoder::new(std::io::Cursor::new(file))
            .read_info()
            .unwrap();
        let mut raw = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut raw).unwrap();
        assert_eq!(info.color_type, png::ColorType::Indexed);
        assert_eq!(&raw[..info.buffer_size()], &bytes);
    }

    #[test]
    fn streaming_detail_pages_include_edges_north_row_and_depth() {
        use crate::solve::{Cell, Column};
        let cols: Vec<Column> = (0..129)
            .map(|x| {
                (0..257)
                    .map(|z| Cell {
                        code: 48 + (x % 3) as u8,
                        y: (z + 10) as u16,
                    })
                    .collect()
            })
            .collect();
        let mut data = Vec::new();
        detail(&mut data, &cols).unwrap();
        assert_eq!(data.len(), 2 * 3 * 65536);
        for z in 0..384 {
            for x in 0..256 {
                let page = z / 128 * 2 + x / 128;
                let offset = page * 65536 + ((z % 128) * 128 + x % 128) * 4;
                let px = &data[offset..offset + 4];
                if x >= 129 || z >= 257 {
                    assert_eq!(px, &[0; 4]);
                } else {
                    assert_eq!(u16::from_le_bytes([px[0], px[1]]) as usize, z + 10);
                    assert_eq!(px[2], 48 + (x % 3) as u8);
                    assert_eq!(px[3], if z == 0 { 1 } else { [10, 5, 1][x % 3] });
                }
            }
        }
    }

    #[test]
    fn opponent_inverse_and_framed_constant() {
        for rgb in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [35, 98, 111]] {
            assert_eq!(
                linear_to_srgb(from_opponent(opponent_of(srgb_to_linear(rgb)))),
                rgb
            );
        }
        let img = GrayImage::new(5, 3);
        let mut colors = [Color::default(); 256];
        colors[0].lin = srgb_to_linear([85, 129, 201]);
        let channel = planes(&img, &colors, 2, 3, 2);
        let seen = distance_view(&channel, 3, 2, 2, 5.0);
        assert!(seen.pixels().all(|p| p.0 == [85, 129, 201]));
    }
}
