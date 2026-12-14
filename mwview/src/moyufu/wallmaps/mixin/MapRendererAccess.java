package moyufu.wallmaps.mixin;

import net.minecraft.client.renderer.MapRenderer;
import net.minecraft.client.renderer.state.MapRenderState.MapDecorationRenderState;
import net.minecraft.world.level.saveddata.maps.MapDecoration;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

@Mixin(MapRenderer.class)
public interface MapRendererAccess {
    @Invoker("extractDecorationRenderState")
    MapDecorationRenderState wallmaps$decoration(MapDecoration decoration);
}
