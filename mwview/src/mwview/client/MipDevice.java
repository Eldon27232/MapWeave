package mwview.client;

import com.mojang.blaze3d.pipeline.ColorTargetState;
import com.mojang.blaze3d.pipeline.RenderPipeline;
import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.blaze3d.systems.GpuDevice;
import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.blaze3d.textures.*;
import com.mojang.blaze3d.vertex.DefaultVertexFormat;
import com.mojang.blaze3d.vertex.VertexFormat;
import java.nio.ByteBuffer;
import java.util.IdentityHashMap;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalDouble;
import java.util.OptionalInt;

import net.minecraft.resources.Identifier;
import org.slf4j.LoggerFactory;

/** Render to individual mip views using the game's active device. */
final class MipDevice implements AutoCloseable {
    private static RenderPipeline pipeline;
    private static boolean ready;
    private final GpuDevice device;
    private final int width;
    private final Map<Backend.Page,GpuTextureView[]> targets = new IdentityHashMap<>();
    private GpuTexture source;
    private GpuTextureView view;
    private GpuSampler sampler;

    static void init() {
        ready = false;
        try {
            var shader = Identifier.fromNamespaceAndPath("mwview","core/mip_build");
            if (pipeline == null) pipeline = RenderPipeline.builder()
                    .withLocation(Identifier.fromNamespaceAndPath("mwview","pipeline/mip_build"))
                    .withVertexShader(shader).withFragmentShader(shader)
                    .withVertexFormat(DefaultVertexFormat.EMPTY,VertexFormat.Mode.TRIANGLES)
                    .withColorTargetState(ColorTargetState.DEFAULT).withSampler("Sampler0")
                    .withDepthStencilState(Optional.empty()).withCull(false).build();
            ready = RenderSystem.getDevice().precompilePipeline(pipeline).isValid();
            if (!ready) LoggerFactory.getLogger("MWView").warn("Mip generation shader unavailable, using CPU");
        } catch (RuntimeException | LinkageError | AssertionError error) {
            LoggerFactory.getLogger("MWView").warn("GPU mip generation unavailable, using CPU",error);
        }
    }

    static boolean available() { return ready; }

    MipDevice(int width, int height) {
        device = RenderSystem.getDevice();
        this.width = width;
        try {
            source = device.createTexture("MWView mip source",
                    GpuTexture.USAGE_TEXTURE_BINDING | GpuTexture.USAGE_COPY_DST,
                    TextureFormat.RGBA8, width, height, 1, 1);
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
        if (count <= 0 || count > MipBatch.LIMIT) throw new IllegalArgumentException("Invalid mip batch size");
        var compiled = pipeline;
        if (!ready) throw new IllegalStateException("Mip pipeline unavailable");
        var levels = targets.computeIfAbsent(output, this::attachments);
        var encoder = device.createCommandEncoder();
        encoder.writeToTexture(source,input,NativeImage.Format.RGBA,0,0,0,0,width,rows);
        for (int i = 0; i < levels.length; i++) {
            // Empty clear value preserves all unchanged slots and the page metadata.
            try (var pass = encoder.createRenderPass(() -> "MWView mip build",levels[i],OptionalInt.empty())) {
                pass.setPipeline(compiled);
                pass.bindTexture("Sampler0",view,sampler);
                pass.draw(i * 6 * MipBatch.LIMIT,count * 6);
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
