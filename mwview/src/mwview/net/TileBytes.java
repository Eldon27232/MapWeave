package mwview.net;

import java.nio.ByteBuffer;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Arrays;
import java.util.UUID;

/** Immutable content-addressed snapshots of the 128 x 128 vanilla map codes. */
final class TileBytes {
    static final int SIZE = 128 * 128;
    static final UUID FULL = new UUID(0, 0);
    private static final ThreadLocal<ByteBuffer> PATCH = ThreadLocal.withInitial(() -> ByteBuffer.allocate(SIZE));

    static UUID hash(byte[] bytes) {
        try {
            var bytes128 = ByteBuffer.wrap(MessageDigest.getInstance("SHA-256").digest(bytes));
            return new UUID(bytes128.getLong(), bytes128.getLong());
        } catch (NoSuchAlgorithmException impossible) {
            throw new AssertionError(impossible);
        }
    }

    // Each run has a four-byte header. It is optimal to include gaps up to
    // that length: a gap of four breaks even and avoids another decoder step.
    // Return a detached copy; several immutable page versions can be in flight.
    static byte[] diff(byte[] previous, byte[] current) {
        var dst = PATCH.get().clear();
        int next = 0;
        while (next < SIZE) {
            int mismatch = Arrays.mismatch(previous, next, SIZE, current, next, SIZE);
            if (mismatch < 0) break;
            int start = next + mismatch, end = start + 1;
            next = end;
            while (next < SIZE && next - end <= 4) {
                if (previous[next] != current[next]) end = next + 1;
                next++;
            }
            int count = end - start;
            if (dst.remaining() <= count + 4) return null;
            dst.putShort((short) start).putShort((short) count).put(current, start, count);
        }
        return Arrays.copyOf(dst.array(), dst.position());
    }

    static byte[] patch(byte[] previous, byte[] patch) {
        var src = ByteBuffer.wrap(patch);
        byte[] result = previous.clone();
        int end = 0;
        while (src.hasRemaining()) {
            if (src.remaining() < 4) return null;
            int start = Short.toUnsignedInt(src.getShort());
            int count = Short.toUnsignedInt(src.getShort());
            if (start < end || count == 0 || start + count > SIZE || count > src.remaining()) return null;
            src.get(result, start, count);
            end = start + count;
        }
        return result;
    }
}
