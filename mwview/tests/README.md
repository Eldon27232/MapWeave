# MWView 集成验证

只在隔离目录使用测试 JAR；不要放进日常游戏或现有服务端。需要 JDK 25、PowerShell 7、[构建说明](../README.md#构建与验证)中的 `$deps` 和 `$mc`。以下命令均从 `mwview` 目录运行。

## Fabric 专用服务器

`$server` 为解包后的 Minecraft 服务端 JAR，`$serverCp` 包含服务端运行库、ASM 和 Mixin。另备匹配版本的 Fabric GameTest API v1。每次运行创建一个独立目录，写入测试世界、日志与 XML 报告，不需要真实玩家或外部连接。

    $mod = "./build/MWView-1.4.0+mc$mc.jar"
    $srv = @{ServerJar=$server; LibraryClasspath=$serverCp; FabricLoader=$loader;
             FabricApi=$api; GameTestApi=$gameTestApi; ModJar=$mod}
    $scenarios = @('basic','unmodded')
    if ($mc -eq '26.1.2') { $scenarios += 'connected','conflict' }
    foreach ($case in $scenarios) {
        ./tests/integration/RunServerTests.ps1 @srv -Test $case
    }

- `basic`：原版展示框、地图内容和元数据保留。
- `unmodded`：未声明支持 MWView 通道的连接不会收到 MWView 包。
- `connected`：实际卸载重载、拆分合并、改名、换图、方向、比较器、玩家离开与晚加入、原版脏区更新和支撑丢失。
- `conflict`：模拟第三方 Mixin 改写支撑检测，验证只让出冲突项。后两组仅适用于含额外服务端优化的 26.1.2。

## Fabric 客户端

另备与游戏版本匹配的 Fabric Client GameTest API v1，路径设为 `$clientGameTestApi`。每次选一个场景，打包后脚本输出测试 JAR 的路径：

    $case = 'frames'
    ./tests/integration/BuildClientTests.ps1 @deps -ClientGameTestApi $clientGameTestApi -ModJar $mod -Test $case

在新的 Fabric 测试实例装入该测试 JAR、MWView、Fabric API 和 Client GameTest API。设置 JVM 参数 `-Dfabric.client.gametest=true -Dfabric.client.gametest.modid=mwviewcheck`。选择已配置 Vulkan 的客户端时可加 `-Dcheck.vulkan=true` 检查当前后端；此参数不切换后端。测试会创建临时单机世界或执行离屏读回。检查客户端退出状态与日志中的 `VERIFY` 行。

| 场景 | 检查内容 |
| --- | --- |
| frames | 4 张 MW4、6 张 MW9、2 个普通框，验证内容、旋转、增量编辑与三种命令 |
| single | 同上，但通过测试 Mixin 停用集成服的伴随协议，需另加 `-Dcheck.nopeer=true` |
| large | 40 × 23 整墙，920 张全部驻留后继续提交且至少 40 tick 不新增上传 |
| disconnect | 两次建立 920 图世界，异步触发本模组的断连回调，检查线程隔离、旧连接的迟到回调和切换模式后立即退出 |
| gpu | 按目标 JAR 读取生产片元着色器，为 26.1.2（Blaze3D）或 26.3（RenderPearl）选择读回适配器。测试共享与独立图集、空洞、角点、更新、跨图混色与采样足迹 |

GPU 读回只在测试模组中执行。另加 `-Dmwtest.demo=<mapweave/ui/demo 的绝对路径>` 会读取仓库内的《富士暮色》，核对 `structure.bin`、`full.mwtemplate`、`mixed.png` 和实际 GPU 图集的 0、1 两级。可选的 `-Dmwtest.timestamps=true` 仅适用于 26.1.2 的 Polydium 1.4.39 时间戳探针。26.3 原生 Vulkan 支持图集读回，不支持这个时间戳探针。

两版的 1.4.0 发行 JAR 都在 RX 7800 XT Vulkan 客户端通过了这套测试。《富士暮色》393,216 个原始格和 98,304 个混色点与参考图逐点相同。每版另有 3,931,920 个合成采样点，共享与独立图集一致，与 CPU 参考的最大通道差为 1 个 8 位色阶。读回的是相机与场景光照之前的贴图，不代表最终截图也逐点相同。

## 1.4.0：地图核对

`./build.ps1 @deps -MinecraftVersion $mc -RunTests -Wall -MapWeaveRoot ../mapweave` 会执行 [ProofTest](sampling/ProofTest.java)。覆盖模板长度和坐标、无效色号、边缘掩码、手持图歧义、未同步格、按图名首个差异、跨四张地图的九格取色，并核对内置示例的 24 张地图。额外传入 `-ReferenceDirectory` 可对照 Studio 新生成的 1:4 或 1:9 输出。

实机验收可在测试世界中使用 [Studio 示例](../../mapweave/ui/demo)：

1. 将 `full.mwtemplate` 另存为游戏实例的 `config/mwview/templates/fuji.mwtemplate`。在主世界按原点对齐规则放置完整投影，或至少覆盖第 2 行第 4 列及其北侧明暗参考。走完这张 0 级地图。
2. 主手持图执行 `/mwview locate fuji`，应唯一匹配 `MW4:fuji:2-4`。查验不会替玩家改名。
3. 按行列命名并挂入展示框。`/mwview pixel 227 109 fuji` 读取四格源色，混色应为 `#FFD88F79`。`/mwview check fuji` 只核对已加载的内容，未加载的不应显示为通过。
4. 在 24 张均同步、图名正确且内容未变时，预期为 393,216 格，差异 0。若要验证部分完成状态，离开可见范围或只挂一部分图，在待同步期间检查“未确认”计数。
5. 将 MWView 从另一个隔离客户端中移除；不载入任何原图和模板，仍应看到完整地图画。比较同一视位的近景与退镜，不能用 raw 代替真实未安装的对照。见[两组实拍](../../docs/benchmarks.md)。

## 1.3.0 验证范围

26.1.2 以 Sodium 0.9.2 + Polydium 1.4.39 的 Vulkan 后端验证，26.3 使用原生 Vulkan。两版均实测了有伴随协议的单机客户端和独立 Fabric 服务端。MW9 修改单个内点后仅新增 1 次上传，右下角修改新增 4 次。26.1.2 另测了客户端单装、920 张整墙、受限纹理页、CPU 生成与 GPU 读回。屏幕像素还受视角、UV 舍入和场景光照影响，不能用纹理一致推断所有视角截图逐像素相同。没有验证所有第三方着色器、驱动和模组组合。
