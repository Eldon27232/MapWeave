package mwview.client;

import com.mojang.blaze3d.systems.RenderSystem;
import net.minecraft.client.Minecraft;
import net.minecraft.resources.Identifier;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

import static mwview.client.MipOptions.LEVELS;

/**
 * One wall page, with stable row-major positions for every map, holes included.
 * The 64 extra rows keep the entire rectangle integral at all seven mip levels.
 * Only level 0 contains metadata, two RGBA8 texels per cell in row-major order.
 */
final class Atlas implements AutoCloseable {
    final AtlasLayout layout;
    final Backend.Page texture;
    final int cols, rows;
    private final int metaY, cellsPerRow;
    private final ByteBuffer metadata;
    private final int[] first, end;
    private int dirtyRows, valid;

    Atlas(int number, AtlasLayout layout, boolean renderable) {
        RenderSystem.assertOnRenderThread();
        this.layout = layout;
        cols = layout.cols();
        rows = layout.rows();
        metaY = layout.imageHeight();
        cellsPerRow = layout.width() / 2;
        int count = cols * rows;
        metadata = ByteBuffer.allocateDirect(count * 8).order(ByteOrder.LITTLE_ENDIAN);
        // Up to 11 rows for the narrowest possible 1024-cell page. Initialise
        // even the holes explicitly; newly allocated GPU memory is undefined.
        first = new int[Math.ceilDiv(count, cellsPerRow)];
        end = new int[first.length];
        for (int i = 0; i < end.length; i++) end[i] = Math.min(cellsPerRow, count - i * cellsPerRow);
        dirtyRows = (1 << first.length) - 1;
        var id = Identifier.fromNamespaceAndPath("mwview", "wall/page/" + number);
        texture = new Backend.Page(RenderSystem.getDevice(), id, layout, renderable);
    }

    Identifier id() { return texture.id; }

    boolean ready(int count) {
        return valid == count && dirtyRows == 0 && texture.samplerAlive() && WallSampling.available(id());
    }

    void write(AtlasLayout.Region region, ByteBuffer[] mips, ByteBuffer scratch) {
        Backend.upload(texture, mips, region, scratch);
    }

    /** Copy one overlapping rectangle per mip. No GPU readback or host-side wait. */
    void copy(Atlas source, int x, int y, int fromX, int fromY, int width, int height) {
        var encoder = RenderSystem.getDevice().createCommandEncoder();
        for (int i = 0; i < LEVELS; ++i) {
            int unit = layout.pitch() >> i;
            int border = (layout.width() - cols * layout.pitch()) >> i;
            encoder.copyTextureToTexture(source.texture.getTexture(),texture.getTexture(),i,
                    x*unit,y*unit,fromX*unit,fromY*unit,width*unit+border,height*unit+border);
        }
    }

    void metadata(int index, int slot, int packedLight, int rotation) {
        set(index, packedLight, layout.flags(slot, rotation));
    }

    void clear(int index) { set(index, 0, 0); }

    private void set(int index, int light, int flags) {
        int off = index * 8;
        int old = metadata.getInt(off + 4);
        if (old == flags && metadata.getInt(off) == light) return;
        if (old == 0 && flags != 0) valid++;
        if (old != 0 && flags == 0) valid--;
        metadata.putInt(off, light);
        metadata.putInt(off + 4, flags);
        int row = index / cellsPerRow, x = index % cellsPerRow;
        first[row] = Math.min(first[row], x);
        end[row] = Math.max(end[row], x + 1);
        dirtyRows |= 1 << row;
    }

    void flush() {
        while (dirtyRows != 0) {
            int row = Integer.numberOfTrailingZeros(dirtyRows);
            int x = first[row], length = end[row] - x;
            ByteBuffer pixels = metadata.slice((row * cellsPerRow + x) * 8, length * 8);
            Backend.metadata(texture, pixels, x * 2, metaY + row, length * 2);
            first[row] = cellsPerRow;
            end[row] = 0;
            dirtyRows &= dirtyRows - 1;
        }
    }

    @Override public void close() {
        RenderSystem.assertOnRenderThread();
        if (texture.samplerAlive()) Minecraft.getInstance().getTextureManager().release(texture.id);
    }
}
