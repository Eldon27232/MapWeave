package mwview.client;

import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.renderpearl.api.device.GpuDevice;
import com.mojang.renderpearl.api.pipeline.RenderPipeline;
import mwview.Mode;
import mwview.client.mixin.PipelineAccess;
import mwview.client.mixin.SamplingTypeAccess;
import mwview.sampling.TileSampler;
import net.minecraft.client.renderer.RenderPipelines;
import net.minecraft.client.renderer.rendertype.RenderSetup;
import net.minecraft.client.renderer.rendertype.RenderType;
import net.minecraft.client.renderer.rendertype.RenderTypes;
import net.minecraft.resources.Identifier;
import org.slf4j.LoggerFactory;

import java.util.HashMap;
import java.util.Map;

/** RenderPearl compiles registered pipelines during resource loading on the active backend. */
public final class WallSampling {
    private record Page(RenderPipeline pipeline, RenderType type) {}
    private static final Map<Identifier, Page> PAGES = new HashMap<>();
    private static final Map<AtlasLayout.Variant, RenderPipeline> PIPELINES = new HashMap<>();

    private WallSampling() {}

    static void init() {
        try {
            if (MipOptions.GPU) MipDevice.init();
        } catch (RuntimeException | LinkageError | AssertionError error) {
            LoggerFactory.getLogger("MWView").warn("GPU mip generation unavailable, using CPU",error);
        }
        try {
            for (boolean adaptive : new boolean[]{false, true}) for (boolean shared : new boolean[]{false, true}) {
                var variant = new AtlasLayout.Variant(adaptive, shared);
                PIPELINES.put(variant, PipelineAccess.mwview$optional(pipeline(variant)));
            }
        } catch (RuntimeException | LinkageError | AssertionError error) {
            LoggerFactory.getLogger("MWView").warn("Wall pipeline unavailable, keeping vanilla maps",error);
        }
    }

    static boolean available(Identifier page) {
        Page p = PAGES.get(page);
        return p != null && RenderSystem.getCompiledPipelineNullable(p.pipeline()) != null;
    }

    public static RenderType type(Identifier page) {
        return available(page) ? PAGES.get(page).type() : RenderTypes.text(page);
    }

    static void unbind(Identifier page) { PAGES.remove(page); }

    static void bind(GpuDevice device, Identifier page, boolean shared) {
        var variant = new AtlasLayout.Variant(WallRenderer.mode() == Mode.AUTO, shared);
        RenderPipeline pipeline = PIPELINES.get(variant);
        if (pipeline == null) return;
        try {
            var setup = RenderSetup.builder(pipeline).withTexture("Sampler0",page)
                    .useLightmap().createRenderSetup();
            PAGES.put(page, new Page(pipeline, SamplingTypeAccess.mwview$create("mwview_wall",setup)));
        } catch (RuntimeException | LinkageError | AssertionError error) {
            LoggerFactory.getLogger("MWView").warn("Cannot bind wall sampling for {}",page,error);
        }
    }

    private static RenderPipeline pipeline(AtlasLayout.Variant variant) {
        var text = RenderPipelines.TEXT;
        var shader = Identifier.fromNamespaceAndPath("mwview", "core/wall");
        var builder = RenderPipeline.builder()
                .withLocation(Identifier.fromNamespaceAndPath("mwview", variant.pipeline()))
                .withVertexShader(shader)
                .withFragmentShader(shader)
                .withVertexBinding(0,text.getVertexFormatBinding(0))
                .withPrimitiveTopology(text.getPrimitiveTopology())
                .withColorTargetState(text.getColorTargetStates().getFirst())
                .withDepthStencilState(text.getDepthStencilState())
                .withCull(text.isCull()).withPolygonMode(text.getPolygonMode())
                .withShaderDefine("MW_AUTO", variant.adaptive() ? 1 : 0)
                .withShaderDefine("MW_PITCH", variant.pitch())
                .withShaderDefine("MW_LAST",MipOptions.LEVELS-1)
                .withShaderDefine("MW_GUTTER",TileSampler.GUTTER)
                .withShaderDefine("MW_SIZE",TileSampler.SIZE);
        text.getBindGroupLayouts().forEach(builder::withBindGroupLayout);
        return builder.build();
    }
}
