package mwview.client.mixin;

import com.mojang.renderpearl.api.pipeline.RenderPipeline;
import net.minecraft.client.renderer.RenderPipelines;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

@Mixin(RenderPipelines.class)
public interface PipelineAccess {
    @Invoker("registerOptional")
    static RenderPipeline mwview$optional(RenderPipeline pipeline) {
        throw new AssertionError("Optional pipeline registration unavailable");
    }
}
