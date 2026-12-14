# 原始像素诊断：1:1、1:4、1:9

这个独立工具只读生成目录中的 original.png、map.png 和 mixed.png。它从 map.png 重新计算每个 1×1、2×2 或 3×3 组的线性 RGB 均值，按 sRGB 八位编码后逐像素核对 mixed.png。任一组不匹配即终止。统计不读取距离图，不修改输出。它复用主程序现有的 Arachne 颜色转换和 image 解码库，不要求安装 Python。

`mapweave-metrics image <生成目录>` 自动从宽高确定倍率，要求两个方向的整倍数一致。64×64 的频谱窗口以物理地图像素为单位，1:9 的窗口边界可能落在 3×3 跨图组内部，这是正常的。下方的预设批量脚本仍为 1:4 历史复验，跨倍率不要把格数增加本身当成算法改善。

## 复现

在项目根目录使用 Rust 和 PowerShell 7 执行。命令中的输出目录需要尚不存在。若 Cargo 使用自定义 CARGO_TARGET_DIR，请给脚本传入 -Tool 指向编译后的 mapweave-metrics.exe。

```powershell
cargo build --locked --release --manifest-path verify/metrics/Cargo.toml
cargo test --locked --release --manifest-path verify/metrics/Cargo.toml
foreach ($q in 'fast','high') {
  & ./verify/metrics/run.ps1 -Out "test-$q" -Quality $q | Format-Table -AutoSize
}
```

如另有 0.2 版可执行文件，使用 `-Quality legacy -Engine '路径/旧版.exe'` 检测旧版。默认后端为 cpu，可显式传入 `-Backend vulkan`。脚本固定 1:4、高度 32 层、精度 0.70、全色盘、成本权重 0，仅为节省测试时间不生成距离图。输出目录中的 metrics.json 含原图哈希和未取整读数。比较时请核对输入、材料和参数一致。

每组测量都使用相同的 256×256 程序化诊断图和 ui/demo/original.png。诊断图每格 64×64 个原图像素。第一、二行是四种灰度和四种彩色平场（flat）。第三行是斜向中性和有色渐变（ramp）。第四行包含斜界、细线、分频彩色条纹和单像素棋盘（detail）。image 是完整的样例图。可用 -InputImage 换成其他图像，包括尺寸不满 64 的整倍数的尾行或尾列。也可以直接运行 `./verify/metrics/target/release/mapweave-metrics.exe image ./path/to/1x4` 分析实际的 1:4 导出。

脚本还会用 `warmchart warm.png` 生成 256×192 暖色诊断图，按 `image` 命令整图评分，在 metrics.json 中单列 warm 和 warm_sha256。每格 64×64。前两行依次为橙色（245、154、109）、杏黄、金色、珊瑚、蜜桃、浅粉、米白、奶黄。第三行的四组斜向渐变分别从橙色到杏黄、金色到米白、珊瑚到浅粉、蜜桃到奶黄。

## 指标

数值后缀 x100 表示乘 100，pct 表示百分比。除增益外，下列值越低，代表对应的误差或残差越小。它们不是视觉验收标准。

| 字段 | 定义 |
|---|---|
| oklab_mean | 每个原图像素与其 2×2 线性 RGB 均值之间的 OKLab 欧氏距离，取算术平均。计算使用浮点均值，未经过预览 PNG 量化 |
| oklab_p50、oklab_p90、oklab_p99 | 所有实际像素组的色差分位数，升序排列后取从零开始的 floor(像素组数 × p) 位置。保存每组一个 f32，未插值 |
| spectrum_windows | 实际参与频谱计算的完整 64×64 物理窗口数量。没有完整窗口时频谱字段为 null |
| chip_L_range_mean、chip_L_range_gt20 | 每组内四个方块的 OKLab L 最大值减最小值。分别报告平均跨度和跨度超过 0.20 的组所占比例 |
| adjacent_L_jump_gt15 | 地图像素与其所属原图像素的 OKLab L 之差构成残差场。水平、垂直相邻残差差值的绝对值超过 0.15 的邻接对占比。扣除原图边缘的真实亮度变化 |
| peak_non_dc | 线性亮度 Y 误差的局部频谱非零频率最大模值。每个 64×64 地图像素窗口独立取峰后求平均，避免不同区域错相抵消 |
| checker_period2、stripe_period2 | 上述局部谱中频点 (32,32) 的幅度，及 (32,0)、(0,32) 两者的较大幅度。对应 2 格对角棋盘和水平、竖直条纹 |
| stripe_period8_or_16 | 上述局部谱中两轴 8 和 16 格周期的最大幅度。用于观察条带分界或平铺残留 |
| low_frequency_ab_rms、low_frequency_L_rms | 分别对原图 8×8、对应的地图 16×16 位置做线性光空间均值，再转 OKLab。色度误差向量长度及亮度误差的均方根。只用于测量大尺度偏差 |
| edge_gain | 输出与原图相邻像素的 OKLab 梯度点积总和除以原图梯度平方和，理想值为 1。明显低于 1 表示原图边缘方向上的对比度衰减。输出取 2×2 线性平均后转 OKLab |
| edge_rmse、edge_count | 输出与原图梯度向量之差的均方根及邻接对数量。和 edge_gain 一样，只取原图 OKLab 梯度长度 ≥ 0.06 的水平、垂直邻接对。没有样本时增益及误差为 null |

Y = 0.2126729 R + 0.7151522 G + 0.0721750 B，RGB 为线性光。每个实际地图像素减去其所属原图像素的 Y 后形成残差。频谱分析使用不重叠的 64×64 地图像素窗口，减去窗口均值，乘以两个轴的周期 Hann 窗后求离散傅里叶变换。模值按窗权重之和归一化，未做单边倍增，也未除以剩余噪声功率。恒定偏色须另看低频指标。所有邻接统计都排除跨 64×64 原图块边界的邻接对，避免诊断图分区边框混入。

末张地图未铺满时，实际像素组都进入均色核对、色差、亮度跨度、邻域与低频统计。最右和最下的不足 8×8 低频块按实际像素数加权。频谱只使用完整的 64×64 物理窗口，不给尾部人工补色。

周期 2 的两个频点读数不能反映所有迷宫纹。局部最大谱峰也会响应真实的低频偏差。判断纹理时应分开看平场、渐变、细节和样例，结合 map.png 原尺寸检查。
