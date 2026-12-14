//! Colour-managed input. Crop coordinates are in the oriented source image,
//! origin at its top-left edge. Filtering is always in linear premultiplied
//! sRGB. Only the final target is composited onto paper white.
use crate::{Artwork, number};
use arachne_core::color::{linear_to_srgb, srgb_channel_to_linear};
use image::{DynamicImage, ImageDecoder, ImageReader, RgbImage};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{f64::consts::PI, path::Path};

#[derive(Debug, Serialize, Deserialize, Clone, Copy, Default, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    #[default]
    Lanczos3,
    Nearest,
}

impl std::str::FromStr for Filter {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "lanczos3" => Ok(Self::Lanczos3),
            "nearest" => Ok(Self::Nearest),
            _ => Err("重采样仅支持 lanczos3 或 nearest".into()),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    width: u32,
    height: u32,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    #[serde(default)]
    filter: Filter,
}
impl Frame {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=32768).contains(&self.width)
            || !(1..=32768).contains(&self.height)
            || u64::from(self.width) * u64::from(self.height) > 100_000_000
        {
            return Err("目标宽高限 1–32768，最多一亿个输入像素。".into());
        }
        if ![self.x, self.y, self.w, self.h]
            .into_iter()
            .all(|n| n.is_finite() && n.abs() <= 1e8)
            || self.w < 1e-6
            || self.h < 1e-6
        {
            return Err("取景范围无效，请检查位置和大小。".into());
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
#[serde(default, deny_unknown_fields)]
pub struct Tone {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
}
impl Default for Tone {
    fn default() -> Self {
        Self {
            exposure: 0.,
            contrast: 1.,
            saturation: 1.,
        }
    }
}
impl Tone {
    pub fn validate(&self) -> Result<(), String> {
        if !(-2.0..=2.0).contains(&self.exposure)
            || !(0.5..=1.5).contains(&self.contrast)
            || !(0.0..=2.0).contains(&self.saturation)
        {
            return Err("曝光范围 -2 至 2 EV，对比度 0.5 至 1.5，饱和度 0 至 2。".into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Args {
    size: Option<(u32, u32)>,
    crop: Option<[f64; 4]>,
    pub filter: Option<Filter>,
}
impl Args {
    pub fn set_size(&mut self, s: &str) -> Result<(), String> {
        let (w, h) = s
            .split_once('x')
            .ok_or("目标尺寸格式示例：--frame 384x256")?;
        self.size = Some((number(w)?, number(h)?));
        Ok(())
    }
    pub fn set_crop(&mut self, s: &str) -> Result<(), String> {
        let v = s.split(',').map(number).collect::<Result<Vec<f64>, _>>()?;
        self.crop = Some(v.try_into().map_err(|_| "取景范围格式：--crop X,Y,W,H")?);
        Ok(())
    }
    pub fn merge(&self, dst: &mut Option<Frame>, sw: u32, sh: u32) -> Result<(), String> {
        if self.size.is_none() && self.crop.is_none() && self.filter.is_none() {
            return Ok(());
        }
        let (width, height) = self
            .size
            .or(dst.map(|f| (f.width, f.height)))
            .ok_or("--crop 和 --filter 需要 --frame")?;
        let [x, y, w, h] = self
            .crop
            .or(dst.map(|f| [f.x, f.y, f.w, f.h]))
            .unwrap_or([0., 0., sw as f64, sh as f64]);
        let filter = self.filter.or(dst.map(|f| f.filter)).unwrap_or_default();
        let frame = Frame {
            width,
            height,
            x,
            y,
            w,
            h,
            filter,
        };
        frame.validate()?;
        *dst = Some(frame);
        Ok(())
    }
}

#[derive(Serialize)]
pub struct SourceInfo {
    oriented_pixels: [u32; 2],
    exif_orientation: u8,
    color: &'static str,
}
impl SourceInfo {
    pub fn srgb(w: u32, h: u32) -> Self {
        Self {
            oriented_pixels: [w, h],
            exif_orientation: 1,
            color: "assumed-sRGB",
        }
    }
}

pub fn decode(path: &Path) -> Result<(DynamicImage, SourceInfo), String> {
    let mut reader = ImageReader::open(path)
        .map_err(|e| format!("无法读取图片 {e}"))?
        .into_decoder()
        .map_err(|e| format!("无法解码图片 {e}"))?;
    if reader.total_bytes() > 512 * 1024 * 1024 {
        return Err("解码后的图像超过 512 MiB，请先分区或缩小原图。".into());
    }
    let orientation = reader
        .orientation()
        .map_err(|e| format!("方向信息错误：{e}"))?;
    let profile = reader
        .icc_profile()
        .map_err(|e| format!("颜色配置读取失败：{e}"))?;
    let mut src = DynamicImage::from_decoder(reader).map_err(|e| format!("无法读取像素 {e}"))?;
    src.apply_orientation(orientation);
    let mut info = SourceInfo::srgb(src.width(), src.height());
    info.exif_orientation = orientation.to_exif();
    if let Some(profile) = profile {
        src = to_srgb(src, &profile)?;
        info.color = "embedded-ICC-to-sRGB";
    }
    Ok((src, info))
}

fn to_srgb(src: DynamicImage, bytes: &[u8]) -> Result<DynamicImage, String> {
    let fail = |e| format!("无法将内嵌的 ICC 配置转换为 sRGB，请先导出为 sRGB。{e}");
    let profile = ColorProfile::new_from_slice(bytes).map_err(fail)?;
    let gray = match profile.color_space {
        DataColorSpace::Rgb => false,
        DataColorSpace::Gray if !src.color().has_color() => true,
        _ => return Err("内嵌配置与解码通道不兼容。请先转换为 sRGB RGB 图片。".into()),
    };
    let layout = if gray {
        Layout::GrayAlpha
    } else {
        Layout::Rgba
    };
    let target = ColorProfile::new_srgb();
    let (w, h) = (src.width(), src.height());
    macro_rules! convert {
        ($method:ident,$rg:ident,$gr:ident,$kind:ident) => {{
            let source = if gray {
                src.$gr().into_raw()
            } else {
                src.$rg().into_raw()
            };
            let mut result = vec![0; w as usize * h as usize * 4];
            let tf = profile
                .$method(layout, &target, Layout::Rgba, TransformOptions::default())
                .map_err(fail)?;
            let stride = if gray { 2 } else { 4 };
            for (a, b) in source
                .chunks_exact(w as usize * stride)
                .zip(result.chunks_exact_mut(w as usize * 4))
            {
                tf.transform(a, b).map_err(fail)?;
                // Leave the coverage channel outside colour management.
                for (ink, out) in a.chunks_exact(stride).zip(b.chunks_exact_mut(4)) {
                    out[3] = ink[stride - 1];
                }
            }
            DynamicImage::$kind(image::ImageBuffer::from_raw(w, h, result).unwrap())
        }};
    }
    Ok(
        if src.color().bytes_per_pixel() > src.color().channel_count() {
            convert!(
                create_transform_16bit,
                into_rgba16,
                into_luma_alpha16,
                ImageRgba16
            )
        } else {
            convert!(
                create_transform_8bit,
                into_rgba8,
                into_luma_alpha8,
                ImageRgba8
            )
        },
    )
}

#[derive(Debug)]
struct Taps {
    first: usize,
    weights: Vec<f32>,
}
fn sinc(t: f64) -> f64 {
    if t.abs() < 1e-10 {
        1.
    } else {
        (PI * t).sin() / (PI * t)
    }
}

// A destination centre outside the source is real, transparent padding.
// At the image edge renormalize the in-bounds support instead of blending
// the first/last row with an imaginary white border.
fn axis(n: u32, dest: u32, start: f64, span: f64, filter: Filter) -> Result<Vec<Taps>, String> {
    let step = span / f64::from(dest);
    let k = step.max(1.);
    let mut taps = Vec::with_capacity(dest as usize);
    let mut used = 0usize;
    for i in 0..dest {
        let x = start + (i as f64 + 0.5) * step;
        if !(0.0..n as f64).contains(&x) {
            taps.push(Taps {
                first: 0,
                weights: vec![],
            });
            continue;
        }
        if filter == Filter::Nearest || (step == 1. && start.fract() == 0.) {
            taps.push(Taps {
                first: x.floor() as usize,
                weights: vec![1.],
            });
            continue;
        }
        let first = (x - 0.5 - 3. * k).ceil().max(0.) as usize;
        let last = ((x - 0.5 + 3. * k).floor() + 1.).min(n as f64) as usize;
        used += last - first;
        if used > 12_000_000 {
            return Err("取景范围过大，请先缩小原图。".into());
        }
        let mut weights: Vec<f32> = (first..last)
            .map(|j| {
                let t = (j as f64 + 0.5 - x) / k;
                (sinc(t) * sinc(t / 3.)) as f32
            })
            .collect();
        let sum = weights.iter().sum::<f32>();
        for v in &mut weights {
            *v /= sum;
        }
        taps.push(Taps { first, weights });
    }
    if taps.iter().all(|t| t.weights.is_empty()) {
        return Err("取景框没有覆盖原图，请移回画面内。".into());
    }
    Ok(taps)
}

pub fn prepare(
    src: DynamicImage,
    name: String,
    frame: Option<&Frame>,
    tone: Option<&Tone>,
) -> Result<(RgbImage, Artwork), String> {
    let (sw, sh) = (src.width(), src.height());
    if sw == 0 || sh == 0 {
        return Err("空的输入图像。".into());
    }
    if frame.is_none() && tone.is_none() && !src.color().has_alpha() {
        return Ok((src.into_rgb8(), Artwork::new(name, (sw, sh))?));
    }
    let default = Frame {
        width: sw,
        height: sh,
        x: 0.,
        y: 0.,
        w: sw as f64,
        h: sh as f64,
        filter: Filter::Nearest,
    };
    let f = frame.unwrap_or(&default);
    if frame.is_some() {
        f.validate()?;
    }
    let tune = tone.copied().unwrap_or_default();
    tune.validate()?;
    let gain = tune.exposure.exp2();
    let (w, h) = (f.width, f.height);
    let mut art = Artwork::new(name, (w, h))?;
    let has_alpha = src.color().has_alpha();
    if frame.is_none() && has_alpha {
        art.capture_alpha(&src);
    }
    let xs = axis(sw, w, f.x, f.w, f.filter)?;
    let ys = axis(sh, h, f.y, f.h, f.filter)?;
    let left = xs
        .iter()
        .filter(|s| !s.weights.is_empty())
        .map(|s| s.first)
        .min()
        .unwrap();
    let right = xs.iter().map(|s| s.first + s.weights.len()).max().unwrap();
    let direct = f.filter == Filter::Nearest
        || (sw == w && sh == h && f.x == 0. && f.y == 0. && f.w == sw as f64 && f.h == sh as f64);
    if !direct && right - left > 1_000_000 {
        return Err("横向取样范围过大，请分区处理。".into());
    }
    let lut: [f32; 256] = std::array::from_fn(|i| srgb_channel_to_linear(i as u8));
    let mut img = RgbImage::new(w, h);
    let mut coverage = vec![0u8; w as usize * h as usize];
    // Keep the alpha channel through filtering, including 16-bit PNG alpha.
    let wide = src.color().bytes_per_pixel() > src.color().channel_count();
    let (u8s, u16s) = if wide {
        (None, Some(src.into_rgba16()))
    } else {
        (Some(src.into_rgba8()), None)
    };
    let ink = |x: usize, y: usize| {
        if let Some(ref data) = u8s {
            let [r, g, b, a] = data.get_pixel(x as u32, y as u32).0;
            let a = a as f32 / 255.;
            [
                lut[r as usize] * a,
                lut[g as usize] * a,
                lut[b as usize] * a,
                a,
            ]
        } else {
            let [r, g, b, a] = u16s.as_ref().unwrap().get_pixel(x as u32, y as u32).0;
            let a = a as f32 / 65535.;
            let channel = |v: u16| {
                let f = v as f32 / 65535.;
                a * if f <= 0.04045 {
                    f / 12.92
                } else {
                    ((f + 0.055) / 1.055).powf(2.4)
                }
            };
            [channel(r), channel(g), channel(b), a]
        }
    };
    img.par_chunks_mut(w as usize * 3)
        .zip(coverage.par_chunks_mut(w as usize))
        .zip(ys.par_iter())
        .for_each_init(
            || vec![[0f32; 4]; if direct { 0 } else { right - left }],
            |buffer, ((out, mask), row)| {
                if row.weights.is_empty() {
                    out.fill(255);
                    return;
                }
                if !direct {
                    buffer.fill([0.; 4]);
                    for (j, &c) in row.weights.iter().enumerate() {
                        for (i, p) in buffer.iter_mut().enumerate() {
                            let px = ink(i + left, row.first + j);
                            for k in 0..4 {
                                p[k] += px[k] * c;
                            }
                        }
                    }
                }
                for ((col, rgb), covered) in xs.iter().zip(out.chunks_exact_mut(3)).zip(mask) {
                    if col.weights.is_empty() {
                        rgb.fill(255);
                        continue;
                    }
                    let mut px = [0.; 4];
                    if direct {
                        px = ink(col.first, row.first);
                    } else {
                        for (i, &c) in col.weights.iter().enumerate() {
                            let sample = buffer[col.first - left + i];
                            for k in 0..4 {
                                px[k] += sample[k] * c;
                            }
                        }
                    }
                    if px[3] <= 1e-7 {
                        rgb.fill(255);
                        continue;
                    }
                    *covered = 1;
                    let alpha = px[3].min(1.);
                    let color = [px[0], px[1], px[2]]
                        .map(|v| (v / px[3] * gain - 0.18) * tune.contrast + 0.18);
                    let y = color[0] * 0.2126 + color[1] * 0.7152 + color[2] * 0.0722;
                    let paper = color.map(|v| {
                        (y + (v - y) * tune.saturation).clamp(0., 1.) * alpha + (1. - alpha)
                    });
                    rgb.copy_from_slice(&linear_to_srgb(paper));
                }
            },
        );
    if frame.is_some() && coverage.contains(&0) {
        art.set_coverage(
            coverage
                .chunks(8)
                .map(|row| {
                    row.iter()
                        .enumerate()
                        .fold(0, |bits, (i, &v)| bits | (v << i))
                })
                .collect(),
        );
    }
    Ok((img, art))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, Rgba, RgbaImage};
    fn bounds(width: u32, height: u32, sw: u32, sh: u32) -> Frame {
        Frame {
            width,
            height,
            x: 0.,
            y: 0.,
            w: sw as f64,
            h: sh as f64,
            filter: Filter::Lanczos3,
        }
    }
    #[test]
    fn linear_shrink_and_transparent_edge() {
        let rgb = RgbImage::from_fn(2, 1, |x, _| Rgb([255 * x as u8; 3]));
        let f = bounds(1, 1, 2, 1);
        let (out, _) = prepare(rgb.into(), "bw".into(), Some(&f), None).unwrap();
        assert_eq!(out.get_pixel(0, 0).0, [188; 3]);
        let rgba = RgbaImage::from_fn(2, 1, |x, _| {
            if x == 0 {
                Rgba([0, 0, 255, 255])
            } else {
                Rgba([255, 0, 0, 0])
            }
        });
        let (out, _) = prepare(rgba.into(), "alpha".into(), Some(&f), None).unwrap();
        assert_eq!(out.get_pixel(0, 0).0, [188, 188, 255]);
    }
    #[test]
    fn crop_pixel_art_padding_and_tone() {
        let rgb = RgbImage::from_fn(2, 1, |x, _| Rgb([if x == 0 { 255 } else { 0 }, 0, 0]));
        let mut frame = Frame {
            x: -1.,
            filter: Filter::Nearest,
            ..bounds(6, 2, 3, 1)
        };
        let mono = Tone {
            saturation: 0.,
            ..Default::default()
        };
        let (out, _) =
            prepare(rgb.clone().into(), "test".into(), Some(&frame), Some(&mono)).unwrap();
        for (x, v) in [255, 255, 127, 127, 0, 0].into_iter().enumerate() {
            assert_eq!(out.get_pixel(x as u32, 1).0, [v; 3]);
        }
        frame.x = 7.;
        assert!(prepare(rgb.into(), "none".into(), Some(&frame), None).is_err());
        assert!(
            Tone {
                saturation: -0.1,
                ..mono
            }
            .validate()
            .is_err()
        );
        assert!(
            Frame {
                width: 32768,
                height: 32768,
                ..frame
            }
            .validate()
            .is_err()
        );
    }
    #[test]
    fn identity_preserves_every_byte() {
        let ramp = RgbImage::from_fn(256, 2, |x, y| Rgb([x as u8, 255 - x as u8, y as u8]));
        let (out, _) = prepare(
            ramp.clone().into(),
            "ramp".into(),
            Some(&bounds(256, 2, 256, 2)),
            Some(&Tone::default()),
        )
        .unwrap();
        assert_eq!(out, ramp);
    }
    #[test]
    fn p3_converts_not_relabels_and_preserves_alpha() {
        let rgba = RgbaImage::from_pixel(1, 1, Rgba([200, 105, 81, 73]));
        let profile = ColorProfile::new_display_p3().encode().unwrap();
        let rgb = to_srgb(rgba.into(), &profile).unwrap().into_rgba8();
        let [r, g, b, a] = rgb.get_pixel(0, 0).0;
        assert_eq!(a, 73);
        assert!(r > 200 && g < 105 && b < 81, "{r} {g} {b}");
        assert!(to_srgb(rgb.into(), b"not a profile").is_err());
    }
    #[test]
    fn cli_and_json_use_identical_coordinates() {
        let mut a = Args::default();
        a.set_size("64x96").unwrap();
        a.set_crop("-1.5,0.5,60.25,84").unwrap();
        a.filter = Some("nearest".parse().unwrap());
        let mut frame = None;
        a.merge(&mut frame, 320, 480).unwrap();
        let equivalent: Frame = serde_json::from_str(
            r#"{"width":64,"height":96,"x":-1.5,"y":0.5,"w":60.25,"h":84,"filter":"nearest"}"#,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(equivalent).unwrap(),
            serde_json::to_value(frame).unwrap()
        );
    }
}
