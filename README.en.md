# MapWeave

[中文](README.md) · [Downloads and checksums](https://github.com/Eldon27232/MapWeave/releases/tag/v0.8.0) · [Measurements](docs/benchmarks.md)

**Build a mural people can see with vanilla Minecraft maps.** Studio works out the blocks, their heights and the material list. MWView is an optional client-side display enhancement, not a decoder. Visitors do not need a mod, a resource pack, the original image or a template.

![Twenty-four ordinary maps framing a sunset in an End island home](docs/images/window.png)

*Minecraft Java 26.1.2, 24 level-zero maps, [same view without MWView](docs/images/window-unfiltered.png). In this test world 23 maps were initialized from the solved colours. The missing sun (row 2, column 4) was surveyed in-game over a section of the [generated terrain](mapweave/ui/demo/full.litematic). All 16,384 map cells matched. This is not a claim that the entire mural was built by hand.*

## Get the tools

- [Studio 0.8.0 for Windows x64](https://github.com/Eldon27232/MapWeave/releases/download/v0.8.0/MapWeave-Studio-0.8.0-win-x64.zip) needs Windows 10 or 11, .NET Framework 4.8 and [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Extract the entire folder and start `MapWeave-Studio.exe`. The desktop interface is in Simplified Chinese. The CLI below runs independently.
- Choose **one** MWView 1.4.0 JAR: [26.1.2](https://github.com/Eldon27232/MapWeave/releases/download/v0.8.0/MWView-1.4.0%2Bmc26.1.2.jar) or [26.3](https://github.com/Eldon27232/MapWeave/releases/download/v0.8.0/MWView-1.4.0%2Bmc26.3.jar). Install Java 25, Fabric Loader 0.19.0 or later, and the matching Fabric API. Do not combine with older MWView or standalone Moyufu-WallMaps. Server installation is optional and enables incremental wall sync.
- Studio targets the **Java 26.1.2** block registry and shading rules. The template is an optional local verification file, not the map data shown to players.

## See the trade-off

| One cell per pixel | Four cells | Nine cells |
| --- | --- | --- |
| ![Single-cell colour test](docs/images/gamut/1x1.png) | ![2 by 2 linear-light reconstruction](docs/images/gamut/1x4.png) | ![3 by 3 linear-light reconstruction](docs/images/gamut/1x9.png) |
| 24 maps · 170 RGBs | 84 maps · 10,582 RGBs | 198 maps · 32,446 RGBs |

These are **actual equal-area reconstructions** from the [same 768×432 test chart](docs/images/gamut/rainbow.png), height 128, unrestricted materials. Counts are distinct opaque RGB values in this chart, not the size of the palette. The 183 accessible vanilla colours yield **3,451,998** distinct opaque sRGB8 results in an exhaustive ideal four-cell experiment. That fills gaps between colours, not colours beyond the palette’s linear-light convex hull. Actual builds have height, water, cost and neighbour constraints. See the [experiment](docs/colour.md) and [reproducible code](mapweave/examples/gamut.rs).

Try `1:4 high` first. `1:4 ultra` balances individual 2×2 groups with larger areas, which can trade off against distant detail or require more expensive materials. `1:9` offers finer proportions, but needs 2.25 times as much land as four cells. `1:9` and `ultra` use the CPU. The older four-cell high/fast search can still use Vulkan.

## Try a single map or a wall

```powershell
./mapweave.exe --demo --size 64x64 --mode 1:4 --height 32 --out ./first-map
./mapweave.exe ./ui/demo/original.png --mode 1:4 --height 32 --exclude lapis_block,oak_leaves --backend cpu --split --out ./fuji
./mapweave.exe ./ui/demo/original.png --mode 1:9 --quality ultra --frame 128x128 --crop 64,0,256,256 --height 128 --out ./nine-maps
```

1. Use a new output directory each time. A 64×64 image at 1:4 fits exactly one 0-level map. At 1:9 the 3×3 footprints span map edges: 128×128 input pixels fill 3×3 maps.
2. Load `full.litematic` in a schematic mod. Place it without rotation or mirroring in an open, snow-free area of the Overworld. Try X = −64, Y = 100, Z = −65. The north reference row lies outside the image. For other boundaries use X = 128m − 64 and Z = 128n − 65 with integer m and n.
3. All slices share **one placement origin**, including Y. Do not add offsets from the file names. Waterlog persistent oak leaves individually or exclude `oak_leaves`. The CSV files list tiles, supplies and optional material slices.
4. Survey the terrain using unzoomed maps. Incomplete outer tiles show the surrounding terrain. Lock finished maps if desired. Hang them in item frames.
5. For the optional renderer, name adjacent maps `MW4:fuji:1-1`, `MW4:fuji:1-2`, `MW4:fuji:2-1`, etc. Use `MW9` for nine cells, a common ID and one-based row-column numbering. At least two edge-connected maps facing the same direction in one plane are enough. Try `/mwview status` and `/mwview auto`.

![Studio’s colour error heat map with a selected pixel](docs/images/proof.png)

**Dark blue turned grey?** Keep the crop unchanged and try `--shadow-detail` (「保留暗部色彩」). It can recover colour by allowing lighter shadows, at the expense of lightness accuracy. The target stays the same. In Studio, press **D** and open 「远近对照」 to [compare the same spot](docs/images/shadows.png) from individual map cells through a 16×16 area average. See the [measured trade-offs](docs/benchmarks.md) and [limits of the 183-colour palette](docs/limits.md).

In Studio, press R to frame the image, D to inspect colours, or B for build progress and stock. Ctrl+S exports the generated files; Ctrl+Shift+S saves a portable project. A project includes the original image and may retain private EXIF metadata. It does not replace a schematic export.

## Check the result in game

- `/mwview pixel 227 109 fuji` reads the synced cells for one zero-based source pixel and their equal-area linear-light average. In the bundled example the target is `#FFD78E7A` and the reconstructed sample is `#FFD88F79`. Screen colours still depend on distance and lighting.
- Copy `full.mwtemplate` to `config/mwview/templates/fuji.mwtemplate` in your instance. Run `/mwview locate fuji` while holding a fully surveyed level-zero map, or `/mwview check fuji` to compare loaded, named maps with the masked reference. Missing data is not a match. These commands do not change your world, rename items or send the template to a server.

## Build and verify

From a Git checkout, run `./scripts/package-studio.ps1` in PowerShell 7.3+ on Windows x64 with Rust and Visual Studio 2022 Roslyn. This builds the committed Studio tree, checks it and packages the application with its sources. Run `cargo test --release --locked` and `cargo build --release --locked` inside [mapweave](mapweave/) for the engine alone. The [independent replay checker](mapweave/verify/verify.ps1) needs a locally installed 26.1.2 client and JDK 25.

[MWView build](mwview/README.md#构建与验证) · [Integration tests](mwview/tests/README.md) · [Studio manual](mapweave/README.md) · [Algorithm and experiments](mapweave/ALGORITHM.md) · [Licensing and credits](LICENSE.md)

Use the bundled demo for bug reports where possible. Do not attach third-party art, private projects, saved worlds or unredacted logs.

MapWeave Studio and CLI: GPL-3.0-only. MWView: MIT. NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
