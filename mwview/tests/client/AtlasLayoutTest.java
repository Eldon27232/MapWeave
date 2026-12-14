package mwview.client;

import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.Collections;
import java.util.Random;
import mwview.ArtKey;
import static mwview.sampling.TileSampler.*;

/** Exercise the same region math used for both CPU transfers and GPU batch headers. */
public final class AtlasLayoutTest {
    private static void check(boolean ok, String why) {
        if (!ok) throw new AssertionError(why);
    }

    private static ArtKey[] page(int w,int h) {
        var keys = new ArtKey[w*h];
        for (int i=0; i<keys.length; i++) keys[i] = new ArtKey("test",3,i/w+5,i%w+9);
        return keys;
    }

    private static void order() {
        var sorted = page(40,23);
        var permutation = sorted.clone();
        Collections.shuffle(Arrays.asList(permutation), new Random(263));
        var restored = AtlasLayout.order(permutation,40);
        check(Arrays.equals(sorted,restored),"permutation");
        check(AtlasLayout.choose(40,23,restored).shared(),"full shuffled rectangle");
        permutation[1] = permutation[0];
        var repeated = AtlasLayout.order(permutation,40);
        check(AtlasLayout.choose(40,23,repeated).shared() && Arrays.stream(repeated).filter(java.util.Objects::nonNull).count()==919,
                "repeated map");
        permutation[0] = null;
        check(AtlasLayout.choose(40,23,AtlasLayout.order(permutation,40)).shared(),"reordered hole");
        sorted[3] = new ArtKey("test",3,Integer.MAX_VALUE-1,Integer.MAX_VALUE-1);
        check(!AtlasLayout.choose(40,23,AtlasLayout.order(sorted,40)).shared(),"outlying address");
        for (int w : new int[]{1,2,4,16,32,128,256,512,1024}) {
            var layout = new AtlasLayout(w,1024/w,MAP);
            for (int i=0; i<1024; i++) for (int r=0; r<8; r++) {
                int flags = layout.flags(i,r);
                int x = ((flags >>> 16) & 255) + 256*((flags >>> 2)&3);
                int y = (flags >>> 24) + 256*((flags >>> 4)&3);
                check((flags & 3) == r%4 && (flags & 0xff00) == 0xff00 && x == i%w && y == i/w,"slot metadata");
            }
        }
    }

    private static void cover() {
        // Prove that an occupied slot can see all 192x192 samples, even if
        // several surrounding slots are absent. Check all 512 neighbourhoods.
        int w=3, h=3;
        var keys=page(w,h);
        var layout=AtlasLayout.choose(w,h,keys);
        int[][] planes=new int[LEVELS][];
        for (int l=0;l<LEVELS;l++) planes[l]=new int[(layout.width()>>l)*(layout.imageHeight()>>l)];
        for(int mask=1; mask<(1<<9); mask++) {
            var live=keys.clone();
            for(int i=0;i<live.length;i++) if((mask & (1<<i))==0) live[i]=null;
            for(int l=0;l<LEVELS;l++) {
                int stride=layout.width()>>l, size=SIZE>>l, pitch=MAP>>l;
                var plane=planes[l];
                Arrays.fill(plane,0);
                for(int i=0;i<live.length;i++) if(live[i]!=null) {
                    var r=layout.region(i,live);
                    check(r.x(l)+r.width(l)<=stride && r.y(l)+r.height(l)<=layout.imageHeight()>>l,"metadata overlap");
                    for(int y=r.y(l);y<r.y(l)+r.height(l);y++) {
                        int start=y*stride+r.x(l);
                        Arrays.fill(plane,start,start+r.width(l),1);
                    }
                }
                for(int i=0;i<live.length;i++) if(live[i]!=null) {
                    for(int y=0;y<size;y++) {
                        int start=(i/w*pitch+y)*stride + i%w*pitch;
                        for(int x=0;x<size;x++) if(plane[start+x]!=1)
                            throw new AssertionError("unwritten halo mask="+mask+" level="+l+" slot="+i);
                    }
                }
            }
        }
    }

    private static void transfers() {
        var scratch=ByteBuffer.allocateDirect(SIZE*SIZE*4);
        var src=ByteBuffer.allocateDirect(SIZE*SIZE*4);
        for(int i=0;i<SIZE*SIZE;i++) src.putInt(i*4,i);
        for(int pitch : new int[]{MAP,SIZE}) for(int mask=0;mask<16;mask++) {
            var layout=new AtlasLayout(3,3,pitch);
            var r=layout.region(4,mask);
            for(int l=0;l<LEVELS;l++) {
                var pixels=r.pixels(l,src,scratch);
                check(pixels.remaining()==r.width(l)*r.height(l)*4,"cropped transfer size");
                for(int y=0;y<r.height(l);y++) for(int x=0;x<r.width(l);x++)
                    check(pixels.getInt()==((r.top()>>l)+y)*(SIZE>>l)+(r.left()>>l)+x,"cropped sample");
            }
        }
    }

    private static void sizes() {
        for (int[] shape:new int[][]{{40,23,1},{30,34,2}}) {
            int w=shape[0],h=shape[1],pages=shape[2];
            var before=new AtlasLayout(w,h,SIZE);
            var after=AtlasLayout.choose(w,h,page(w,h));
            long current=after.bytes(LEVELS)*pages, prior=before.bytes(LEVELS)*pages;
            check(current<prior/2 && current+(2L<<20)<(320L<<20),"budget");
            if(pages==2) check(prior>(320L<<20),"comparison");
            System.out.printf("%d page(s) of %dx%d, %dx%d -> %dx%d, all-level RGBA8 bytes %d -> %d%n",
                    pages,w,h,before.width(),before.height(),after.width(),after.height(),prior,current);
        }
    }

    public static void main(String[] args) {
        order(); cover(); transfers(); sizes();
        System.out.println("OK occupancy masks, partial/corner uploads, metadata and permutations");
    }
}
