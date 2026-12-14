package checks;

import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.renderpearl.api.GpuFormat;
import com.mojang.renderpearl.api.buffers.GpuBuffer;
import com.mojang.renderpearl.api.commands.CommandEncoder;
import com.mojang.renderpearl.api.pipeline.ColorTargetState;
import com.mojang.renderpearl.api.pipeline.PrimitiveTopology;
import com.mojang.renderpearl.api.pipeline.RenderPipeline;
import com.mojang.renderpearl.api.textures.AddressMode;
import com.mojang.renderpearl.api.textures.FilterMode;
import com.mojang.renderpearl.api.textures.GpuTexture;
import java.nio.ByteBuffer;
import java.util.HashMap;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalDouble;
import mwview.client.mixin.PipelineAccess;
import mwview.sampling.TileSampler;
import net.fabricmc.api.ClientModInitializer;
import net.minecraft.client.renderer.BindGroupLayouts;
import net.minecraft.resources.Identifier;
import static checks.FootprintTest.*;

/** Test-only RenderPearl adapter. Register before the shader reload, not inside the test. */
public final class ProbeDevice implements ClientModInitializer {
    private record Variant(int first, int pitch) {}
    private static final Map<Variant, RenderPipeline> PIPELINES = new HashMap<>();

    @Override public void onInitializeClient() {
        var shader = Identifier.fromNamespaceAndPath("checks", "core/test");
        for (int first : new int[]{0,3}) for (int pitch : new int[]{128,192}) {
            var pipeline = RenderPipeline.builder()
                    .withLocation(Identifier.fromNamespaceAndPath("checks", "pipeline/samples"+first+"_"+pitch))
                    .withVertexShader(shader).withFragmentShader(shader)
                    .withBindGroupLayout(BindGroupLayouts.SAMPLER0)
                    .withPrimitiveTopology(PrimitiveTopology.TRIANGLES)
                    .withColorTargetState(ColorTargetState.DEFAULT)
                    .withDepthStencilState(Optional.empty()).withCull(false)
                    .withShaderDefine("MW_FIRST",first).withShaderDefine("MW_LAST",TileSampler.LEVELS-1)
                    .withShaderDefine("MW_PITCH",pitch).withShaderDefine("MW_AUTO",1)
                    .withShaderDefine("MW_GUTTER",TileSampler.GUTTER).withShaderDefine("MW_SIZE",TileSampler.SIZE)
                    .build();
            PIPELINES.put(new Variant(first, pitch), PipelineAccess.mwview$optional(pipeline));
        }
    }

    static void requireVulkan() {
        var info = RenderSystem.getDevice().getDeviceInfo();
        System.out.println("VERIFY readback device " + info.backendName() + " " + info.name());
        require(info.backendName().equalsIgnoreCase("Vulkan"), "require Vulkan");
    }

    public static void await() { await(RenderSystem.getDevice().createCommandEncoder()); }

    private static void await(CommandEncoder cmd) {
        // Waiting on a fence in the current, unsubmitted Vulkan batch is invalid.
        try (var fence = cmd.createFence()) {
            cmd.submit();
            require(fence.awaitCompletion(5_000_000_000L), "GPU readback deadline");
        }
    }

    public static int[] read(GpuTexture texture, int level) {
        var device = RenderSystem.getDevice();
        var cmd = device.createCommandEncoder();
        int count = texture.getWidth(level) * texture.getHeight(level);
        try (var result = device.createBuffer(() -> "Atlas readback",
                GpuBuffer.USAGE_COPY_DST | GpuBuffer.USAGE_MAP_READ, count * 4)) {
            cmd.copyTextureToBuffer(texture, result, 0, () -> {}, level);
            await(cmd);
            try (var mapped = result.map(true, false)) {
                return decode(mapped.data(), count);
            }
        }
    }

    static int[][] run(int first, int[][][] tiles, int nGroup, int pitch) {
        var device = RenderSystem.getDevice();
        var pipe = RenderSystem.getCompiledPipelineNullable(PIPELINES.get(new Variant(first,pitch)));
        require(pipe != null && !pipe.isClosed(), "probe compilation");
        int size = TileSampler.SIZE >> first;
        var cmd = device.createCommandEncoder();
        try (var input = device.createTexture("Test map", GpuTexture.USAGE_TEXTURE_BINDING | GpuTexture.USAGE_COPY_DST,
                    GpuFormat.RGBA8_UNORM, size+(pitch>>first), size, 1, TileSampler.LEVELS-first);
             var in = device.createTextureView(input);
             var output = device.createTexture("Read pixels", GpuTexture.USAGE_RENDER_ATTACHMENT | GpuTexture.USAGE_COPY_SRC,
                    GpuFormat.RGBA8_UNORM, W, H, 1, 1);
             var out = device.createTextureView(output);
             var sampler = device.createSampler(AddressMode.CLAMP_TO_EDGE, AddressMode.CLAMP_TO_EDGE,
                    FilterMode.LINEAR, FilterMode.LINEAR, first==0 ? 2 : 1, OptionalDouble.of(first==0 ? 5 : 3))) {
            ByteBuffer buffer = ByteBuffer.allocateDirect(size*size*4);
            for (int t=0; t<2; t++) for (int l=first; l<TileSampler.LEVELS; l++) {
                buffer.clear();
                for (int argb : tiles[t][l]) buffer.putInt(Integer.rotateLeft(argb,8));
                buffer.flip();
                int n = TileSampler.SIZE >> l;
                cmd.writeToTexture(input,buffer,l-first,0,t*(pitch>>l),0,n,n);
            }
            try (var pass = cmd.createRenderPass(() -> "Footprint",out,Optional.empty())) {
                pass.setPipeline(pipe);
                pass.setUniform("Sampler0",in,sampler);
                pass.draw(3,1,0,0);
            }
            return sampleQuadOrigins(read(output, 0));
        }
    }
}
