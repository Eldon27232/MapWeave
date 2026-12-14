package mwview.client;

import com.mojang.blaze3d.pipeline.RenderPipeline;
import com.mojang.blaze3d.systems.GpuDevice;
import com.mojang.blaze3d.systems.RenderSystem;
import mwview.Mode;
import mwview.client.mixin.SamplingTypeAccess;
import mwview.sampling.TileSampler;
import net.fabricmc.fabric.api.resource.v1.ResourceLoader;
import net.fabricmc.fabric.api.resource.v1.reloader.ResourceReloaderKeys;
import net.minecraft.client.renderer.RenderPipelines;
import net.minecraft.client.renderer.rendertype.RenderSetup;
import net.minecraft.client.renderer.rendertype.RenderType;
import net.minecraft.client.renderer.rendertype.RenderTypes;
import net.minecraft.resources.Identifier;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.resources.ResourceManagerReloadListener;
import org.slf4j.LoggerFactory;

import java.util.HashMap;
import java.util.Map;

/** Both wall variants decode frame metadata. Only AUTO performs the software filter. */
public final class WallSampling {
    private static final Map<Identifier, RenderType> PAGES = new HashMap<>();
    private static final Map<AtlasLayout.Variant, RenderPipeline> PIPELINES = new HashMap<>();
    private static boolean failed;

    private WallSampling() {}

    static void init() {
        var loader = ResourceLoader.get(PackType.CLIENT_RESOURCES);
        var id = Identifier.fromNamespaceAndPath("mwview","wall_sampling");
        loader.registerReloadListener(id, (ResourceManagerReloadListener) manager -> {
            // The shader manager has just cleared the device cache. Warm all
            // variants during resource loading, outside the first frame of the wall.
            failed = false;
            if (MipOptions.GPU) MipDevice.init();
            try {
                var device = RenderSystem.getDevice();
                for (boolean shared : new boolean[]{false, true}) {
                    prepare(device, new AtlasLayout.Variant(false, shared));
                    prepare(device, new AtlasLayout.Variant(true, shared));
                }
            } catch (RuntimeException | LinkageError | AssertionError error) {
                fallback(error);
            }
        });
        loader.addListenerOrdering(ResourceReloaderKeys.Client.SHADERS,id);
    }

    private static RenderPipeline prepare(GpuDevice device, AtlasLayout.Variant variant) {
        var pipeline = PIPELINES.computeIfAbsent(variant, WallSampling::pipeline);
        if (!device.precompilePipeline(pipeline).isValid())
            throw new IllegalStateException("Unsupported map sampling pipeline");
        return pipeline;
    }

    private static void fallback(Throwable error) {
        PAGES.clear();
        failed = true;
        LoggerFactory.getLogger("MWView").warn("Wall pipeline unavailable, keeping vanilla maps",error);
    }

    static boolean available(Identifier page) { return !failed && PAGES.containsKey(page); }

    public static RenderType type(Identifier page) {
        RenderType type = PAGES.get(page);
        return type != null ? type : RenderTypes.text(page);
    }

    static void unbind(Identifier page) { PAGES.remove(page); }

    static void bind(GpuDevice device, Identifier page, boolean shared) {
        if (failed) return;
        try {
            var variant = new AtlasLayout.Variant(WallRenderer.mode() == Mode.AUTO, shared);
            var pipeline = PIPELINES.get(variant);
            if (pipeline == null) pipeline = prepare(device, variant);
            var setup = RenderSetup.builder(pipeline).withTexture("Sampler0",page)
                    .useLightmap().bufferSize(RenderType.SMALL_BUFFER_SIZE).createRenderSetup();
            PAGES.put(page, SamplingTypeAccess.mwview$create("mwview_wall",setup));
        } catch (RuntimeException | LinkageError | AssertionError error) {
            fallback(error);
        }
    }

    private static RenderPipeline pipeline(AtlasLayout.Variant variant) {
        var text = RenderPipelines.TEXT;
        var shader = Identifier.fromNamespaceAndPath("mwview", "core/wall");
        var builder = RenderPipeline.builder()
                .withLocation(Identifier.fromNamespaceAndPath("mwview", variant.pipeline()))
                .withVertexShader(shader)
                .withFragmentShader(shader)
                .withVertexFormat(text.getVertexFormat(),text.getVertexFormatMode())
                .withColorTargetState(text.getColorTargetState())
                .withDepthStencilState(text.getDepthStencilState())
                .withCull(text.isCull()).withPolygonMode(text.getPolygonMode())
                .withShaderDefine("MW_AUTO", variant.adaptive() ? 1 : 0)
                .withShaderDefine("MW_PITCH", variant.pitch())
                .withShaderDefine("MW_LAST",MipOptions.LEVELS-1)
                .withShaderDefine("MW_GUTTER",TileSampler.GUTTER)
                .withShaderDefine("MW_SIZE",TileSampler.SIZE);
        text.getSamplers().forEach(builder::withSampler);
        text.getUniforms().forEach(u -> builder.withUniform(u.name(),u.type()));
        return builder.build();
    }
}
