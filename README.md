# MapWeave

[English](README.en.md) · [下载 0.7.0](https://github.com/Eldon27232/MapWeave/releases/tag/v0.7.0) · [Studio 使用手册](mapweave/README.md) · [MWView 安装](mwview/README.md) · [实测与限制](docs/benchmarks.md)

把图片搭成一幅 Minecraft 地图画。**MapWeave Studio** 决定每一格放什么、放多高，导出能实际建造的投影和材料清单。**MWView** 把相邻的命名地图作为一面墙来绘制，近看保留方块的颜色，退后再混成原图的色调。两者可以独立使用。

![富士暮色：Minecraft 中的一面 6×4 地图墙，两盏灯照在木质画廊上](docs/images/gallery.png)

*《富士暮色》· 384×256 输入，768×512 地图像素，24 张 0 级地图。上图来自 Minecraft Java 26.1.2 实机。测试世界将模板色号写入实际地图并挂入展示框，没有把 488,360 个方块的投影全部搭一遍。[示例原图](mapweave/ui/demo/original.png) · [整图投影](mapweave/ui/demo/full.litematic) · [地图模板](mapweave/ui/demo/full.mwtemplate)*

## 下载

| 想做什么 | 下载 | 运行环境 |
| --- | --- | --- |
| 设计、预览、导出地图画 | [MapWeave Studio 0.7.0 · Windows x64](https://github.com/Eldon27232/MapWeave/releases/download/v0.7.0/MapWeave-Studio-0.7.0-win-x64.zip) | Windows 10 / 11、.NET Framework 4.8、[WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) |
| 看 26.1.2 地图墙 | [MWView 1.3.0 · 26.1.2](https://github.com/Eldon27232/MapWeave/releases/download/v0.7.0/MWView-1.3.0%2Bmc26.1.2.jar) | Java 25、Fabric Loader ≥ 0.19.0、同版 Fabric API |
| 看 26.3 地图墙 | [MWView 1.3.0 · 26.3](https://github.com/Eldon27232/MapWeave/releases/download/v0.7.0/MWView-1.3.0%2Bmc26.3.jar) | Java 25、Fabric Loader ≥ 0.19.0、同版 Fabric API |

[完整源码](https://github.com/Eldon27232/MapWeave/releases/download/v0.7.0/MapWeave-0.7.0-source.zip) · [SHA-256 校验值](https://github.com/Eldon27232/MapWeave/releases/download/v0.7.0/SHA256SUMS.txt)

Studio 的投影、方块状态和地图色准以 **Java 26.1.2** 为准。两个 JAR 请按版本二选一，不能与旧版 MWView 或独立 Moyufu-WallMaps 并装。观看端不需要装 Studio；普通地图画也不需要安装 MWView 才能显示。

## 先做一张，再拼一面墙

1. **打开示例。** 完整解压 ZIP，启动 `MapWeave-Studio.exe`。先看内置示例，或拖入 PNG、JPEG、BMP、WebP。1:1 用一格表示一个原图像素；1:4 用 2×2 格混出一个像素，64×64 原图正好占一张地图。
2. **选场地与材料。** 设高度上限，禁用缺少的材料或调整成本。高质量模式把观看距离和地形坡度一起纳入选色。按 G 跳到某一张地图，点选一格可查投影坐标、方块和色号。底栏的方块数可打开备货计算。
3. **导出后再关窗口。** 建议先用 [128×128 的单张投影](mapweave/sample/1x4/full.litematic)。在主世界空地按原方向放置，原点例如 X = −64、Y = 100、Z = −65。北侧一行只用来确定明暗，画面从 (−64, −64) 开始。不要旋转、镜像；拆分的投影使用同一个原点。含水树叶需要逐格注水。
4. **更新地图。** 在画面内创建 0 级地图，走完每一块区域并确认颜色，再把地图挂进展示框。需要锁定时，可以在制图台使用玻璃板。若尺寸未铺满最后一张地图，空余区域仍会显示实际地形。
5. **可选：启用 MWView。** 1:4 画作可将相邻地图依次命名为 `MW4:fuji:1-1`、`MW4:fuji:1-2`、`MW4:fuji:2-1`……最后两位是从 1 开始的**行-列**。画作 ID 保持一致且不含冒号。同平面、同朝向、共边相连的两张起即可生效，不必先拼完整墙。用 `/mwview status` 查看状态。

![Windows 实机：Studio 分格视图，第一行到第四行共 24 张地图](docs/images/studio.png)

| 查每一列的起伏 | 按材料备货 |
| --- | --- |
| [![三维截层实机界面](docs/images/relief.png)](docs/images/relief.png) | [![材料与备货实机界面](docs/images/supplies.png)](docs/images/supplies.png) |
| 远看概览，放大后读取逐格的高度与水深。 | 按单种材料分别取整，额外备货比例不改投影。 |

## 为什么要用四格

某个橙色可能不在地图色表里，但两块浅色、一块红色和一块深色的平均值可能接近它。难点是，**指定了地图色号，还得让游戏真的画出这个颜色**。一格抬高会改变下一格的明暗；水色还受水深和坐标奇偶性影响。

Studio 在两级 OKLab 索引中找配方，结合限高搜索和三轮空间优化决定邻格。写投影前按整列回放地图规则，检查每一个色号。另一套 Java 工具可从导出的 NBT 反向核对原版方块状态与地图色，检查各分片有没有漏放或重叠。原版颜色仍有限，近看也仍能看到颗粒。

MWView 使用地图的实际色号，不需要原始图片。它能显示 MW4，也能读取已有 MW9 墙；**本版 Studio 只生成 1:1 与 1:4**。查看 `/mwview raw`、`/mwview mixed` 或 `/mwview auto` 模式的区别，见 [MWView 手册](mwview/README.md)。

## 开发与验证

- [Studio 源码和构建](mapweave/README.md#实现复现与许可) · [算法、消融与历史决策](mapweave/ALGORITHM.md) · [识别模板格式](mapweave/README.md#mwtemplate-v1-二进制布局)
- [MWView 源码和双版本构建](mwview/README.md) · [实机验证与性能数据](docs/benchmarks.md)
- 从 Git 检出构建 Windows 便携版：安装 Rust x64、Visual Studio 2022 的 Roslyn 和 PowerShell 7.3+，执行 `./scripts/package-studio.ps1`。脚本对已提交源码运行构建、测试与双模式导出检查，生成带完整 Studio 源码的 ZIP。首次构建需要联网获取依赖。
- 反馈问题时，请附版本、模式、参数、复现步骤和脱敏后的 `report.json`。不要直接上传未获授权的图片、世界存档或完整日志。可以先用内置示例复现。

## 许可

[MapWeave Studio 和 CLI：GPL-3.0-only](mapweave/LICENSE) · [MWView：MIT](mwview/LICENSE) · [第三方声明及素材说明](LICENSE.md)

本项目并非 Minecraft 官方产品，未获 Mojang 或 Microsoft 批准，也与两者无隶属关系。

NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
