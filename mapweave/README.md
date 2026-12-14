# MapWeave Studio 0.7.0 · Minecraft Java 26.1.2 立体地图画

Rust 核心，Windows x64 便携版。使用 GPL-3.0-only 许可。输入 W×H 图片，1:1 输出 W×H 个地图像素，1:4 输出 2W×2H 个地图像素。两个模式均保留原始画幅，不插值、不裁切、不自动填满最后一张地图。

[下载 Windows 便携版](https://github.com/Eldon27232/MapWeave/releases/download/v0.7.0/MapWeave-Studio-0.7.0-win-x64.zip) · [安装与建造](#桌面版) · [命令行](#命令行) · [识别模板](#地图识别模板) · [算法与历史对照](ALGORITHM.md)

## 0.7 新增

- **高质量 1:4。** 在原有配方上补充步长 1/256 的 OKLab 细索引。初排和三轮 CDBS 共用候选表，针对暗部和过渡色追加邻格配方；保持三轮搜索、空间滤波核和限高约束。没有改动原版的 183 个显示色。
- **投影整理。** 颜色确定后收紧高度余量。仅当 32×32 分区的包围体积总量变小、相邻列总高差不增加时才采用新布局，并再次逐格验证实际色号。每幅地图仍有完整像素与连续南北坡面。
- **分格检查。** 按 G，输入从 1 开始的行和列。移动指针查看投影坐标、材料和地图色码，左击锁定或解锁，右击居中锁定。切换到三维查看这一带的坡面和含水列。
- **材料与备货。** 点击底栏方块数，按名称或 ID 筛选，输入额外备货百分比，查看各材料的组、盒和箱盒数量。单独装盒，不跨材料凑整。可复制筛选后的表格；额外备货不改变投影和原始导出清单。
- **导出。** 按材料并行写分片；地图像素按原版色码的无损 PNG 索引存储。新增三张可以直接交给施工人员的 CSV，见下表。

## 桌面版

完整解压，双击 **MapWeave-Studio.exe**。保留同目录的 mapweave.exe、DLL 和 ui 文件夹。适用于 Windows 10 / 11 x64，需要 .NET Framework 4.8 和 Microsoft Edge WebView2 Runtime。程序使用本机窗口与 Rust 引擎，无需启动 HTTP 服务。

**1:4 高质量模式默认采用自适应 CDBS**。请从原图重新生成。在高级设置中填写观看距离，默认综合 1、4、10 格。只填写一个距离时，实际地图会专门按这个尺度求解。1:1 和快速模式不使用此求解器。

- [在本地重建六栏对照](verify/ablation/run.ps1)，可以切换 0.4 与 0.5 两套基线。前五栏依次保留 100%、50%、25%、10% 和 0% 的 CDBS 平滑惩罚。末栏显示当前自适应方案。各栏同步缩放。项目附带的历史 CSV 仍为当时的对照数据。
- [逐色报告](verify/highlights/report.html)列出 12 色的单点、64×64 色块、四个子像素、初排与终图、每项损失和候选准入条件。[方法与实测](ALGORITHM.md)给出色差与纹理代价。
- 混色针对一个或多个观看距离优化，近看可能出现更明显的明暗颗粒。建议同时检查地图原像素、线性混色与实际游戏效果。

1. 初次打开可直接查看[富士暮色示例](ui/demo/original.png)，切到「三维结构」查看立体阶梯。点击「打开图片」或拖入本地图片，右侧选择采样模式、高度和精度。点击材料色条选择方块、设置单价，点击高级设置调整成本权重、线程和距离。
2. 点击「生成地图画」。选择「两种」时可切换 1:1 和 1:4 结果。「对比」显示原图滑动分隔线，网格按钮标出 128 格地图边界。点击底部方块数可查看材料统计。标为「示例已就绪」时底栏后端为样例生成时所用后端。
3. 「三维结构」按求解后的真实坐标和水深显示方块，颜色取自地图色。左键拖动旋转，右键平移，滚轮缩放，双击复位。右上角滑杆隐藏指定 Y 以上的方块。斜视时能看到悬空方块之间的间隙。超大地图的概览会标明抽样步长。放大后按可见范围自动读取逐列数据；左下角标明当前精度。三维缓存不会改变投影。
4. **点击「导出投影」保存到本地。** 可保存当前投影和同名识别模板，或给新文件夹取名，导出全部投影、模板、CSV 和对照预览。桌面版生成结果在临时目录中，换图、再次生成或关闭前请先导出。导出文件夹内的静态 index.html 提供二维预览，三维查看需在桌面版中进行。

快捷键为 Ctrl+O 打开图片、Ctrl+Enter 生成、Ctrl+S 导出、F 切换专注视图、C 对比、G 分格、[ / ] 翻到相邻地图、0 复位、1 实际像素、F1 帮助。桌面版首次运行默认 1:4，命令行入口继续使用 settings.json。

## 先试一张地图

1. 解压整个文件夹，打开 [样例对比](sample/index.html)。左侧默认显示传统 1:1，右侧显示 1:4 的线性混色结果。下拉菜单可切换原图、地图像素以及距地图墙 1、4、10 格的模拟效果。
2. 在投影模组中加载 [1:4 完整样例](sample/1x4/full.litematic)。它的 128×128 像素刚好占一张主世界 0 级地图，投影尺寸为 X=128、Y=32、Z=129。
3. **投影原点可设为 X=-64、Y=100、Z=-65**，前提是当地空旷且不会积雪。北侧多出的一排是高度参考，画面第一格在 (-64, -64)。不要旋转或镜像。铺完后在图内开一张未放大的地图，走遍画面更新，再装入展示框观察。

## 桌面设置与材料配置

桌面版自动记住生成参数、已应用的材料和高级设置，以及预览模式、分格、对比和观看距离。数据保存在当前 Windows 用户的 `%LOCALAPPDATA%\MapWeave\WebView2` 本地存储中。右侧「重置」恢复并保存默认生成参数。原图和生成结果不会随设置恢复，关闭前请导出所需结果。

在「可用材料」中点「导出配置」，将当前列表的勾选、单价和成本权重保存成 JSON，搜索和分类不会缩小导出范围。点「导入配置」后可以检查或修改，点「应用材料」生效，取消则保留原设置。单价允许 0 到 1,000,000,000，默认 1，支持小数。底部同时显示已选材料的实际单价区间。

配置使用 `allow` 方块 ID 列表、`costs` 自定义单价表和 `cost_weight` 成本权重。也可导入原有 `settings.json` 中的材料字段，包括 `exclude`，不会改变其他生成参数。筛选后的材料可以批量改价或更改启用状态。

## 投影导出

选中「按材料拆分投影」并导出整个文件夹。完整投影保留为 `full.litematic`。每种材料按实际 XZ 范围分片，单片最多 1920×1080 格，边界包含北侧辅助行占用的位置。未超限时仍为一个 `材料名.litematic`。只在窗口内存在方块时才写文件。

**所有分片填写同一个全局放置原点，包括 Y。** 文件名如 `emerald_block__x22_z1.litematic` 的坐标表示分片窗口起点。方块偏移已写入区域的 Position，无需再加到放置坐标上。分片的实际外框随内容裁紧，原点可以在外框之外。原有北侧辅助行仍在 Z=0，原图第一行在 Z=1。

[逐片坐标、尺寸和数量](verify/sparse/files.csv) · [自适应分区及离线验证](ALGORITHM.md)

### 各张清单如何使用

| 文件 | 坐标与数量 |
| --- | --- |
| [tiles.csv](ui/demo/tiles.csv) | 每张地图一行。行列从 1 开始；`x,z` 是该张左上角在投影内的坐标，首格 (0,1)。宽高不包括越界补位。有效像素数按透明度掩码计算。首排地图的方块用量同时计入北侧辅助行，不会重复计入下一排。 |
| [materials.csv](ui/demo/materials.csv) | 按方块 ID 和精确状态列出实际用量，含辅助行与每层含水树叶。 |
| [supplies.csv](ui/demo/supplies.csv) | 以 64 个一组、27 组一盒计。stacks、shulkers 分别向上取整；full_shulkers、loose_stacks、loose_items 为整盒及余量。无额外备货百分比。 |
| [slices.csv](ui/demo/slices.csv) | 仅启用拆分时生成。包含每个分片的相对路径、数量与裁紧后的边界。x/y/z 是第一格在完整投影中的偏移，不是新的放置原点。 |

`report.json` 中的 `relief.before/after` 提供整理前后高度、分区包围体积和相邻高差总量。它们是几何指标，不等同于磁盘大小、加载内存或施工工时。

## 使用原批处理或命令行入口

**双击“生成地图画.cmd”选图**，也可把一张图片拖到该文件上。它读取同目录的 [settings.json](settings.json)，默认输出两种模式和按材料拆分的投影。输出放在图片旁的“文件名-MapWeave”目录，再次运行会加数字后缀。打开其中的 index.html 可同步缩放和滚动两侧预览。只要 1:4 完整投影和预览时，也可直接把图片拖到 mapweave.exe 上。

输入支持 PNG、JPEG、BMP、WebP。按 sRGB 解释，透明部分在线性光下合成到白底。请提前把带特殊色彩配置的图片转换为 sRGB 并校正方向。图像、设置和结果均留在本机。运行预编译版无需 Rust、Java 或 Vulkan SDK。

### 命令行

在程序目录用 PowerShell 运行。直接执行 exe 不会自动读取 settings.json，需显式传入 --config。显式指定的 --out 必须为空或不存在。

```powershell
.\mapweave.exe "D:\art\landscape.png" --config settings.json
.\mapweave.exe "D:\art\landscape.png" --mode 1:4 --quality high --height 48 --backend vulkan --split --out "D:\art\v1"
.\mapweave.exe "D:\art\landscape.png" --mode 1:4 --quality fast --backend cpu
.\mapweave.exe "D:\art\landscape.png" --mode both --backend cpu --exclude oak_leaves --accuracy 0.60
.\mapweave.exe --demo --allow white_wool,black_wool,light_gray_wool --height 8 --split
.\mapweave.exe --demo --cost gold_block=40 --cost emerald_block=50 --cost oak_leaves=3 --cost-weight 1
```

| settings.json 字段 | 含义 |
|---|---|
| mode | 1:1、1:4 或 both。命令行默认 1:4 |
| quality | high 默认，蓝噪声初始化后进行三轮跨组 CDBS。fast 仅做蓝噪声与双列高度搜索。仅用于 1:4 |
| height | 整体最大层数，含北侧参考行和水柱。1 为单层，默认 32。可填 1–384。启用水色时最多使用 382 层，为世界底部的水深扫描留出余量 |
| accuracy | 0 到 1，默认 0.70。自适应模式调高会加强单组色准约束。快速和旧版消融模式还会改变反差阈值 |
| allow、exclude | 材料 ID 字符串数组。allow 为空可使用清单全部材料，exclude 优先。可带 minecraft: 前缀。仅接受 [113 种已核对方块](materials.txt) |
| costs | 每个方块的相对成本，默认为 1。例如 `{"gold_block":40,"oak_leaves":3}`。同基色先取成本最低材料，同价取清单第一项 |
| cost_weight | 默认 0。调高后更偏向省料。每个地图位置的成本项为 0.0001 × 权重 ×（单块成本 × 所需块数 − 最低单块成本）。水色额外计算整柱，四格取平均 |
| backend | auto 优先 Vulkan，设备不可用时退回 CPU。cpu 强制 CPU，vulkan 在 1:4 预计算失败时明确报错。GPU 用于双颜色近邻表，四颜色索引、限高和 CDBS 用多线程 CPU。1:1 使用 CPU |
| threads | 0 自动，也可指定正整数。限制 CPU 并行线程数 |
| split | true 额外输出 split 子目录。每种材料独立分片，每片 X ≤ 1920、Z ≤ 1080，Y 保持原始高度 |
| distances | 观看距离数组，按格计。高质量 1:4 同时用于求解和距离图。设为 [] 或 --distances none 时不输出距离图，求解使用默认的 1、4、10 格 |
| ablate | 默认不设置。整数 0–100，复现 0.5 的固定初排、候选和硬约束，并将 CDBS 平滑惩罚缩放到指定百分比 |
| baseline04 | 默认 false。配合 ablate 使用 0.4 基线。命令行传 --baseline04 开启 |

### 输出与实际搭建

- 每个模式目录有 full.litematic、full.mwtemplate、materials.csv、report.json、index.html、original.png、map.png、mixed.png 和距离图。map.png 表示游戏规则下预测的逐格颜色。mixed.png 在线性 RGB 中对各组采样后转回 sRGB，尺寸与原图一致。report.json 记录模板信息、色差、用水量、高度、验证及分阶段耗时。
- 主世界、0 级地图、+X 向东、+Z 向南。通用原点为 X=128m−64、Z=128n−65，m、n 为整数。原点 Y 按场地选择，保证整个作品在建造范围内，顶面上方无其他地图可见方块。建议选无雪环境，底层下方至少两格干燥空气。普通悬空方块可用临时脚手架搭建。多个相邻地图共享连续坡面，仅最北侧多一排。
- 一张地图对应 1:4 的 64×64 原图，或 1:1 的 128×128 原图。需要正好铺满展示墙时，请让输入宽、高均为对应尺寸的整倍数。否则末张地图画面之外仍显示当地地形。
- **水色使用含水橡树树叶**。先放持久橡树树叶，再逐格用水桶注水，浅、中、深色分别需要 1、5、10 层。材料表的 oak_leaves 数量也是需含水的格数，不代表消耗同样数量的水桶。干燥云杉树叶用于绿色。每组始终是四个水平位置，深水会增加垂直方块。无需注水时将 oak_leaves 加入 exclude，会少三个蓝色。建造后请检查含水属性，有些打印工具只放置干树叶。
- 所有 split 投影共用原点。若以粘贴方式叠放，务必忽略空气，避免清掉已放置的其他材料。文件内部按稀疏度切分三维区域，无纯空气锚点。
- 超大作品可生成文件。客户端加载、渲染及实地建造仍受内存、投影模组和场地限制。超出 32 位总容积时用 Long 保存统计，部分读取器可能不显示该字段。

## 地图识别模板

桌面和命令行生成时，每个模式会在 `full.litematic` 旁生成一份整幅画作的 `full.mwtemplate`。单独另存投影时，模板随投影改为同一文件名前缀。按材料或空间拆分不切分模板。生成一次分配一个随机 128 位画作 ID，两种模式共用该 ID，重新生成会获得新 ID。名称取输入文件名去掉最后一个扩展名。可在 `report.json` 的 `template` 字段查看 ID、名称、规格和格式版本。

颜色来自投影使用的最终方块列。写出前逐格回放高度差、水深和奇偶位置，明暗不符就中止。掩码按原图设计范围和白底合成前的透明度确定。完全透明处的投影仍按原流程生成，颜色矩阵保留投影实际编号，掩码置 0。半透明和不透明像素均有效，包括画内的灰色和白色。末张地图超出画幅的部分用编号 0 占位，掩码置 0，实际游戏中这些格子可能来自当地地形。北侧辅助行只参与计算明暗。

### MWTemplate v1 二进制布局

整数均为小端序。固定文件头 76 字节，其后是名称和逐张地图记录。示例见[富士暮色的 6×4 张地图](ui/demo/full.mwtemplate)。

| 字节偏移 | 数据 | 含义 |
| --- | --- | --- |
| 0 | 8 字节 | ASCII `MWTMPL` 后接两个零字节 |
| 8 | 4 × u16 | 格式版本 1、地图边长 128、单轴倍率 N、MW 编号 N²。例如 1:4 对应 2 和 4 |
| 16 | 16 字节 | 画作 ID，按文件字节顺序写成 32 位小写十六进制字符串 |
| 32 | 6 × u32 | 原图宽、高，实际物理宽、高，地图墙列数、行数。物理尺寸不含辅助行及地图尾部补位 |
| 56 | 3 × u32 | 画面相对投影原点的 XYZ 偏移 (0, 0, 1) |
| 68 | i32 | Minecraft DataVersion，26.1.2 为 4790 |
| 72 | u32 | 名称的 UTF-8 字节数 L，随后是 L 字节名称，不带终止符 |

每张记录固定 18,448 字节。按地图行优先排列，先从西到东（+X），再从北到南（+Z）。地图行、列从 1 开始，图内坐标从 0 开始。

1. 16 字节，依次是四个 u32，分别表示行、列、该地图西北角相对投影原点的 X 和 Z。X = 128 × (列 − 1)，Z = 1 + 128 × (行 − 1)。
2. 16,384 个 u8，按 `i = z × 128 + x` 索引，值为原版 `(MapColor 基色编号 << 2) | 明暗编号`。
3. 2,048 字节有效掩码，同一索引 i 对应第 `i / 8` 字节的第 `i % 8` 位，低位在前，1 表示有效。

## 独立验证

下面的命令在本目录执行。离线回放需要已合法安装的 Minecraft Java 26.1.2（原版 jar 和依赖库）、JDK 25 和 PowerShell 7.3 以上。指定 `-Minecraft` 可更改默认目录。验证器逐个读取压缩投影区域，使用本地游戏注册表核对状态和地图颜色，检查模板、掩码、边缘补位、清单以及分片并集；不启动世界或联网。

```powershell
./verify/verify.ps1 -OutputDirectory @('./ui/demo','./sample/1x1','./sample/1x4')
node --test ui/tests/logic.test.mjs
cargo build --release --locked --manifest-path verify/metrics/Cargo.toml
./verify/ablation/run.ps1 -Out ./comparison
./verify/bench.ps1 -Image ./ui/demo/original.png -Out ./timings -Runs 3 -Split
```

用新版 Node.js 运行前端逻辑测试。指标工具和消融脚本默认分别使用各自 Cargo 工程的 release 目录；如设置了共享 `CARGO_TARGET_DIR`，请通过 `-Engine` 和 `-Metrics` 指定可执行文件。消融脚本在 Windows 生成 44 组对照，打开输出目录的 index.html 查看。基准脚本用新目录保存每次的完整结果，传入 `-Baseline` 可交替运行另一版引擎。含私人图片的目录请勿发布。

## 实现、复现与许可

蓝噪声表采用 [Christoph Peters 的 CC0 数据](vendor/blue-noise/README.md)。空间量化的径向核及自相关计算移植自 [rscolorq](https://github.com/okaneco/rscolorq)，附 [MIT 许可](vendor/rscolorq-LICENSE-MIT.txt)。对 Arachne 的 dbs.rs 开放了 autocorr 函数供本程序调用。

详见 [源码选型、算法与测试](ALGORITHM.md)。编译使用 Rust 稳定版，附带锁定依赖和已编译的 Vulkan 计算着色器。开发机所用 rustc 1.100.1，x86_64-pc-windows-gnu。构建时 Cargo 需要能取得锁定的依赖。

```powershell
cargo build --release --locked
cargo test --release --locked
cargo test --release --locked -- --include-ignored
```

最后一行还运行 Vulkan 用例与高光诊断。仅在设定 `MAPWEAVE_DIAGNOSTICS_DIR` 为一个尚不存在的目录时，才会另存高光诊断表。如修改了着色器，先用 `glslc --target-env=vulkan1.0 -fshader-stage=compute src/pairs.comp -o src/pairs.spv` 重编。Rust 使用 include_str! 嵌入材料和色盘，修改 materials.txt 后要重新构建。运行时请通过 JSON 或命令行选择材料。

使用只有 Rust 自带 MinGW 工具的 Windows GNU 环境时，若 dlltool 缺少汇编器，可在当前 PowerShell 会话设置 `$env:RUSTFLAGS='--cfg getrandom_backend="windows_legacy"'` 后运行构建命令。这是本包使用的 Windows 系统随机数后端，仅用于画作 ID。

构建桌面宿主时将 release 版 mapweave.exe 放至项目根目录，用 PowerShell 7 执行 `pwsh -File desktop/build.ps1`。脚本使用 Visual Studio 2022 的 Roslyn 编译器及 WebView2 SDK 1.0.4370.26，首次从 NuGet 获取并校验。前端位于 ui，原生宿主位于 desktop/Studio.cs。内部 --studio 选项额外输出三维预览缓存及阶段消息。WebView2 组件的许可和声明见 [LICENSE](desktop/WebView2-LICENSE.txt) 和 [NOTICE](desktop/WebView2-NOTICE.txt)。[内置图片来源](desktop/DEMO.md)。

MapWeave 以 [GPL-3.0-only](LICENSE) 提供完整应用源码和 Windows 版程序。vendor/arachne 中的 Rust 核心及数据来自 [Arachne](https://github.com/b8b7lives/arachne/tree/d4f81e86791e266aa029e09c00a2556eb37711e0)，Copyright © 2026 b8b7，GPL-3.0-only。保留了上游核心源码与测试夹具。Windows 版其他依赖的许可见 [THIRD-PARTY.txt](THIRD-PARTY.txt)。未附带 Minecraft 或模组程序。项目与 Mojang、微软无隶属关系。
