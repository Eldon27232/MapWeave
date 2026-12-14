# MapWeave

[English](README.en.md) · [下载 0.8.0](https://github.com/Eldon27232/MapWeave/releases/tag/v0.8.0) · [Studio 手册](mapweave/README.md) · [MWView 手册](mwview/README.md) · [色卡与计算](docs/colour.md) · [测试与限制](docs/benchmarks.md)

**用方块搭一幅原版地图画。没装模组的朋友也看得见。**

![末地悬岛旁的木屋，墙上二十四张地图拼出日落](docs/images/window.png)

*这扇“窗”是 24 张 0 级地图。测试世界里，23 张预先载入模板色号；太阳所在的第 2 行第 4 列，是按投影搭出局部地形后，用空地图实际画出、带回末地再挂上的。它的 16,384 格与投影预测全部一致。上图为 Minecraft Java 26.1.2、MWView 自动模式实拍。[同机位不装 MWView](docs/images/window-unfiltered.png) · [原图](mapweave/ui/demo/original.png) · [投影](mapweave/ui/demo/full.litematic)*

**MapWeave Studio** 在本机决定各处该放什么方块、放多高，导出 Litematica 投影、地图清单和材料分片。**MWView** 是可选的显示增强：在客户端拼接相邻地图的贴图，生成分级纹理，减轻远处画面的颗粒和闪动。看图不用服务器插件、资源包、原始图片或识别模板。

## 下载

| 想做什么 | 下载 | 运行环境 |
| --- | --- | --- |
| 构图、配色、预览和导出 | [Studio 0.8.0 · Windows x64](https://github.com/Eldon27232/MapWeave/releases/download/v0.8.0/MapWeave-Studio-0.8.0-win-x64.zip) | Windows 10 / 11、.NET Framework 4.8、[WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) |
| 增强显示、核对地图 | [MWView 1.4.0 · 26.1.2](https://github.com/Eldon27232/MapWeave/releases/download/v0.8.0/MWView-1.4.0%2Bmc26.1.2.jar) | Java 25、Fabric Loader ≥ 0.19.0、同版 Fabric API |
| 增强显示、核对地图 | [MWView 1.4.0 · 26.3](https://github.com/Eldon27232/MapWeave/releases/download/v0.8.0/MWView-1.4.0%2Bmc26.3.jar) | Java 25、Fabric Loader ≥ 0.19.0、同版 Fabric API |

[完整源码](https://github.com/Eldon27232/MapWeave/releases/download/v0.8.0/MapWeave-0.8.0-source.zip) · [SHA-256 校验值](https://github.com/Eldon27232/MapWeave/releases/download/v0.8.0/SHA256SUMS.txt)

Studio 的投影、方块状态和地图色以 **Java 26.1.2** 为准。JAR 按游戏版本二选一，不与旧版 MWView 或独立的 Moyufu-WallMaps 并装。

## 为什么一格变四格，甚至九格？

地图没有这片粉橘色。取示例山脊上的 (227,109)，灰白、黄褐、橙、红四格从正上方看组成一个田字，其实最高和最低相差 11 格。在线性光里按面积混合，得到 `#D88F79`，和原图 `#D78E7A` 每个通道只差 1。这是这个点的结果，不是全图保证。

| 单格 · 24 张 | 四格 · 84 张 | 九格 · 198 张 |
| --- | --- | --- |
| ![原版单格色卡](docs/images/gamut/1x1.png) | ![四格空间混色](docs/images/gamut/1x4.png) | ![九格空间混色](docs/images/gamut/1x9.png) |
| 本图 170 种 RGB | 本图 10,582 种 RGB | 本图 32,446 种 RGB |

同一张 [768×432 色卡](docs/images/gamut/rainbow.png)，限高 128，比较 Studio 的实际投影预览。**完整 183 色调色板的四格等权配方，在不考虑地形的理想条件下，去重得到 3,451,998 种不透明 RGB**。数量增加主要填补了颜色之间的空档；原版最暗、最饱和的限制仍在。[色卡、九格色数上下界和复现方法](docs/colour.md) · [为什么有些偏色消不掉](docs/limits.md)

## 先试一张地图

1. 完整解压，启动 `MapWeave-Studio.exe`。拖入 PNG、JPEG、BMP 或 WebP，按 **R** 取景。第一次建议用 **1:4 高质量**。64×64 个目标像素正好对应一张 128×128 地图。想直接试建，可下载[一张地图的样例投影](mapweave/sample/1x4/full.litematic)。
2. 选择场地限高、材料和相对成本。点「生成地图画」，按 **D** 查看色差热区和每个点实际用的方块。1:4 超高保真同时调整单点与大块区域的配色，不保证在所有观看距离都更好。1:9 让每色点占 3×3 格，比四格需要 2.25 倍的地面面积。
3. **Ctrl+S** 导出。投影原点例如 X=−64、Y=100、Z=−65。放在主世界无雪空地，不旋转、不镜像。北侧参考行决定明暗，图像第一格在 (−64,−64)。分片共用同一原点。含水树叶需逐格注水，不想用水可禁用橡树树叶。
4. 在画面内创建 0 级地图，走遍画面更新后挂进展示框。可在制图台用玻璃板锁定。最后一张地图没铺满的部分会显示当地地形。
5. 大工程按 **B** 跟踪分图施工进度、登记库存、计算还差几盒。**Ctrl+Shift+S** 保存可移植工程，重开后重新生成。工程文件包含原图及其元数据，不能替代导出投影。

![Studio 校色：单击左侧高亮区域，右侧查看误差和实际材料](docs/images/proof.png)

**暗蓝成了灰色？** 保持构图不变，打开「保留暗部色彩」再生成一次。按 **D**，在「远近对照」里点住同一处，从原生格子看到 16×16 均色。它能用稍亮的阴影换回一部分颜色，未必能同时降低总色差。[对照画面](docs/images/shadows.png) · [看实测和材料代价](docs/benchmarks.md)

| [按地图张数取景](docs/images/frame.png) | [定位施工分图](docs/images/build.png) |
| --- | --- |
| ![按墙面构图](docs/images/frame.png) | ![施工标记](docs/images/build.png) |

[查看普通预览](docs/images/studio.png) · [查看材料与备货](docs/images/supplies.png) · [更多导出和命令行选项](mapweave/README.md)

## 可选：挂好地图再检查

给相邻地图起名，例如 `MW4:fuji:1-1`、`MW4:fuji:1-2`、`MW4:fuji:2-1`。1:9 换成 `MW9`。最后一段是从 1 开始的**行-列**。同平面同朝向、共边相连的两张图即可生效，不必挂完整墙。`/mwview auto` 自动过渡，`/mwview status` 查看状态。

| 指令 | 使用场景 |
| --- | --- |
| `/mwview pixel 227 109 fuji` | 从已同步地图读取组成颜色和等面积混色值。无需模板。 |
| `/mwview locate fuji` | 手持一张 0 级地图，查它在作品中的行列。 |
| `/mwview check fuji` | 按图名核对已加载的有效区域，报告未确认的地图和第一处色号差异。 |

后两条在本地查表。把 Studio 的 `full.mwtemplate` 复制到游戏实例的 `config/mwview/templates/fuji.mwtemplate`，不会上传、改名或改世界。[安装和边界说明](mwview/README.md)

## 开发与验证

- [Studio 源码和构建](mapweave/README.md#实现复现与许可) · [算法与历史决策](mapweave/ALGORITHM.md) · [模板格式](mapweave/README.md#mwtemplate-v1-二进制布局)
- [MWView 双版本构建](mwview/README.md#构建与验证) · [集成测试](mwview/tests/README.md) · [实测结果和取舍](docs/benchmarks.md)
- 在 Windows x64 上安装 Rust、Visual Studio 2022 的 Roslyn 和 PowerShell 7.3+，从 Git 检出运行 `./scripts/package-studio.ps1`。脚本只打包已提交的源码，首次构建需要下载依赖。
- 反馈问题时请附版本、参数、复现步骤和脱敏后的报告。不要上传未获授权的图片、完整工程、世界存档或完整日志。

## 许可

[Studio 和 CLI：GPL-3.0-only](mapweave/LICENSE) · [MWView：MIT](mwview/LICENSE) · [第三方声明及素材说明](LICENSE.md)

本项目并非 Minecraft 官方产品，未获 Mojang 或 Microsoft 批准，也与两者无隶属关系。

NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
