package mwview.sampling;

import java.util.Arrays;
import java.util.Objects;
import mwview.Mode;

/** CPU-side, map-local texture and mip chain, in straight-alpha sRGB ARGB. */
public final class TileSampler {
    public static final int MAP = 128, GUTTER = 32, SIZE = MAP + 2 * GUTTER, LEVELS = 7;
    // Two extra samples on each side complete the largest MW9 group at any phase.
    public static final int PACKED_SIDE = SIZE + 4;
    public static void gatherCodes(int tileX, int tileY, TileSource source, byte[] codes) {
        gather(source,tileX,tileY,-GUTTER-2,-GUTTER-2,PACKED_SIDE,PACKED_SIDE,codes);
    }

    /** Zero-based, unrotated, north-up map data. Missing neighbors return null. */
    @FunctionalInterface
    public interface TileSource {
        byte[] tile(int x, int y);
    }

    private final int[] argb;
    private final float[] r = new float[256], g = new float[256], b = new float[256], a = new float[256];

    // One scratch buffer per worker. Never retain a map or its source after a build.
    private static final class Scratch {
        final float[] rgba = new float[4 * SIZE * SIZE];
        final byte[] codes = new byte[(SIZE + 4) * (SIZE + 4)];
    }
    private static final ThreadLocal<Scratch> SCRATCH = ThreadLocal.withInitial(Scratch::new);

    public TileSampler(int[] argbPalette) {
        if (argbPalette.length != 256) throw new IllegalArgumentException("Expected 256 map codes");
        argb = argbPalette.clone();
        for (int i = 0; i < argb.length; i++) {
            int c = argb[i];
            a[i] = (c >>> 24) / 255f;
            r[i] = decode(c >>> 16 & 255) * a[i];
            g[i] = decode(c >>> 8 & 255) * a[i];
            b[i] = decode(c & 255) * a[i];
        }
    }

    public record Probe(int[] sourceARGB, int mixedARGB) {}

    /** Inspect a source pixel, not a screen sample. Unlike the display edge
     * extension, an inspector must never guess missing neighbouring pixels. */
    public Probe probe(int n, int x, int z, TileSource source) {
        if (n < 1 || n > 3 || x < 0 || z < 0) throw new IllegalArgumentException("Pixel outside artwork");
        int[] samples = new int[n*n];
        float rr=0, gg=0, bb=0, alpha=0;
        for (int dx=0; dx<n; dx++) for (int dz=0; dz<n; dz++) {
            long u=(long)x*n+dx, v=(long)z*n+dz;
            byte[] data=source.tile((int)(u/MAP),(int)(v/MAP));
            if (data==null || data.length!=MAP*MAP) return null;
            int code=data[(int)(v%MAP)*MAP+(int)(u%MAP)]&255;
            if (code<4 || code>=248 || a[code]<=0) return null;
            samples[dz*n+dx]=argb[code];
            rr+=r[code]; gg+=g[code]; bb+=b[code]; alpha+=a[code];
        }
        return alpha<=0 ? null : new Probe(samples, Math.round(alpha*255f/(n*n))<<24 |
                pack(rr/alpha,gg/alpha,bb/alpha));
    }

    /**
     * The interior covers UV [1/6, 5/6] at every level. Level 6's outer
     * texel centers are exactly on the edges shared with the next map.
     */
    public int[][] build(int n, int tileX, int tileY, Mode mode, TileSource source) {
        if (n <= 0 || tileX < 0 || tileY < 0) throw new IllegalArgumentException("Invalid tile or factor");
        Objects.requireNonNull(mode);
        if (mode == Mode.RAW) n = 1;
        int phaseX = Math.floorMod((long) tileX * MAP - GUTTER, n);
        int phaseY = Math.floorMod((long) tileY * MAP - GUTTER, n);
        int width = alignedSize(phaseX, n), height = alignedSize(phaseY, n);
        int length = Math.multiplyExact(width, height);
        Scratch tmp = SCRATCH.get();
        byte[] samples = length <= tmp.codes.length ? tmp.codes : new byte[length];
        gather(source, tileX, tileY, -GUTTER - phaseX, -GUTTER - phaseY, width, height, samples);

        int[][] mips = new int[LEVELS][];
        mips[0] = new int[SIZE * SIZE];
        // AUTO keeps individual blocks at LOD 0 and transitions to the
        // phase-aligned reconstruction via the hardware mip sampler.
        paint(samples, width, height, phaseX, phaseY, n, mode == Mode.MIXED, mips[0], tmp.rgba);
        for (int level = 1; level < LEVELS; level++) {
            int size = SIZE >> level;
            mips[level] = new int[size * size];
            reduce(tmp.rgba, size, mips[level]);
        }
        return mips;
    }

    private static int alignedSize(int phase, int n) {
        return Math.multiplyExact(Math.ceilDiv(Math.addExact(SIZE, phase), n), n);
    }

    // Fetch whole stretches of packed codes, including any samples just
    // outside the gutter needed to complete N x N groups. No per-pixel I/O.
    private static void gather(TileSource source, int tileX, int tileY, int left, int top,
                               int width, int height, byte[] samples) {
        int x0 = Math.floorDiv(left, MAP), y0 = Math.floorDiv(top, MAP);
        int cols = Math.ceilDiv(left + width, MAP) - x0;
        int rows = Math.ceilDiv(top + height, MAP) - y0;
        byte[][] maps = new byte[cols * rows][];
        for (int j = 0; j < rows; j++) {
            for (int i = 0; i < cols; i++) {
                long tx = (long) tileX + x0 + i, ty = (long) tileY + y0 + j;
                if (tx < 0 || ty < 0 || tx > Integer.MAX_VALUE || ty > Integer.MAX_VALUE) continue;
                byte[] data = source.tile((int) tx, (int) ty);
                if (data != null && data.length != MAP * MAP) throw new IllegalArgumentException("Bad map size");
                maps[j * cols + i] = data;
            }
        }
        byte[] center = maps[-y0 * cols - x0];
        if (center == null) throw new IllegalArgumentException("Missing center map");
        for (int j = 0; j < rows; j++) {
            int ty = y0 + j, sy = ty * MAP - top;
            for (int i = 0; i < cols; i++) {
                int tx = x0 + i, sx = tx * MAP - left;
                byte[] data = maps[j * cols + i];
                int start = Math.max(0, sx), end = Math.min(width, sx + MAP);
                if (data == null && x0 == -1 && y0 == -1 && cols == 3 && rows == 3
                        && left >= -MAP/2 && top >= -MAP/2 && left + width <= MAP*3/2 && top + height <= MAP*3/2) {
                    // Choose by position in the missing map, not by the center
                    // of this job. At an L-shaped gap, two (or three) tiles
                    // must compute identical texels including the shared corner.
                    for (int y = Math.max(0, sy); y < Math.min(height, sy + MAP); y++)
                        for (int x = start; x < end; x++)
                            samples[y * width + x] = extend(maps, i, j, x - sx, y - sy);
                    continue;
                }
                boolean clampX = false, clampY = false;
                if (data == null) {
                    // Extend only missing edges. A known, transparent map is
                    // distinct from an unloaded map or the edge of the mural.
                    byte[] row = maps[j * cols - x0], col = maps[-y0 * cols + i];
                    if (row != null) { data = row; clampX = true; }
                    else if (col != null) { data = col; clampY = true; }
                    else { data = center; clampX = clampY = true; }
                }
                for (int y = Math.max(0, sy); y < Math.min(height, sy + MAP); y++) {
                    int row = (clampY ? (ty < 0 ? 0 : MAP - 1) : y - sy) * MAP;
                    int dest = y * width + start;
                    if (clampX) Arrays.fill(samples, dest, dest + end - start, data[row + (tx < 0 ? 0 : MAP - 1)]);
                    else System.arraycopy(data, row + start - sx, samples, dest, end - start);
                }
            }
        }
    }

    // Every request is within half a map of the known center. Therefore at
    // least one of these three candidates is present and all possible nearer
    // neighbours are in the same 3x3 snapshot. Ties favour the horizontal edge.
    private static byte extend(byte[][] maps, int i, int j, int x, int y) {
        int u = i + (x < MAP/2 ? -1 : 1), v = j + (y < MAP/2 ? -1 : 1);
        int xEdge = u < i ? MAP-1 : 0, yEdge = v < j ? MAP-1 : 0;
        byte[] horizontal = maps[j*3+u], vertical = maps[v*3+i];
        if (horizontal != null && (vertical == null || Math.min(x,MAP-1-x) <= Math.min(y,MAP-1-y)))
            return horizontal[y*MAP+xEdge];
        if (vertical != null) return vertical[yEdge*MAP+x];
        return maps[v*3+u][yEdge*MAP+xEdge];
    }

    private void paint(byte[] src, int width, int height, int px, int py, int n,
                       boolean mixed, int[] base, float[] linear) {
        for (int y = 0; y < height; y += n) {
            for (int x = 0; x < width; x += n) {
                float rr = 0, gg = 0, bb = 0, weight = 0;
                // MapWeave audit.rs iterates dx then dz, with f32 accumulation.
                for (int dx = 0; dx < n; dx++) {
                    for (int dy = 0; dy < n; dy++) {
                        int code = src[(y + dy) * width + x + dx] & 255;
                        rr += r[code];
                        gg += g[code];
                        bb += b[code];
                        weight += a[code];
                    }
                }
                if (weight > 0) {
                    rr /= weight;
                    gg /= weight;
                    bb /= weight;
                }
                int rgb = mixed ? pack(rr, gg, bb) : 0;
                int endX = Math.min(x + n, SIZE + px), endY = Math.min(y + n, SIZE + py);
                for (int sy = Math.max(y, py); sy < endY; sy++) {
                    int row = (sy - py) * SIZE - px;
                    for (int sx = Math.max(x, px); sx < endX; sx++) {
                        int code = src[sy * width + sx] & 255;
                        int idx = row + sx, c = argb[code];
                        float alpha = a[code];
                        base[idx] = mixed && alpha > 0 ? (c & 0xff000000) | rgb : c;
                        int p = idx * 4;
                        linear[p] = rr * alpha;
                        linear[p + 1] = gg * alpha;
                        linear[p + 2] = bb * alpha;
                        linear[p + 3] = alpha;
                    }
                }
            }
        }
    }

    // Exact area reduction of a piecewise constant signal. Carry unclipped,
    // premultiplied linear samples forward; never feed an 8-bit mip to the next.
    private static void reduce(float[] src, int size, int[] dst) {
        int stride = size * 8;
        for (int y = 0, k = 0; y < size; y++) {
            for (int x = 0; x < size; x++, k++) {
                int p = y * 2 * stride + x * 8, q = k * 4;
                for (int channel = 0; channel < 4; channel++, p++) {
                    src[q + channel] = (src[p] + src[p + stride] + src[p + 4] + src[p + stride + 4]) * .25f;
                }
                float alpha = src[q + 3];
                if (alpha > 0) {
                    dst[k] = Math.round(alpha * 255f) << 24 |
                            pack(src[q] / alpha, src[q + 1] / alpha, src[q + 2] / alpha);
                }
            }
        }
    }

    private static float decode(int value) {
        float v = value / 255f;
        return v <= .04045f ? v / 12.92f : (float) Math.pow((v + .055f) / 1.055f, 2.4f);
    }

    private static int encode(float v) {
        float s = v <= .0031308f ? v * 12.92f : 1.055f * (float) Math.pow(v, 1f / 2.4f) - .055f;
        return Math.round(s * 255f);
    }

    // A 1/4096 interval spans at most 255*12.92/4096 < 1 code in sRGB.
    // Resolve bins straddling a round-to-byte threshold exactly once. Searching
    // positive float bit patterns preserves the precise f32 transfer function,
    // including values immediately either side of a half-code boundary.
    private static final int[] SRGB = new int[4097];
    private static final float[] THRESHOLD = new float[4096];
    static {
        for (int i = 0; i < SRGB.length; i++) SRGB[i] = encode(i / 4096f);
        for (int i = 0; i < THRESHOLD.length; i++) {
            if (SRGB[i] == SRGB[i+1]) {
                THRESHOLD[i] = Float.POSITIVE_INFINITY;
                continue;
            }
            int lo = Float.floatToRawIntBits(i / 4096f);
            int hi = Float.floatToRawIntBits((i + 1) / 4096f);
            while (hi - lo > 1) {
                int mid = (hi + lo) >>> 1;
                if (encode(Float.intBitsToFloat(mid)) == SRGB[i]) lo = mid;
                else hi = mid;
            }
            THRESHOLD[i] = Float.intBitsToFloat(hi);
        }
    }

    static int channel(float v) {
        if (v >= 1) return 255;
        int bin = (int) (v * 4096);
        return SRGB[bin] + (v >= THRESHOLD[bin] ? 1 : 0);
    }

    private static int pack(float r, float g, float b) {
        return channel(r) << 16 | channel(g) << 8 | channel(b);
    }
}
