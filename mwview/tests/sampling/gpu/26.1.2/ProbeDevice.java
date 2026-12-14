package checks;

import com.mojang.blaze3d.buffers.GpuBuffer;
import com.mojang.blaze3d.pipeline.*;
import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.blaze3d.textures.*;
import com.mojang.blaze3d.vertex.*;
import java.nio.*;
import java.util.*;
import mwview.sampling.TileSampler;
import net.minecraft.resources.Identifier;
import static checks.FootprintTest.*;

/** The 26.1.2 Blaze3D adapter. No runtime dependencies besides the game. */
public final class ProbeDevice {
    static void requireVulkan() {
        var device = RenderSystem.getDevice();
        System.out.println("VERIFY readback device " + device.getBackendName() + " " + device.getRenderer());
        require(device.getBackendName().toLowerCase(Locale.ROOT).contains("vulkan"), "require Vulkan");
    }

    public static int[] read(GpuTexture texture, int level) {
        var device = RenderSystem.getDevice();
        var cmd = device.createCommandEncoder();
        int count = texture.getWidth(level) * texture.getHeight(level);
        try (var result = device.createBuffer(() -> "Atlas readback",
                GpuBuffer.USAGE_COPY_DST | GpuBuffer.USAGE_MAP_READ, count * 4)) {
            cmd.copyTextureToBuffer(texture, result, 0, () -> {}, level);
            await();
            try (var mapped = cmd.mapBuffer(result, true, false)) {
                return decode(mapped.data(), count);
            }
        }
    }

    public static void await() {
        try (var fence = RenderSystem.getDevice().createCommandEncoder().createFence()) {
            require(fence.awaitCompletion(5_000_000_000L), "GPU readback deadline");
        }
    }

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
             var sampler=device.createSampler(AddressMode.CLAMP_TO_EDGE,AddressMode.CLAMP_TO_EDGE,FilterMode.LINEAR,FilterMode.LINEAR,first==0?2:1,OptionalDouble.of(first==0?5:3))) {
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
            int[][] pixels = sampleQuadOrigins(read(output, 0));
            if(first==0 && Boolean.getBoolean("mwtest.timestamps")) {
                try { MipTimings.check(nGroup,cmd,pipe,in,sampler,out); }
                catch(Exception e) { throw new AssertionError(e); }
            }
            return pixels;
        }
    }
}
