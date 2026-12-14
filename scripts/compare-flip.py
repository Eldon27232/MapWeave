# SPDX-License-Identifier: GPL-3.0-only
"""Read Studio output(s) and report LDR-FLIP on aligned images, not screenshots.

Usage: python scripts/compare-flip.py run-4h run-4u run-9u
Tested separately with CPython 3.11, NumPy 2.2.6 and flip-evaluator 1.7.
These optional analysis tools are not Studio dependencies.
"""
import argparse
import json
from pathlib import Path

import flip_evaluator as flip
import numpy as np


srgb = np.arange(256, dtype=np.float64) / 255
LINEAR = np.where(srgb <= 0.04045, srgb / 12.92, ((srgb + 0.055) / 1.055) ** 2.4)


def load(path):
    if not path.is_file():
        raise FileNotFoundError(path)
    rgb = flip.load(str(path))
    if rgb.ndim != 3 or rgb.shape[2] != 3:
        raise ValueError(f"Expected an RGB image: {path}")
    return np.rint(rgb * 255).astype(np.uint8)


def encode(values):
    rgb = np.where(
        values <= 0.0031308, values * 12.92, 1.055 * values ** (1 / 2.4) - 0.055
    )
    return np.clip(np.floor(rgb * 255 + 0.5), 0, 255).astype(np.uint8)


def area(raw, factor):
    """Equal area in linear light. Do not chain 8-bit mip levels."""
    h, w = raw.shape[:2]
    if h % factor or w % factor:
        raise ValueError("A partial block is not comparable in this experiment")
    small = np.empty((h // factor, w // factor, 3), dtype=np.uint8)
    for start in range(0, h // factor, 24):
        linear = LINEAR[raw[start * factor : (start + 24) * factor]]
        blocks = linear.reshape(-1, factor, w // factor, factor, 3)
        small[start : start + 24] = encode(blocks.mean(axis=(1, 3)))
    return small


def compare(a, b):
    if a.shape != b.shape:
        raise ValueError("Images are not aligned")
    errors, _, _ = flip.evaluate(
        a.astype(np.float32) / 255,
        b.astype(np.float32) / 255,
        "LDR",
        inputsRGB=True,
        applyMagma=False,
        parameters={"ppd": 67.0},
    )
    if not np.all(np.isfinite(errors)):
        raise ValueError("FLIP returned a non-finite error map")
    return float(np.mean(errors, dtype=np.float64))


def evaluate(folder):
    source, raw = (load(folder / file) for file in ("original.png", "map.png"))
    h, w = source.shape[:2]
    scale = raw.shape[1] // w
    if scale not in (1, 2, 3) or raw.shape[:2] != (scale * h, scale * w):
        raise ValueError("Not a Studio 1:1, 1:4 or 1:9 output")

    scores = {"area-1": compare(source, load(folder / "mixed.png"))}
    for k in (2, 4, 8):
        if not (h % k or w % k):
            scores[f"area-{k}"] = compare(area(source, k), area(raw, scale * k))

    # Compare native cells at the same screen footprint. A source pixel is
    # 6x6 on screen; map cells are 6x6, 3x3 or 2x2, with no interpolation.
    rows, cols = min(h // 8, 96), min(w // 8, 160)
    scores_near = []
    if rows and cols:
        for j in (1, 2, 3):
            for i in (1, 2, 3):
                y = j * h // 4 - rows // 2
                x = i * w // 4 - cols // 2
                ref = source[y : y + rows, x : x + cols]
                actual = raw[y * scale : (y + rows) * scale, x * scale : (x + cols) * scale]
                a = ref.repeat(6, axis=0).repeat(6, axis=1)
                b = actual.repeat(6 // scale, axis=0).repeat(6 // scale, axis=1)
                scores_near.append(compare(a, b))
        scores["raw9-mean"] = float(np.mean(scores_near))
    return {k: round(v, 7) for k, v in scores.items()}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directories", type=Path, nargs="+")
    for directory in parser.parse_args().directories:
        print(json.dumps({"run": directory.name, "mean_FLIP": evaluate(directory)}), flush=True)
