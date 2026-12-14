package moyufu.wallmaps;

import it.unimi.dsi.fastutil.longs.Long2ObjectOpenHashMap;
import it.unimi.dsi.fastutil.longs.LongOpenHashSet;
import java.util.ArrayList;
import java.util.List;

/** Coordinates are in the unrotated picture's right/down basis. */
final class WallGrid {
    static final int TILE = 128;
    // TileCache accounts for mip levels, gutters and metadata before allocating.
    static final int MAX_TILES = 1024;
    static long key(int u, int v) { return ((long) u << 32) | (v & 0xffffffffL); }
    interface Point { int u(); int v(); }
    record Bounds(int u, int v, int width, int height) {
        int index(Point p) { return (p.v() - v) * width + p.u() - u; }
        boolean contains(Bounds other) {
            return u <= other.u && v <= other.v && u + width >= other.u + other.width && v + height >= other.v + other.height;
        }
    }
    record Page<T extends Point>(Bounds bounds, List<T> members) {}
    record Rect(int x, int y, int w, int h, int light) {}

    static <T extends Point> List<Page<T>> pages(Long2ObjectOpenHashMap<T> cells, int sideLimit) {
        var pages = new ArrayList<Page<T>>();
        var seen = new LongOpenHashSet(cells.size());
        for (T start : cells.values()) {
            if (!seen.add(key(start.u(), start.v()))) continue;
            var component = new ArrayList<T>();
            component.add(start);
            for (int i = 0; i < component.size(); ++i) {
                T p = component.get(i);
                for (int dir = 0; dir < 4; ++dir) {
                    int u = p.u() + (dir == 0 ? 1 : dir == 1 ? -1 : 0);
                    int v = p.v() + (dir == 2 ? 1 : dir == 3 ? -1 : 0);
                    long k = key(u, v);
                    T next = cells.get(k);
                    if (next != null && seen.add(k)) component.add(next);
                }
            }
            split(component, sideLimit, pages);
        }
        return pages;
    }

    static <T extends Point> void split(List<T> points, int limit, List<Page<T>> out) {
        int left = Integer.MAX_VALUE, top = Integer.MAX_VALUE, right = Integer.MIN_VALUE, bottom = Integer.MIN_VALUE;
        for (T p : points) {
            left = Math.min(left, p.u()); top = Math.min(top, p.v());
            right = Math.max(right, p.u()); bottom = Math.max(bottom, p.v());
        }
        int w = right - left + 1, h = bottom - top + 1;
        if (w <= limit && h <= limit && (long) w * h <= Math.min(MAX_TILES, 3L * points.size())) {
            out.add(new Page<>(new Bounds(left, top, w, h), points));
            return;
        }
        var a = new ArrayList<T>();
        var b = new ArrayList<T>();
        for (T p : points) {
            boolean first = w >= h ? p.u() < left + w / 2 : p.v() < top + h / 2;
            (first ? a : b).add(p);
        }
        split(a, limit, out);
        split(b, limit, out);
    }

    /** Greedy axis-aligned quads. -1 denotes a hole, never an opaque black tile. */
    static List<Rect> merge(int width, int height, int[] lights) {
        var quads = new ArrayList<Rect>();
        for (int y = 0; y < height; y++) {
            for (int x = 0; x < width; ) {
                int start = y * width + x;
                int light = lights[start];
                if (light == -1) { x++; continue; }
                int w = 1, h = 1;
                while (x + w < width && lights[start + w] == light) w++;
                rows: while (y + h < height) {
                    for (int dx = 0; dx < w; dx++)
                        if (lights[start + h * width + dx] != light) break rows;
                    h++;
                }
                for (int j = 0; j < h; j++)
                    java.util.Arrays.fill(lights, start + j * width, start + j * width + w, -1);
                quads.add(new Rect(x, y, w, h, light));
                x += w;
            }
        }
        return quads;
    }

    // Destination texel (x,y) -> source texel, inverse of the frame's Z rotation.
    static int sourceIndex(int x, int y, int rotation) {
        return switch (rotation & 3) {
            case 1 -> (127 - x) * 128 + y;
            case 2 -> (127 - y) * 128 + 127 - x;
            case 3 -> x * 128 + 127 - y;
            default -> y * 128 + x;
        };
    }
}
