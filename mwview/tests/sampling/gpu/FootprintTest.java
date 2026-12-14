package checks;

import com.mojang.blaze3d.buffers.GpuBuffer;
import com.mojang.blaze3d.pipeline.*;
import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.blaze3d.textures.*;
import com.mojang.blaze3d.vertex.*;
import java.nio.*;
import java.util.*;
import mwview.Mode;
import mwview.sampling.TileSampler;
import net.fabricmc.fabric.api.client.gametest.v1.FabricClientGameTest;
import net.fabricmc.fabric.api.client.gametest.v1.context.ClientGameTestContext;
import net.minecraft.resources.Identifier;

public final class FootprintTest implements FabricClientGameTest {
    static final int W=512,H=24;
    static void require(boolean b,String msg) { if(!b)throw new AssertionError(msg); }
    static int[][] run(int first,int[][][] tiles,int nGroup,int pitch) {
        var device=RenderSystem.getDevice();
        var id=Identifier.fromNamespaceAndPath("checks","core/test");
        var pipe=RenderPipeline.builder().withLocation(Identifier.fromNamespaceAndPath("checks","pipeline/samples"+first+"_"+pitch))
            .withVertexShader(id).withFragmentShader(id).withSampler("Sampler0")
            .withShaderDefine("MW_FIRST",first).withShaderDefine("MW_LAST",TileSampler.LEVELS-1)
            .withShaderDefine("MW_PITCH",pitch).withShaderDefine("MW_AUTO",1)
            .withShaderDefine("MW_GUTTER",TileSampler.GUTTER).withShaderDefine("MW_SIZE",TileSampler.SIZE)
            .withVertexFormat(DefaultVertexFormat.EMPTY, VertexFormat.Mode.TRIANGLES)
            .withDepthStencilState(Optional.empty()).withCull(false).withColorTargetState(ColorTargetState.DEFAULT).build();
        require(device.precompilePipeline(pipe).isValid(),"probe compilation");
        int size=TileSampler.SIZE>>first;
        var cmd=device.createCommandEncoder();
        try (var input=device.createTexture("Test map",GpuTexture.USAGE_TEXTURE_BINDING|GpuTexture.USAGE_COPY_DST,TextureFormat.RGBA8,size+(pitch>>first),size,1,7-first);
             var in=device.createTextureView(input);
             var output=device.createTexture("Read pixels",GpuTexture.USAGE_RENDER_ATTACHMENT|GpuTexture.USAGE_COPY_SRC,TextureFormat.RGBA8,W,H,1,1);
             var out=device.createTextureView(output);
             var sampler=device.createSampler(AddressMode.CLAMP_TO_EDGE,AddressMode.CLAMP_TO_EDGE,FilterMode.LINEAR,FilterMode.LINEAR,first==0?2:1,OptionalDouble.of(first==0?5:3));
             var result=device.createBuffer(()->"map readback",GpuBuffer.USAGE_COPY_DST|GpuBuffer.USAGE_MAP_READ,W*H*4)) {
            ByteBuffer buffer=ByteBuffer.allocateDirect(size*size*4);
            for (int t=0;t<2;t++) for(int l=first;l<7;l++){
                buffer.clear();
                for(int v:tiles[t][l])buffer.putInt(Integer.rotateLeft(v,8));
                buffer.flip();
                int n=TileSampler.SIZE>>l;
                cmd.writeToTexture(input,buffer,NativeImage.Format.RGBA,l-first,0,t*(pitch>>l),0,n,n);
            }
            try(var pass=cmd.createRenderPass(()->"Footprint",out,OptionalInt.of(0))) {
                pass.setPipeline(pipe);
                pass.bindTexture("Sampler0",in,sampler);
                pass.draw(0,3);
            }
            cmd.copyTextureToBuffer(output,result,0,()->{},0);
            try(var fence=cmd.createFence()){ require(fence.awaitCompletion(3_000_000_000L),"GPU readback deadline"); }
            int[][] pixels=new int[H/2][W/2];
            try(var mapped=cmd.mapBuffer(result,true,false)) {
                ByteBuffer b=mapped.data().order(ByteOrder.BIG_ENDIAN);
                for(int y=0;y<H/2;y++)for(int x=0;x<W/2;x++)pixels[y][x]=Integer.rotateRight(b.getInt((y*2*W+x*2)*4),8);
            }
            if(first==0 && Boolean.getBoolean("mwtest.timestamps")) {
                try { MipTimings.check(nGroup,cmd,pipe,in,sampler,out); }
                catch(Exception e) { throw new AssertionError(e); }
            }
            return pixels;
        }
    }
    static int error(int a,int b) {
        int d=0;for(int i=0;i<32;i+=8) d=Math.max(d,Math.abs((a>>i&255)-(b>>i&255)));return d;
    }
    static void check(int n){
        int[] palette=new int[256];
        palette[1]=0xffff0000;palette[2]=0xff00ff00;palette[3]=0xff0000ff;
        var s=new TileSampler(palette);
        byte[][] data=new byte[2][128*128];
        for(int y=0;y<128;y++)for(int x=0;x<256;x++){
            int index=y<64 ? 1+((x%n+y%n)&1) : 1+((x/11+y/7)%3);
            if(y>=66&&y<84) index=(y>=72&&y<78) ? (x<60?1:3) : 2;
            data[x>>7][y*128+(x%128)]=(byte)index;
        }
        TileSampler.TileSource source=(x,y)->x<2&&y==0?data[x]:null;
        int mixed=s.build(n,0,0,Mode.MIXED,source)[0][62*192+62];
        int[][][] tiles={s.build(n,0,0,Mode.AUTO,source),s.build(n,1,0,Mode.AUTO,source)};
        int[][] a=run(0,tiles,n,128), b=run(3,tiles,n,128);
        int[][] separate=run(0,tiles,n,192);
        require(Arrays.deepEquals(a,separate),"shared and isolated filters disagree");
        int step=0,seam=0,switchErr=0,motion=0,rotation=0;
        System.out.printf("VERIFY MW%d near=%08x edge=%08x/%08x transition=%08x resolved=%08x reference=%08x%n",n*n,a[0][0],a[1][0],a[1][1],a[0][64],a[0][96],mixed);
        for(int i=0;i<256;i++){
            require(a[1][i]==palette[1+(i%2)],"pixel edge "+i);
            if(i<=32)require(a[0][i]==palette[1],"near "+i);
            if(i>=96&&i<=128)require(error(a[0][i],mixed)<=1,"mix "+i);
            if(i>0 && i<=128)step=Math.max(step,error(a[0][i],a[0][i-1]));
            for(int j:new int[]{2,4,10})seam=Math.max(seam,error(a[j][i],a[j+1][i]));
            if(i>=160) for(int j:new int[]{0,2,3,7})switchErr=Math.max(switchErr,error(a[j][i],b[j][i]));
            if(i>=160)seam=Math.max(seam,error(b[2][i],b[3][i]));
            motion=Math.max(motion,error(a[8][i],mixed));
            rotation=Math.max(rotation,error(a[0][i],a[7][i]));
        }
        // 12 red and 20 blue texels in the long direction. The adjacent
        // green bands are outside the short dimension of the footprint.
        int af=a[9][128];
        int afStep=0;
        for(int i=1;i<256;i++)afStep=Math.max(afStep,error(a[9][i-1],a[9][i]));
        System.out.printf("VERIFY MW%d AF16 32x2=%08x reference=ffa500cf maxStep=%d%n",n*n,af,afStep);
        require(error(af,0xffa500cf)<=1 && afStep<=5,"AF16 thin stripe");
        System.out.printf("VERIFY MW%d max-channel: seam=%d poolChange=%d faceRotation=%d movingPattern=%d maxZoomStep(1/32 octave)=%d%n",n*n,seam,switchErr,rotation,motion,step);
        require(seam<=1&&switchErr<=1&&rotation<=1&&motion<=1&&step<=10,"continuity");
    }
    @Override public void runTest(ClientGameTestContext ctx){
        ctx.runOnClient(mc->{
            var device=RenderSystem.getDevice();
            System.out.println("VERIFY readback device "+device.getBackendName()+" "+device.getRenderer());
            require(device.getBackendName().toLowerCase(Locale.ROOT).contains("vulkan"),"require Vulkan");
            mwview.client.AtlasReadback.check();
            check(2);check(3);
            System.out.println("VERIFY readback complete");
        });
    }
}
