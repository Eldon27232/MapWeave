package mwview.client;

import checks.ProbeDevice;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import javax.imageio.ImageIO;
import mwview.ArtKey;
import mwview.Palette;
import mwview.sampling.MapProof;
import mwview.sampling.TileSampler;
import static mwview.sampling.TileSampler.*;

/** Compare /mwview pixel's source-colour calculation with the actual AUTO atlas,
 * before lighting, fog, camera sampling or screenshots can change the values. */
final class ColourReadback {
    private static final int[] COLOURS = Palette.argb();
    private static final TileSampler SAMPLER = new TileSampler(COLOURS);

    private record Image(int width, int[] raw, int[] mip) {
        int base(int x, int z) { return raw[(z+GUTTER)*width+x+GUTTER]; }
        int reduced(int x, int z) { return mip[(z+GUTTER/2)*(width/2)+x+GUTTER/2]; }
    }

    private static Image generate(int cols, int rows, int n, TileSource source) {
        ArtKey[] keys = new ArtKey[cols*rows];
        for (int i=0; i<keys.length; i++) keys[i] = new ArtKey("proof",n,i/cols,i%cols);
        try (var atlas = new Atlas(8020, AtlasLayout.choose(cols,rows,keys), true);
             var batch = new MipBatch(COLOURS)) {
            int count = 0;
            byte[] codes = new byte[MipBatch.BYTES];
            for (int i=0; i<keys.length; i++) {
                gatherCodes(i%cols,i/cols,source,codes);
                batch.put(count++,atlas,i,atlas.layout.region(i,keys),keys[i],codes);
                if (count == batch.capacity || i == keys.length-1) {
                    batch.generate(atlas,count);
                    count = 0;
                }
            }
            var texture = atlas.texture.getTexture();
            return new Image(atlas.layout.width(),ProbeDevice.read(texture,0),ProbeDevice.read(texture,1));
        }
    }

    private static int delta(int a, int b) {
        int max = 0;
        for (int k=0; k<32; k+=8) max=Math.max(max,Math.abs((a>>>k&255)-(b>>>k&255)));
        return max;
    }

    static void check() {
        // The 3x3 group starting at (126,126) covers four separate maps.
        // Its upper-left 2x2 is exactly one aligned L1 texel of that group.
        byte[][] tiles = new byte[4][MAP*MAP];
        int[] ids = {33,161,62,18};
        for (int i=0; i<4; i++) Arrays.fill(tiles[i],(byte)ids[i]);
        TileSource src = (x,z) -> x<0 || z<0 || x>=2 || z>=2 ? null : tiles[x+2*z];
        int gpu = generate(2,2,3,src).reduced(63,63);
        var probe = SAMPLER.probe(3,42,42,src);
        System.out.printf("VERIFY MW9 4-way corner (42,42) CPU=%08x GPU=%08x%n",probe.mixedARGB(),gpu);
        if (delta(gpu,probe.mixedARGB())>1 || probe.sourceARGB()[8]!=COLOURS[18])
            throw new AssertionError("4-way map colour");

        String demo = System.getProperty("mwtest.demo");
        if (demo != null) try { demo(Path.of(demo)); }
        catch (IOException e) { throw new AssertionError("Could not read Studio demo",e); }
    }

    private static void demo(Path dir) throws IOException {
        int w=6*MAP, h=4*MAP;
        Path file=dir.resolve("structure.bin");
        if (Files.size(file)!=12+4*w*(h+1)) throw new AssertionError("unexpected Studio demo cache size");
        var data=ByteBuffer.wrap(Files.readAllBytes(file)).order(ByteOrder.LITTLE_ENDIAN);
        if (data.getInt()!=w || data.getInt()!=h+1 || data.getInt()!=1)
            throw new AssertionError("expected 6x4 full-resolution MW4 demo");
        byte[][] tiles=new byte[24][MAP*MAP];
        for(int z=0;z<h;z++) for(int x=0;x<w;x++)
            tiles[(z/MAP)*6+(x/MAP)][(z%MAP)*MAP+x%MAP]=data.get(14+4*((z+1)*w+x));
        TileSource src=(x,z) -> x<0 || z<0 || x>=6 || z>=4 ? null : tiles[x+6*z];
        var result=MapProof.read(dir.resolve("full.mwtemplate"),(n,r,c)->src.tile(c,r));
        if (result.scale()!=2 || result.exact()!=24 || result.comparedPixels()!=w*h)
            throw new AssertionError("template and structure mismatch");
        var expected=ImageIO.read(dir.resolve("mixed.png").toFile());
        if (expected==null || expected.getWidth()!=w/2 || expected.getHeight()!=h/2)
            throw new AssertionError("unexpected demo reference image");
        var gpu=generate(6,4,2,src);
        int rawDiff=0, cpuDiff=0, gpuDiff=0, max=0;
        for(int z=0;z<h/2;z++) for(int x=0;x<w/2;x++) {
            var sample=SAMPLER.probe(2,x,z,src);
            for(int j=0;j<4;j++) if(sample.sourceARGB()[j]!=gpu.base(2*x+(j&1),2*z+(j>>1))) rawDiff++;
            int reference=expected.getRGB(x,z);
            if (sample.mixedARGB()!=reference) cpuDiff++;
            int error=delta(reference,gpu.reduced(x,z));
            if(error>0)gpuDiff++;
            max=Math.max(max,error);
        }
        int spot=gpu.reduced(227,109);
        System.out.printf("VERIFY Studio MW4: 24 tiles, raw=%d diff=%d mixed=%d CPU diff=%d GPU diff=%d max-channel=%d (227,109)=%08x%n",
                w*h,rawDiff,w*h/4,cpuDiff,gpuDiff,max,spot);
        if(rawDiff!=0 || cpuDiff!=0 || max>1 || delta(spot,0xffd88f79)>1)
            throw new AssertionError("Studio colour reference");
    }
}
