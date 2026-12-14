# 富士暮色 · bundled example

这是为 MapWeave 创建的原创生成式演示图，非用户测试壁纸或游戏截图。以 OpenAI ImageGen 生成 1536×1024 的山湖夕照插画，再等比例采样至 384×256，作为 [演示输入](../ui/demo/original.png)。演示输入及本项目的派生数据随 MapWeave 按 GPL-3.0-only 提供（以适用的权利为限）。[OpenAI 使用条款](https://openai.com/policies/terms-of-use/)。

预览、模板、材料和投影均来自同一版引擎。用以下命令复现，随机画作 ID、运行时间、构建时间和后端标识不固定：

```powershell
Copy-Item ./ui/demo/original.png ./富士暮色.png
./mapweave.exe ./富士暮色.png --mode 1:4 --height 32 --accuracy 0.70 --split --studio --out ./demo-new
```

The demonstration landscape was generated for MapWeave. The project does not redistribute the private benchmark image, the user's recordings or third-party game files.
