package mwview.client.mixin;

import net.minecraft.client.renderer.rendertype.RenderSetup;
import net.minecraft.client.renderer.rendertype.RenderType;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

@Mixin(RenderType.class)
public interface SamplingTypeAccess {
    @Invoker("create")
    static RenderType mwview$create(String name, RenderSetup setup) {
        throw new AssertionError("RenderType factory unavailable");
    }
}
