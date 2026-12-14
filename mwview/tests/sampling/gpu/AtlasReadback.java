package mwview.client;

import com.mojang.blaze3d.buffers.GpuBuffer;
import com.mojang.blaze3d.systems.RenderSystem;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;
import java.util.Random;
import mwview.ArtKey;
import mwview.Mode;
import mwview.Palette;
import mwview.sampling.TileSampler;

/** Isolated Fabric Client GameTest only. Production never maps or waits on a GPU readback. */
public final class AtlasReadback {
    private static final int W = 4, H = 3;
    private static final int[] PALETTE = Palette.argb();
    private static final TileSampler SAMPLER = new TileSampler(PALETTE);
    private final ArtKey[] keys = new ArtKey[W*H];
    private final byte[][] tiles = new byte[W*H][];
    private final int n;

    private AtlasReadback(int n) {
        this.n = n;
        var random = new Random(2601 + n);
        for (int i = 0; i < W*H; i++) {
            if (i == 5 || i == 11) continue; // interior hole and missing corner
            keys[i] = new ArtKey("probe", n, i / W, i % W);
            tiles[i] = new byte[128*128];
            for (int k = 0; k < tiles[i].length; k++) tiles[i][k] = (byte) random.nextInt(248);
        }
    }

    private byte[] source(int x, int y) {
        return x < 0 || y < 0 || x >= W || y >= H ? null : tiles[y*W+x];
    }

    private void generate(MipBatch batch, Atlas atlas, int... slots) {
        int count = 0;
        byte[] codes = new byte[MipBatch.BYTES];
        for (int slot : slots) if (keys[slot] != null) {
            TileSampler.gatherCodes(slot % W, slot / W, this::source, codes);
            batch.put(count++, atlas, slot, atlas.layout.region(slot, keys), keys[slot], codes);
        }
        batch.generate(atlas, count);
    }

    private static int[][] read(Atlas atlas) {
        var device = RenderSystem.getDevice();
        var cmd = device.createCommandEncoder();
        var texture = atlas.texture.getTexture();
        int[][] levels = new int[TileSampler.LEVELS][];
        for (int l = 0; l < levels.length; l++) {
            int count = texture.getWidth(l) * texture.getHeight(l);
            try (var result = device.createBuffer(() -> "Test atlas level",
                    GpuBuffer.USAGE_COPY_DST | GpuBuffer.USAGE_MAP_READ, count * 4)) {
                cmd.copyTextureToBuffer(texture, result, 0, () -> {}, l);
                try (var fence = cmd.createFence()) {
                    if (!fence.awaitCompletion(5_000_000_000L)) throw new AssertionError("readback timeout");
                }
                try (var mapped = cmd.mapBuffer(result, true, false)) {
                    var buffer = mapped.data().order(ByteOrder.BIG_ENDIAN);
                    int[] pixels = levels[l] = new int[count];
                    for (int i = 0; i < count; i++) pixels[i] = Integer.rotateRight(buffer.getInt(i*4), 8);
                }
            }
        }
        return levels;
    }

    private void compare(Atlas isolated, Atlas shared, String step) {
        int[][] a = read(isolated), b = read(shared);
        int sharedErrors = 0, maxDelta = 0, samples = 0;
        for (int i = 0; i < keys.length; i++) if (keys[i] != null) {
            int tx = i % W, ty = i / W;
            int[][] cpu = SAMPLER.build(n, tx, ty, WallRenderer.mode(), this::source);
            for (int l = 0; l < cpu.length; l++) {
                int size = TileSampler.SIZE >> l, pitch = TileSampler.MAP >> l;
                for (int y = 0; y < size; y++) for (int x = 0; x < size; x++) {
                    int old = a[l][(ty*size + y) * (isolated.layout.width() >> l) + tx*size + x];
                    int now = b[l][(ty*pitch + y) * (shared.layout.width() >> l) + tx*pitch + x];
                    if (old != now) sharedErrors++;
                    int expected = cpu[l][y*size+x];
                    for (int bit = 0; bit <= 24; bit += 8) {
                        int delta = Math.abs((expected >>> bit & 255) - (now >>> bit & 255));
                        if (delta > 1 && maxDelta <= 1)
                            System.out.printf("VERIFY first discrepancy slot=%d level=%d x=%d y=%d CPU=%08x GPU=%08x isolated=%08x%n",
                                    i, l, x, y, expected, now, old);
                        maxDelta = Math.max(maxDelta, delta);
                    }
                    samples++;
                }
            }
        }
        System.out.printf("VERIFY MW%d %s, %d samples, shared differences=%d CPU max-channel=%d%n",
                n*n, step, samples, sharedErrors, maxDelta);
        if (sharedErrors != 0 || maxDelta > 1) throw new AssertionError("atlas readback mismatch");
    }

    private void verify() {
        try (var isolated = new Atlas(8010, new AtlasLayout(W,H,TileSampler.SIZE), true);
             var shared = new Atlas(8011, AtlasLayout.choose(W,H,keys), true);
             var batch = new MipBatch(PALETTE)) {
            int[] all = java.util.stream.IntStream.range(0, keys.length).toArray();
            for (var atlas : new Atlas[]{isolated,shared}) generate(batch, atlas, all);
            compare(isolated, shared, "initial");
            tiles[2][64*128+64] ^= 63;
            for (var atlas : new Atlas[]{isolated,shared}) generate(batch, atlas, 2);
            compare(isolated, shared, "one center edit");
            // This corner has one missing neighbour. Only three cells must be regenerated.
            tiles[1][127*128+127] ^= 56;
            for (var atlas : new Atlas[]{isolated,shared}) generate(batch, atlas, 1,2,6);
            compare(isolated, shared, "one corner edit");
            try (var copy = new Atlas(8012, AtlasLayout.choose(W,H,keys), true)) {
                copy.copy(shared, 0,0,0,0,W,H);
                compare(isolated, copy, "device copy");
            }
        }
    }

    private static void await() {
        try (var fence = RenderSystem.getDevice().createCommandEncoder().createFence()) {
            if (!fence.awaitCompletion(5_000_000_000L)) throw new AssertionError("draw timeout");
        }
    }

    // Matched, interleaved fixed input batches. Includes submission and fence wait.
    private static void measure(int n) {
        int w = 8, h = 4, count = w*h;
        ArtKey[] keys = new ArtKey[count];
        byte[][] codes = new byte[count][MipBatch.BYTES];
        var random = new Random(4200 + n);
        byte[][] grid = new byte[count][128*128];
        for (int i = 0; i < count; i++) {
            keys[i] = new ArtKey("timing", n, i/w, i%w);
            random.nextBytes(grid[i]);
        }
        for (int i = 0; i < count; i++)
            TileSampler.gatherCodes(i%w,i/w,(x,y) -> x >= 0 && y >= 0 && x < w && y < h ? grid[y*w+x] : null,codes[i]);
        try (var isolated = new Atlas(8013, new AtlasLayout(w,h,TileSampler.SIZE), true);
             var shared = new Atlas(8014, AtlasLayout.choose(w,h,keys), true);
             var batch = new MipBatch(PALETTE)) {
            if (batch.capacity < count) return;
            long[][] times = new long[2][15];
            await();
            for (int run = -4; run < times[0].length; run++) for (int order = 0; order < 2; order++) {
                int index = order ^ (run & 1);
                var atlas = index == 0 ? isolated : shared;
                long start = System.nanoTime();
                for (int i = 0; i < count; i++) batch.put(i, atlas, i, atlas.layout.region(i,keys), keys[i], codes[i]);
                batch.generate(atlas, count);
                await();
                if (run >= 0) times[index][run] = System.nanoTime() - start;
            }
            Arrays.sort(times[0]);
            Arrays.sort(times[1]);
            System.out.printf("VERIFY GPU MW%d 32 tiles + fence 15 paired medians, isolated=%.3f ms shared=%.3f ms%n",
                    n*n, times[0][7]/1e6, times[1][7]/1e6);
        }
    }

    public static void check() {
        if (!MipDevice.available() || MipOptions.LEVELS != TileSampler.LEVELS || WallRenderer.mode() != Mode.AUTO)
            throw new AssertionError("Use default GPU settings and AUTO mode");
        for (int n : new int[]{2,3}) {
            var test = new AtlasReadback(n);
            test.verify();
            if (Boolean.getBoolean("mwtest.timestamps")) measure(n);
        }
    }
}
