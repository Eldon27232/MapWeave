package mwview.sampling;

import java.util.Arrays;
import java.util.Locale;
import java.util.Random;
import mwview.Mode;
import mwview.Palette;

/** Optional single-threaded CPU comparison. Includes hashing every output mip. Not a frame timer. */
public final class BatchBench {
    private static final byte[][] data = new byte[40 * 23][128 * 128];
    private static final TileSampler sampler = new TileSampler(Palette.argb());
    private static volatile int result;

    private static byte[] map(int x, int y) {
        return x >= 0 && y >= 0 && x < 40 && y < 23 ? data[y*40+x] : null;
    }

    private static int run(int step, int n, Mode mode, int count) {
        int sum = 0;
        for (int i = 0; i < count; i++) {
            int idx = (step * 73 + i * 71) % data.length;
            int[][] levels = sampler.build(n, idx % 40, idx / 40, mode, BatchBench::map);
            for (int[] level : levels) sum += Arrays.hashCode(level);
        }
        return sum;
    }

    public static void main(String[] args) {
        var rng = new Random(126);
        for (byte[] tile : data) rng.nextBytes(tile);
        int batch = 192;
        for (int n : new int[]{2, 3}) for (Mode mode : new Mode[]{Mode.AUTO, Mode.MIXED}) {
            int sum = 0;
            long[] times = new long[7];
            for (int i = -3; i < times.length; i++) {
                long start = System.nanoTime();
                result = run(i+3, n, mode, batch);
                if (i < 0) continue;
                times[i] = System.nanoTime() - start;
                sum += result;
            }
            Arrays.sort(times);
            System.out.printf(Locale.ROOT, "MW%d %s: median batch us/tile=%.2f checksum=%08x%n",
                    n*n, mode, times[times.length/2] / (batch * 1000.), sum);
        }
    }
}
