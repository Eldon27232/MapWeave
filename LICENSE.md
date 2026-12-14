# Licensing and credits

This repository contains two independent programs. Each keeps its original license. There is no requirement to install both.

| Component | License |
| --- | --- |
| [MapWeave Studio, CLI, visual interface and associated source](mapweave/) | [GPL-3.0-only](mapweave/LICENSE) |
| [MWView and its integrated WallMaps implementation](mwview/) | [MIT](mwview/LICENSE) |

The Studio packaging and optional image comparison scripts are part of MapWeave under GPL-3.0-only. The latter calls [FLIP](https://github.com/NVlabs/flip) and [NumPy](https://numpy.org/) if installed separately; neither package is included or required to use Studio. Text written for this repository and shared build documentation are also provided under GPL-3.0-only, except for third-party notices and the independently licensed MWView tree. Rights in third-party imagery, trademarks and software remain with their respective holders.

MapWeave is derived in part from [Arachne, commit d4f81e8](https://github.com/b8b7lives/arachne/tree/d4f81e86791e266aa029e09c00a2556eb37711e0), © 2026 b8b7. The GPL-3.0-only core, block data and upstream self-generated golden fixtures are included in [vendor/arachne](mapweave/vendor/arachne/). In the local adaptation, `core/src/dbs.rs` exposes the existing autocorrelation function; its computation is unchanged. The 2026-12-14 MapWeave distribution adds the solver, height reconstruction, schematic and template writers, application host and tests documented [here](mapweave/ALGORITHM.md). The portable distribution includes the corresponding MapWeave sources, build scripts, shader source and dependency lockfile.

- [rscolorq](https://github.com/okaneco/rscolorq) filter-kernel and autocorrelation work: [MIT notice](mapweave/vendor/rscolorq-LICENSE-MIT.txt).
- [Christoph Peters’ blue-noise rankings](mapweave/vendor/blue-noise/README.md): [CC0-1.0](mapweave/vendor/blue-noise/COPYING.txt).
- Windows Rust dependencies: [licenses and notices](mapweave/THIRD-PARTY.txt). Microsoft WebView2 SDK redistributables: [license](mapweave/desktop/WebView2-LICENSE.txt), [notice](mapweave/desktop/WebView2-NOTICE.txt). The WebView2 Runtime is not included.
- [Bundled example and generated data](mapweave/desktop/DEMO.md). No benchmark wallpaper, private video or saved game is packaged.
- MWView references [MapMipMapMod](https://github.com/Jalvaviel/MapMipMapMod/tree/ed2669fd5e27ee53940440bc137897a88db0ce79) by Jalvaviel under [CC0-1.0](mwview/src/LICENSE-MapMipMapMod). [Adaptation notice](mwview/src/NOTICE-MapMipMapMod.txt).
- Minecraft, Fabric Loader, Fabric API, JDK and third-party mods are external prerequisites, never bundled. In-game screenshots illustrate the mod in operation under the [Minecraft Usage Guidelines](https://www.minecraft.net/usage-guidelines). Rights in game imagery remain with their respective holders.

**NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.**
