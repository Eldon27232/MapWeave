package mwview.sampling;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;

/** Run without opening the game. build.ps1 supplies an optional Studio path. */
public final class ProofTest {
    static void check(boolean valid, String why) {
        if (!valid) throw new AssertionError(why);
    }
    static final int N = 128*128, B = 16+N+N/8;

    static byte[] template() {
        var f = ByteBuffer.allocate(76+2*B).order(ByteOrder.LITTLE_ENDIAN);
        f.put(new byte[]{'M','W','T','M','P','L',0,0}).putShort((short)1).putShort((short)128)
                .putShort((short)2).putShort((short)4);
        f.position(32);
        f.putInt(128).putInt(64).putInt(256).putInt(128).putInt(2).putInt(1);
        f.putInt(0).putInt(0).putInt(1).putInt(4900).putInt(0);
        for (int j=0; j<2; j++) {
            f.putInt(1).putInt(j+1).putInt(j*128).putInt(1);
            byte[] colors = new byte[N], mask = new byte[N/8];
            Arrays.fill(colors,(byte)(j+4));
            Arrays.fill(mask,(byte)255);
            mask[0]=(byte)254;
            f.put(colors).put(mask);
        }
        return f.array();
    }
    static MapProof.Result scan(byte[] template,MapProof.Lookup src) throws IOException {
        return MapProof.scan(new ByteArrayInputStream(template),template.length,src);
    }
    static void templateCases() throws IOException {
        byte[] file=template(), a=new byte[N], b=new byte[N];
        Arrays.fill(a,(byte)4);
        Arrays.fill(b,(byte)5);
        b[0]=(byte)88; // transparent source, ignored even if the local ground is different
        MapProof.Lookup src=(n,r,c)->c==0?a:b;
        var r=scan(file,src);
        check(r.exact()==2 && r.comparedPixels()==32766 && r.mismatches()==0, "mask");
        r=scan(file,(n,y,x)->b);
        check(r.exact()==1 && r.locate("fuji").contains("MW4:fuji:1-2"),"held map");
        r=scan(file,(n,y,x)->null);
        check(r.unknown()==2 && r.exact()==0 && r.mismatches()==0,"unloaded");
        b[129]=0; r=scan(file,src);
        check(r.unknown()==1 && r.mismatches()==0 && !r.locate("fuji").contains("MW4:"), "blank pixel");
        b[129]=(byte)255; r=scan(file,src);
        check(r.unknown()==1 && r.mismatches()==0,"unassigned base colour");
        b[129]=6; r=scan(file,src);
        check(r.different()==1 && r.first().x()==129 && r.first().z()==2 && r.first().expected()==5
                && r.first().actual()==6 && r.mismatches()==1,"north offset");
        Arrays.fill(file,76+B+16,76+B+16+N,(byte)4);
        r=scan(file,(n,y,x)->a);
        check(r.exact()==2 && !r.locate("fuji").contains("MW4:"),"ambiguous");
        Arrays.fill(file,76+B+16+N,file.length,(byte)0);
        check(scan(file,(n,y,x)->a).ignored()==1,"empty mask");
        for(int pos:new int[]{0,8,12,32,40,52,64,72,76,76+16+1,76+B+8}) {
            byte[] bad=file.clone(); bad[pos]=(byte)255;
            try { scan(bad,src); throw new AssertionError("malformed header or tile at "+pos); }
            catch(IOException expected) {}
        }
    }
    static void pixelCases() {
        int[] colors=new int[256];
        colors[33]=0xffdcdcdc; colors[161]=0xffa0721f;
        colors[62]=0xffd87f33; colors[18]=0xffff0000;
        var sampler=new TileSampler(colors);
        byte[] data=new byte[N];
        data[0]=33; data[1]=(byte)161; data[128]=62; data[129]=18;
        var q=sampler.probe(2,0,0,(x,z)->data);
        check(q.mixedARGB()==0xffd88f79 && q.sourceARGB()[1]==0xffa0721f, "sunset sample");
        data[128]=(byte)255;
        check(sampler.probe(2,0,0,(x,z)->data)==null,"unknown colour is not a sample");
        byte[][] grid=new byte[4][N];
        for (int i=0;i<4;i++) Arrays.fill(grid[i],(byte)(new int[]{33,161,62,18})[i]);
        TileSampler.TileSource src=(x,z)->x>1||z>1 ? null : grid[x+2*z];
        var p=sampler.probe(3,42,42,src);
        var reference=sampler.build(3,0,0,mwview.Mode.MIXED,src)[0];
        int spot=(126+TileSampler.GUTTER)*TileSampler.SIZE+126+TileSampler.GUTTER;
        check(p.mixedARGB()==reference[spot] && p.sourceARGB()[8]==colors[18],"MW9 corner crossing");
        grid[3]=null;
        check(sampler.probe(3,42,42,src)==null,"no invented edge");
        check(sampler.probe(3,Integer.MAX_VALUE,Integer.MAX_VALUE,src)==null,"large coordinate");
    }

    public static void main(String[] args) throws Exception {
        templateCases();
        pixelCases();
        if(args.length>0) {
            var root=Path.of(args[0]).resolve("ui/demo");
            var raw=ByteBuffer.wrap(Files.readAllBytes(root.resolve("structure.bin"))).order(ByteOrder.LITTLE_ENDIAN);
            int w=raw.getInt(), length=raw.getInt();
            check(raw.getInt()==1,"demo must use the full-resolution cache");
            var r=MapProof.read(root.resolve("full.mwtemplate"),(n,row,col)->{
                var tile=new byte[N];
                for(int z=0;z<128;z++) for(int x=0;x<128;x++)
                    tile[z*128+x]=raw.get(12+((row*128+z+1)*w+col*128+x)*4+2);
                return tile;
            });
            check(r.exact()==24 && r.comparedPixels()==(long)w*(length-1) && r.mismatches()==0,"bundled artwork");
        }
        System.out.println("MWTemplate & ARGB inspection OK");
    }
}
