package mwview.sampling;

import java.awt.image.BufferedImage;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import java.util.concurrent.*;
import java.util.regex.*;
import javax.imageio.ImageIO;
import mwview.Mode;
import static mwview.sampling.TileSampler.*;

/** Optional arguments: MapWeave source root, "wall", or a directory containing map.png/mixed.png. */
public final class SamplingTest {
    private static void check(boolean ok, String message) {
        if (!ok) throw new AssertionError(message);
    }

    private record Grid(int cols, int rows, byte[][] tiles) implements TileSource {
        Grid(int cols, int rows) {
            this(cols, rows, new byte[cols * rows][MAP * MAP]);
        }
        public byte[] tile(int x, int y) {
            if (x < 0 || x >= cols || y < 0 || y >= rows) return null;
            return tiles[y * cols + x];
        }
    }

    private static int pixel(int[][] data, int x, int y) {
        return data[0][(y + GUTTER) * SIZE + x + GUTTER];
    }

    // Shared samples at both mip levels are sufficient to prove equality of
    // the bilinear and trilinear interpolants along a shared tile edge.
    private static void seam(int[][] left, int[][] right, boolean vertical) {
        for (int level = 0; level < LEVELS; level++) {
            int size = SIZE >> level, offset = MAP >> level, shared = size - offset;
            for (int i = 0; i < size; i++) for (int j = 0; j < shared; j++) {
                int k = vertical ? j * size + i : i * size + j;
                if (left[level][k + offset * (vertical ? size : 1)] != right[level][k])
                    throw new AssertionError("Seam at level " + level + " vertical=" + vertical + " " + i + "," + j);
            }
        }
    }

    private static int encode(double v) {
        return (int) Math.round(255 * (v <= .0031308 ? v * 12.92 : 1.055 * Math.pow(v, 1 / 2.4) - .055));
    }

    private static void synthetic() {
        int[] palette = new int[256];
        palette[1] = 0xffff0000; palette[2] = 0xff00ff00; palette[3] = 0xff0000ff; palette[4] = 0xffffffff;
        TileSampler sampler = new TileSampler(palette);
        Grid image = new Grid(2, 2);
        for (int i = 0; i < 4; i++) Arrays.fill(image.tiles[i], (byte) (i + 1));
        int[][] nw = sampler.build(3, 0, 0, Mode.MIXED, image);
        int[][] se = sampler.build(3, 1, 1, Mode.MIXED, image);
        // One 3x3 group crosses a four-way intersection: 4 red, 2 green, 2 blue, 1 white.
        int result = 0xff000000 | encode(5./9) << 16 | encode(3./9) << 8 | encode(3./9);
        check(pixel(nw, 126, 126) == result && pixel(se, 0, 0) == result, "MW9 corner");
        int[][] raw = sampler.build(3, 0, 0, Mode.RAW, image);
        int[][] auto = sampler.build(3, 0, 0, Mode.AUTO, image);
        check(Arrays.equals(raw[0], auto[0]), "raw base");
        for (int l = 1; l < LEVELS; l++) check(Arrays.equals(nw[l], auto[l]), "mixed LOD " + l);
        check(raw[6][8] == (0xff000000 | encode(.5) * 0x010101), "64x64 linear area");
        check(pixel(sampler.build(3, 0, 0, Mode.MIXED, (x,y) -> x == 0 && y == 0 ? image.tiles[0] : null),
                127, 127) == 0xffff0000, "missing edge clamp");
        seam(sampler.build(5, 0, 0, Mode.MIXED, image), sampler.build(5, 1, 0, Mode.MIXED, image), false);
        Arrays.fill(image.tiles[0], 64 * MAP, MAP * MAP, (byte) 0);
        int[][] cut = sampler.build(3, 0, 0, Mode.MIXED, image);
        check(pixel(cut, 40, 63) == 0xffff0000 && pixel(cut, 40, 64) == 0, "coverage at transparent boundary");
        check(cut[6][4] == 0x80ff0000, "coverage-weighted area");
        System.out.println("MW9 intersection, raw/auto, factor 5, missing neighbor, transparency and area OK");
    }

    private static void transfer() {
        Random rng = new Random(0x1ab1e);
        for (int i = 0; i < 1_000_000; i++) {
            float v = rng.nextFloat();
            float s = v <= .0031308f ? v * 12.92f : 1.055f * (float) Math.pow(v, 1f / 2.4f) - .055f;
            if (TileSampler.channel(v) != Math.round(s * 255f)) throw new AssertionError("sRGB at " + v);
        }
        System.out.println("1,000,000 exact f32 sRGB comparisons OK");
    }

    private static void corners() {
        var random = new Random(0xc0ffee);
        int[] colors = new int[256];
        for (int i = 1; i < colors.length; i++) colors[i] = 0xff000000 | random.nextInt();
        var sampler = new TileSampler(colors);
        int checks = 0;
        // All 2x2 occupancies, including opposite corners of an empty pair.
        for (int mask = 1; mask < 16; mask++) {
            Grid grid = new Grid(2,2);
            for (int i = 0; i < 4; i++) {
                if ((mask & (1 << i)) == 0) grid.tiles[i] = null;
                else random.nextBytes(grid.tiles[i]);
            }
            for (int n : new int[]{2,3}) for (Mode mode : Mode.values()) {
                int[][][] results = new int[4][][];
                for (int i = 0; i < 4; i++) if (grid.tiles[i] != null)
                    results[i] = sampler.build(n,i%2,i/2,mode,grid);
                for (int i = 0; i < 4; i++) for (int j = i+1; j < 4; j++) {
                    if (results[i] == null || results[j] == null) continue;
                    int dx = j%2-i%2, dy = j/2-i/2;
                    for (int l = 0; l < LEVELS; l++) {
                        int w = SIZE >> l, x0 = dx * (MAP >> l), y0 = dy * (MAP >> l);
                        for (int y = Math.max(0,y0); y < Math.min(w,w+y0); y++)
                            for (int x = Math.max(0,x0); x < Math.min(w,w+x0); x++) {
                                if (results[i][l][y*w+x] != results[j][l][(y-y0)*w+x-x0])
                                    throw new AssertionError("Ragged seam: mask=" + mask + " " + mode + " mip=" + l);
                                checks++;
                            }
                    }
                }
            }
        }
        System.out.println("All 2x2 hole patterns: " + checks + " shared texels OK");
    }

    public static void main(String[] args) throws Exception {
        synthetic();
        transfer();
        corners();
        if (args.length == 0) return;
        if (args[0].equals("wall")) {
            var random = new Random(0xbaca);
            Grid synthetic = new Grid(7, 5);
            for (byte[] data : synthetic.tiles) random.nextBytes(data);
            wall(new TileSampler(mwview.Palette.argb()), synthetic);
            return;
        }
        Path ui = Path.of(args[0], "ui");
        int[] palette = new int[256];
        Map<Integer, Byte> reverse = new HashMap<>();
        Matcher matcher = Pattern.compile("\"([0-9]+)\"\\s*:\\s*\"#([a-fA-F0-9]{6})\"").matcher(
                Files.readString(ui.resolve("catalog.json")));
        int count = 0;
        while (matcher.find()) {
            int code = Integer.parseInt(matcher.group(1));
            palette[code] = 0xff000000 | Integer.parseInt(matcher.group(2), 16);
            reverse.put(palette[code], (byte) code);
            count++;
        }
        check(count == 183, "catalog");
        TileSampler sampler = new TileSampler(palette);
        Path images = args.length > 1 && !args[1].equals("wall") ? Path.of(args[1]) : ui.resolve("demo");
        BufferedImage map = ImageIO.read(images.resolve("map.png").toFile());
        BufferedImage mixed = ImageIO.read(images.resolve("mixed.png").toFile());
        int n = map.getWidth() / mixed.getWidth();
        check((n == 2 || n == 3) && n * mixed.getWidth() == map.getWidth() && n * mixed.getHeight() == map.getHeight(), "image dimensions");
        Grid demo = new Grid(Math.ceilDiv(map.getWidth(), MAP), Math.ceilDiv(map.getHeight(), MAP));
        for (int y = 0; y < map.getHeight(); y++) for (int x = 0; x < map.getWidth(); x++)
            demo.tile(x / MAP, y / MAP)[y % MAP * MAP + x % MAP] = reverse.get(map.getRGB(x, y));
        int mismatches = 0;
        for (int ty = 0; ty < demo.rows; ty++) for (int tx = 0; tx < demo.cols; tx++) {
            int[][] tile = sampler.build(n, tx, ty, Mode.MIXED, demo);
            for (int y = 0; y < MAP; y++) for (int x = 0; x < MAP; x++) {
                if (tx*MAP+x >= map.getWidth() || ty*MAP+y >= map.getHeight()) {
                    check(pixel(tile,x,y) == 0, "transparent padding");
                    continue;
                }
                int reference = mixed.getRGB((tx * MAP + x) / n, (ty * MAP + y) / n);
                if (pixel(tile, x, y) != reference) mismatches++;
            }
        }
        System.out.printf("MapWeave MW%d %dx%d mismatch=%d%n", n*n, map.getWidth(), map.getHeight(), mismatches);
        check(mismatches == 0, "MapWeave parity");
        if (Arrays.asList(args).contains("wall")) wall(sampler, demo);
    }

    private static void wall(TileSampler sampler, Grid demo) throws Exception {
        Grid wall = new Grid(40, 23);
        for (int y = 0; y < wall.rows; y++) for (int x = 0; x < wall.cols; x++) {
            byte[] image = demo.tile(x % demo.cols, y % demo.rows);
            System.arraycopy(image, 0, wall.tile(x, y), 0, MAP * (y == 22 ? 64 : MAP));
        }
        long elapsed = 0;
        int connections = 0;
        int[][][] previous = null;
        try (var workers = Executors.newFixedThreadPool(4)) {
            for (int y = 0; y < wall.rows; y++) {
                int row = y;
                List<Callable<int[][]>> tasks = new ArrayList<>();
                for (int x = 0; x < wall.cols; x++) {
                    int col = x;
                    tasks.add(() -> sampler.build(3, col, row, Mode.MIXED, wall));
                }
                long start = System.nanoTime();
                List<Future<int[][]>> results = workers.invokeAll(tasks);
                elapsed += System.nanoTime() - start;
                int[][][] current = new int[wall.cols][][];
                for (int x = 0; x < wall.cols; x++) {
                    current[x] = results.get(x).get();
                    if (x > 0) { seam(current[x - 1], current[x], false); connections++; }
                    if (y > 0) { seam(previous[x], current[x], true); connections++; }
                    if (y == 22) for (int i = 0; i < MAP; i++)
                        check(pixel(current[x], i, 64) == 0, "last 64 rows");
                }
                previous = current;
            }
        }
        System.out.printf("MW9 tiled fixture 5120x2880, 920 tiles, 4 workers, CPU build %.1f ms, %d seams x 7 levels OK%n",
                elapsed / 1e6, connections);
    }
}
