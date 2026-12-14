package mwview.client;

import java.nio.ByteBuffer;
import mwview.ArtKey;

import static mwview.sampling.TileSampler.GUTTER;
import static mwview.sampling.TileSampler.MAP;
import static mwview.sampling.TileSampler.SIZE;

/**
 * Physical placement and logical map coordinates are independent. When the
 * source coordinates fit the page, every 64-pixel overlap contains identical
 * samples at every mip. Preserve separate slots for layouts wider or taller
 * than the physical rectangle, which cannot use the shared addressing scheme.
 */
record AtlasLayout(int cols, int rows, int pitch) {
    static final int META_ROWS = 64;
    static final int LEFT = 1, TOP = 2, RIGHT = 4, BOTTOM = 8;

    record Variant(boolean adaptive, boolean shared) {
        String pipeline() {
            return "pipeline/wall_" + (adaptive ? "auto" : "filtered") + (shared ? "_shared" : "");
        }
        int pitch() { return shared ? MAP : SIZE; }
    }

    // Maps may be hung in any order. Address them by their unrotated
    // artwork coordinates, so swapping two frames changes metadata only.
    // Duplicate keys here are the same map: Scene rejects ambiguous map IDs.
    static ArtKey[] order(ArtKey[] keys, int cols) {
        int rows = keys.length / cols;
        if (choose(cols,rows,keys).shared()) return keys;
        int x0 = Integer.MAX_VALUE, y0 = Integer.MAX_VALUE;
        ArtKey first = null;
        for (var key : keys) {
            if (key == null) continue;
            if (first == null) first = key;
            if (key.n() != first.n() || !key.id().equals(first.id())) return keys;
            x0 = Math.min(x0, key.col());
            y0 = Math.min(y0, key.row());
        }
        ArtKey[] sorted = new ArtKey[keys.length];
        for (var key : keys) {
            if (key == null) continue;
            int x = key.col()-x0, y = key.row()-y0;
            if (x >= cols || y >= rows) return keys;
            sorted[y*cols+x] = key;
        }
        return sorted;
    }

    // RGBA8 state: 2 bits of rotation, 2 upper bits per coordinate, valid
    // byte, low X byte, low Y byte. Same two metadata texels as before.
    int flags(int slot, int rotation) {
        int x = slot % cols, y = slot / cols;
        return (rotation & 3) | (x >>> 8) << 2 | (y >>> 8) << 4 | 0xff00
                | (x & 255) << 16 | (y & 255) << 24;
    }

    static AtlasLayout choose(int cols, int rows, ArtKey[] keys) {
        ArtKey first = null;
        int dx = 0, dy = 0;
        for (int i = 0; i < keys.length; i++) {
            var key = keys[i];
            if (key == null) continue;
            int x = key.col() - i % cols, y = key.row() - i / cols;
            if (first == null) {
                first = key;
                dx = x;
                dy = y;
            } else if (x != dx || y != dy || first.n() != key.n() || !first.id().equals(key.id())) {
                return new AtlasLayout(cols, rows, SIZE);
            }
        }
        return new AtlasLayout(cols, rows, MAP);
    }

    boolean shared() { return pitch == MAP; }
    int width() { return (cols - 1) * pitch + SIZE; }
    int imageHeight() { return (rows - 1) * pitch + SIZE; }
    int height() { return imageHeight() + META_ROWS; }

    long bytes(int levels) {
        long total = 0;
        for (int i = 0; i < levels; i++) total += (long) (width() >> i) * (height() >> i) * 4;
        return total;
    }

    Region region(int i, Object[] cells) {
        int sides = (i % cols > 0 && cells[i-1] != null ? LEFT : 0)
                | (i >= cols && cells[i-cols] != null ? TOP : 0)
                | (i % cols < cols-1 && cells[i+1] != null ? RIGHT : 0)
                | (i+cols < cells.length && cells[i+cols] != null ? BOTTOM : 0);
        return region(i, sides);
    }

    /**
     * Clip the gutter on an occupied side only. At a hole two perpendicular
     * edges may both supply a corner; both read the same globally clamped
     * samples. The final 3x3 level has one boundary texel, owned by the tile
     * to the right/below. Keep integer end coordinates, not rounded widths.
     */
    Region region(int slot, int occupied) {
        if (!shared()) occupied = 0;
        return new Region(slot % cols * pitch, slot / cols * pitch,
                (occupied & LEFT) == 0 ? 0 : GUTTER, (occupied & TOP) == 0 ? 0 : GUTTER,
                (occupied & RIGHT) == 0 ? SIZE : SIZE - GUTTER, (occupied & BOTTOM) == 0 ? SIZE : SIZE - GUTTER);
    }

    record Region(int x, int y, int left, int top, int right, int bottom) {
        int x(int level) { return (x + left) >> level; }
        int y(int level) { return (y + top) >> level; }
        int width(int level) { return (right >> level) - (left >> level); }
        int height(int level) { return (bottom >> level) - (top >> level); }

        /** CPU fallback only. A worker's immutable source may feed several different pages. */
        ByteBuffer pixels(int level, ByteBuffer source, ByteBuffer scratch) {
            int stride = (SIZE >> level) * 4, length = width(level) * 4;
            int start = (top >> level) * stride + (left >> level) * 4, rows = height(level);
            if (stride == length) return source.slice(start, rows * length);
            scratch.clear();
            for (int i = 0; i < rows; i++)
                scratch.put(i * length, source, start + i * stride, length);
            return scratch.limit(rows * length);
        }
    }
}
