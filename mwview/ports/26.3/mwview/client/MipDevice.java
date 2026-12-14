package mwview.client;

import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.renderpearl.api.GpuFormat;
import com.mojang.renderpearl.api.device.GpuDevice;
import com.mojang.renderpearl.api.pipeline.ColorTargetState;
import com.mojang.renderpearl.api.pipeline.PrimitiveTopology;
import com.mojang.renderpearl.api.pipeline.RenderPipeline;
import com.mojang.renderpearl.api.textures.AddressMode;
import com.mojang.renderpearl.api.textures.FilterMode;
import com.mojang.renderpearl.api.textures.GpuSampler;
import com.mojang.renderpearl.api.textures.GpuTexture;
import com.mojang.renderpearl.api.textures.GpuTextureView;
import java.nio.ByteBuffer;
import java.util.IdentityHashMap;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalDouble;
import mwview.client.mixin.PipelineAccess;

import net.minecraft.client.renderer.BindGroupLayouts;
import net.minecraft.resources.Identifier;

/** One packed upload and one draw per destination level, independent of dirty tile count. */
final class MipDevice implements AutoCloseable {
    private static final int BATCH = MipBatch.LIMIT;
    private static RenderPipeline pipeline;
    private final GpuDevice device;
    private final int width;
    private final Map<Backend.Page,GpuTextureView[]> targets = new IdentityHashMap<>();
    private GpuTexture source;
    private GpuTextureView view;
    private GpuSampler sampler;

    static void init() {
        if (pipeline != null) return;
        var shader = Identifier.fromNamespaceAndPath("mwview", "core/mip_build");
        pipeline = PipelineAccess.mwview$optional(RenderPipeline.builder()
                .withLocation(Identifier.fromNamespaceAndPath("mwview", "pipeline/mip_build"))
                .withVertexShader(shader).withFragmentShader(shader)
                .withBindGroupLayout(BindGroupLayouts.SAMPLER0)
                .withPrimitiveTopology(PrimitiveTopology.TRIANGLES)
                .withColorTargetState(ColorTargetState.DEFAULT)
                .withDepthStencilState(Optional.empty()).withCull(false).build());
    }

    static boolean available() {
        if (pipeline == null) return false;
        var compiled = RenderSystem.getCompiledPipelineNullable(pipeline);
        return compiled != null && !compiled.isClosed();
    }

    MipDevice(int width, int height) {
        device = RenderSystem.getDevice();
        this.width = width;
        try {
            source = device.createTexture("MWView mip source",
                    GpuTexture.USAGE_TEXTURE_BINDING | GpuTexture.USAGE_COPY_DST,
                    GpuFormat.RGBA8_UNORM, width, height, 1, 1);
            view = device.createTextureView(source);
            sampler = device.createSampler(AddressMode.CLAMP_TO_EDGE, AddressMode.CLAMP_TO_EDGE,
                    FilterMode.NEAREST, FilterMode.NEAREST, 1, OptionalDouble.empty());
        } catch (RuntimeException | Error e) {
            close();
            throw e;
        }
    }

    private GpuTextureView[] attachments(Backend.Page output) {
        var levels = new GpuTextureView[MipOptions.LEVELS];
        try {
            for (int i = 0; i < levels.length; i++)
                levels[i] = device.createTextureView(output.getTexture(),i,1);
            return levels;
        } catch (RuntimeException | Error e) {
            closeViews(levels);
            throw e;
        }
    }

    void generate(Backend.Page output, ByteBuffer input, int rows, int count) {
        if (count <= 0 || count > BATCH) throw new IllegalArgumentException("Invalid mip batch size");
        var compiled = RenderSystem.getCompiledPipelineNullable(pipeline);
        if (compiled == null || compiled.isClosed()) throw new IllegalStateException("Mip pipeline unavailable");
        var levels = targets.computeIfAbsent(output, this::attachments);
        var encoder = device.createCommandEncoder();
        encoder.writeToTexture(source,input,0,0,0,0,width,rows);
        for (int i = 0; i < levels.length; i++) {
            // Empty clear value preserves all unchanged slots and the page metadata.
            try (var pass = encoder.createRenderPass(() -> "MWView mip build",levels[i],Optional.empty())) {
                pass.setPipeline(compiled);
                pass.setUniform("Sampler0",view,sampler);
                pass.draw(count * 6,1,i * 6 * BATCH,0);
            }
        }
    }

    private static void closeViews(GpuTextureView[] levels) {
        if (levels != null) for (var level : levels) if (level != null) level.close();
    }

    void release(Backend.Page output) { closeViews(targets.remove(output)); }

    @Override public void close() {
        targets.values().forEach(MipDevice::closeViews);
        targets.clear();
        if (sampler != null) { sampler.close(); sampler = null; }
        if (view != null) { view.close(); view = null; }
        if (source != null) { source.close(); source = null; }
    }
}
