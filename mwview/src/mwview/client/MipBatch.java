package mwview.client;

import java.nio.ByteBuffer;
import mwview.ArtKey;
import mwview.Mode;
import mwview.sampling.TileSampler;

/** MapMipMapMod's GPU atlas update, scoped to dirty MW cells. Four one-byte
 * Minecraft palette indices fit in one RGBA8 texel. No texture readback.
 * The corresponding layout is decoded by core/mip_build.{vsh,fsh}. */
final class MipBatch implements AutoCloseable {
    static final int LIMIT = 32;
    static final int BYTES = TileSampler.PACKED_SIDE * TileSampler.PACKED_SIDE;
    private static final int WIDTH = TileSampler.PACKED_SIDE / 4;
    private static final int PREFIX = Math.ceilDiv(256, WIDTH);
    private static final int STRIDE = 1 + TileSampler.PACKED_SIDE;
    final int capacity;
    final int bytes;
    private final ByteBuffer input;
    private final MipDevice device;

    MipBatch(int[] palette) {
        capacity = Math.min(LIMIT,(Backend.maxTextureSize()-PREFIX)/STRIDE);
        if (capacity <= 0) throw new IllegalStateException("No room for mip inputs");
        int rows = PREFIX + STRIDE*capacity;
        bytes = WIDTH*4*rows;
        input = ByteBuffer.allocateDirect(bytes);
        for (int color : palette) input.putInt(Integer.rotateLeft(color,8));
        device = new MipDevice(WIDTH,rows);
    }

    void put(int index, Atlas page, int slot, AtlasLayout.Region region, ArtKey key, byte[] codes) {
        int header = (PREFIX + STRIDE*index)*WIDTH*4;
        int n = WallRenderer.mode() == Mode.RAW ? 1 : key.n();
        input.clear().position(header);
        input.putShort((short)(slot % page.cols)).putShort((short)(slot / page.cols));
        input.putShort((short)page.cols).putShort((short)page.rows);
        input.put((byte)Math.floorMod((long)key.col()*TileSampler.MAP - TileSampler.GUTTER,n));
        input.put((byte)Math.floorMod((long)key.row()*TileSampler.MAP - TileSampler.GUTTER,n));
        input.put((byte)n).put((byte)(WallRenderer.mode() == Mode.MIXED ? 1 : 0));
        input.putInt(page.layout.pitch());
        input.put((byte)region.left()).put((byte)region.top()).put((byte)region.right()).put((byte)region.bottom());
        input.position(header + WIDTH*4).put(codes);
    }

    void generate(Atlas page, int count) {
        int rows = PREFIX + STRIDE*count;
        input.position(0).limit(rows*WIDTH*4);
        device.generate(page.texture,input,rows,count);
    }
    void release(Atlas page) { device.release(page.texture); }
    @Override public void close() { device.close(); }
}
