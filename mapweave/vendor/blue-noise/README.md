# 蓝噪声等级数据

`ranks.bin` 来自 Christoph Peters 公开的 [Void-and-Cluster 数据库](https://momentsingraphics.de/BlueNoise.html)。[算法源码](https://github.com/MomentsInGraphics/BlueNoise) 和[原始数据包](https://momentsingraphics.de/Media/BlueNoise/FreeBlueNoiseTextures.zip) 均采用 CC0-1.0。这里保留了数据包中的 LICENSE.txt 和 COPYING.txt。

复现时依次取 N 为 64、256，各自按 i 为 0、1、2、3 的顺序，读取 `Data/{N}_{N}/HDR_L_{i}.png`。将每张单通道 16 位 PNG 按行解码，不做色彩转换。每个数值除以 `65536 / (N*N)`，按无符号 16 位小端序连续写入。每张表各包含一次从 0 到 N²−1 的所有整数，无额外文件头。

- ZIP SHA-256 `4279ad66ec851a8cbf37025816ef5187bf1c1c001d46afb8edfa6d3c8e44c644`
- ranks.bin SHA-256 `7f090c1452db7f80f847bd973e2f8fac00a029a92d38cea3451ca0ce9df01f60`

`src/blue.rs` 用 256² 表生成初始化等级，用 64² 表的反排列生成搜索次序。散列只选择等级表、方向、相位和等级内的细分值。相邻大块使用错开的拼接位置，单块内执行周期平移、旋转或反射。不同块之间不承诺严格的连续蓝噪声频谱。
