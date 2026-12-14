# MapWeave

[中文](README.md) · [Downloads and checksums](https://github.com/Eldon27232/MapWeave/releases/tag/v0.7.0) · [Measurements and limits](docs/benchmarks.md)

Build a Minecraft map mural out of real blocks. **MapWeave Studio** turns a local image into a height-constrained Litematica schematic, map-colour template and supply list. **MWView** draws connected, named maps as a wall. The two programs work independently.

![An in-game 6 by 4 mural of Mount Fuji at sunset in a wooden gallery](docs/images/gallery.png)

*24 item frames in Minecraft Java 26.1.2. The test client put the [bundled template](mapweave/ui/demo/full.mwtemplate) colours into real map items. This is a rendering test, not a claim that the entire [488,360-block schematic](mapweave/ui/demo/full.litematic) was built in the game.*

## Get started

- [Studio 0.7.0 for Windows x64](https://github.com/Eldon27232/MapWeave/releases/download/v0.7.0/MapWeave-Studio-0.7.0-win-x64.zip) requires Windows 10 or 11, .NET Framework 4.8 and [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Extract the entire folder and start `MapWeave-Studio.exe`. The desktop interface is in Simplified Chinese. You can also use the CLI below.
- Choose **one** MWView 1.3.0 jar: [26.1.2](https://github.com/Eldon27232/MapWeave/releases/download/v0.7.0/MWView-1.3.0%2Bmc26.1.2.jar) or [26.3](https://github.com/Eldon27232/MapWeave/releases/download/v0.7.0/MWView-1.3.0%2Bmc26.3.jar). Use Java 25, Fabric Loader 0.19.0 or later, and Fabric API for your game version. Do not combine with older MWView or standalone Moyufu-WallMaps. The renderer works client-side. Installing MWView on both sides also enables incremental wall sync.
- Studio targets the **26.1.2** block registry and shading rules. MWView also reads existing MW9 walls. Studio creates 1:1 and 1:4 artwork only.

### Try a single map

```powershell
./mapweave.exe --demo --size 64x64 --mode 1:4 --height 32 --out ./first-map
./mapweave.exe ./ui/demo/original.png --mode 1:4 --height 32 --split --out ./fuji
```

Use a new output directory. Each 1:4 source pixel occupies a 2×2 group of physical map pixels. A 64×64 input yields a single level-0 map. The engine searches for colours in linear light and OKLab, constrains the terrain heights and replays the map shading rules before export. It does not add custom colours to Minecraft.

1. Load `full.litematic` in a compatible schematic mod. Place it without rotation or mirroring in an open, snow-free area of the Overworld. Try X = −64, Y = 100, Z = −65. The north reference row is outside the picture. For other map boundaries use X = 128m − 64 and Z = 128n − 65 with integer m, n. Leave room above and below.
2. Every material slice uses **the same placement origin**. Do not add offsets from the filenames. Waterlog persistent oak leaves individually, or generate with `--exclude oak_leaves` to avoid water colours. `tiles.csv`, `supplies.csv` and optional `slices.csv` list the work by map, material and file.
3. Make and update unzoomed maps over the build. Lock finished maps if desired. Extra pixels on an incomplete outer tile will show the surrounding terrain.
4. For 1:4 walls, give your map items names like `MW4:fuji:1-1`, `MW4:fuji:1-2` and `MW4:fuji:2-1`. Use a common ID without colons. The suffix is **row-column**, starting at 1. Hang two or more edge-connected maps in a plane facing the same way. Check `/mwview status`; choose `/mwview auto`, `/mwview raw` or `/mwview mixed`.

![Studio showing a six-column grid over the generated wall](docs/images/studio.png)

## Build and check

From a Git checkout, run `./scripts/package-studio.ps1` in PowerShell 7.3+ on Windows x64 with Rust and Visual Studio 2022 Roslyn. This builds the committed Studio tree and packages the application with its sources. For engine-only work, run `cargo test --release --locked` and `cargo build --release --locked` inside [mapweave](mapweave/). The [independent replay checker](mapweave/verify/verify.ps1) needs a locally installed 26.1.2 client and JDK 25.

[MWView build](mwview/README.md#构建与验证) · [Integration tests](mwview/tests/README.md) · [Studio manual](mapweave/README.md) · [Algorithm and experiments](mapweave/ALGORITHM.md) · [Licensing and credits](LICENSE.md)

When reporting a bug, prefer steps using the bundled demo. Remove identifying details from logs and reports. Do not upload third-party artwork or private saved worlds.

MapWeave Studio and CLI: GPL-3.0-only. MWView: MIT. NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
