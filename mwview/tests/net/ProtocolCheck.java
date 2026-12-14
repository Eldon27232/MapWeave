package mwview.net;

import io.netty.buffer.Unpooled;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.resources.Identifier;

/** Runs without a client, game save or a server. Use an empty scratch directory. */
public final class ProtocolCheck {
    private static void check(boolean condition, String label) {
        if (!condition) throw new AssertionError(label);
    }

    private static byte[] read(RawCache cache, UUID id) throws Exception {
        var answer = new CompletableFuture<byte[]>();
        cache.read(id, answer::complete);
        return answer.get(5, TimeUnit.SECONDS);
    }

    public static void main(String[] args) throws Exception {
        Path scratch = Files.createTempDirectory(Path.of(args[0]), "tiles-");
        byte[] before = new byte[TileBytes.SIZE], after = before.clone();
        after[0] = 6;
        after[after.length - 1] = -83;
        var old = TileBytes.hash(before);
        var stamp = TileBytes.hash(after);
        var patch = TileBytes.diff(before, after);
        check(patch.length == 10, "changed runs only");
        check(TileBytes.diff(before, before).length == 0, "identical tile");
        check(Arrays.equals(after, TileBytes.patch(before, patch)), "first/last");
        check(Arrays.equals(before, new byte[TileBytes.SIZE]), "mutated base");
        check(TileBytes.patch(before, new byte[]{0}) == null, "short patch");
        check(TileBytes.patch(before, new byte[]{64,0,0,1,7}) == null, "out-of-range patch");
        check(TileBytes.patch(before, new byte[]{0,0,0,1,2,0,0,0,1,3}) == null, "overlap");
        byte[] dense = new byte[before.length];
        Arrays.fill(dense, (byte) 10);
        check(TileBytes.diff(before, dense) == null, "full tile fallback");
        var stripe = before.clone();
        for (int i = 0; i < stripe.length; i += 2) {
            stripe[i] = 22;
        }
        check(TileBytes.diff(before, stripe) == null, "dense, scattered edits prefer full tile");
        Arrays.fill(stripe, (byte)0);
        for (int i = 0; i < 2048; i+=2) stripe[i] = 17;
        byte[] brush = TileBytes.diff(before,stripe);
        check(brush.length == 2051 && Arrays.equals(stripe,TileBytes.patch(before,brush)), "coalesced brush");
        Arrays.fill(stripe,(byte)0);
        stripe[1] = stripe[6] = stripe[12] = 1;
        check(TileBytes.diff(before,stripe).length == 15, "four-byte gap joins, five-byte gap splits");
        check(Arrays.equals(after,TileBytes.patch(before,patch)), "earlier patch changed by scratch reuse");
        System.out.printf("1,024 alternating edits: 5,120 unmerged run bytes -> %d bytes%n",brush.length);
        var rng = new Random(26_01_02);
        long raw = 0, compressed = 0;
        for (int i = 0; i < 920; i++) {
            byte[] next = before.clone();
            for (int k = 0; k <= i % 40; k++) next[rng.nextInt(next.length)] = (byte) (4 + rng.nextInt(244));
            var delta = TileBytes.diff(before, next);
            check(delta != null && Arrays.equals(next, TileBytes.patch(before, delta)), "round trip " + i);
            raw += next.length;
            compressed += delta.length;
        }
        var entries = new ArrayList<Wire.Entry>();
        for (int i = 0; i < Wire.BATCH; i++) {
            var frame = new Frame(i, new BlockPos(-192 + i, 70, -2048), Direction.from3DDataValue(i % 6),
                    i % 8, 4000 + i, "MW9:星海:5-" + (i + 1), i % 2 == 0, i % 3 == 0);
            entries.add(new Wire.Entry(frame, stamp));
        }
        var manifest = new Wire.Manifest(Identifier.parse("minecraft:overworld"), entries, new int[]{500, 501});
        var buffer = new FriendlyByteBuf(Unpooled.buffer());
        try {
            manifest.write(buffer);
            var decoded = Wire.Manifest.read(buffer);
            check(decoded.entries().equals(entries) && decoded.dimension().equals(manifest.dimension())
                    && Arrays.equals(decoded.removed(), manifest.removed()), "manifest");
            var request = new Wire.Request(10, stamp, old);
            request.write(buffer);
            check(request.equals(Wire.Request.read(buffer)), "request");
            new Wire.Pixels(stamp, old, patch).write(buffer);
            var packet = Wire.Pixels.read(buffer);
            check(packet.hash().equals(stamp) && packet.base().equals(old)
                    && Arrays.equals(packet.data(), patch) && !buffer.isReadable(), "pixels");
        } finally {
            buffer.release();
        }
        var disk = new RawCache(scratch);
        check(read(disk, stamp) == null, "unexpected hit");
        disk.store(stamp, after);
        check(Arrays.equals(read(disk, stamp), after), "write/read");
        check(Arrays.equals(read(new RawCache(scratch), stamp), after), "shared content hit");
        Files.write(scratch.resolve(stamp + ".map"), before);
        check(read(disk, stamp) == null, "corrupt content accepted");
        System.out.printf("OK %d entries, 920 sparse tiles, raw=%d changed=%d, disk hit + corrupt miss%n",
                entries.size(), raw, compressed);
    }
}
