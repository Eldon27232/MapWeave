package moyufu.wallmaps;

import com.mojang.blaze3d.vertex.PoseStack;
import com.mojang.math.Axis;
import net.minecraft.client.renderer.block.BlockModelRenderState;
import net.minecraft.util.LightCoordsUtil;

public final class Backend {
    public static final String EXTRACTOR = "net.minecraft.client.renderer.extract.LevelExtractor";
    static void rotate(PoseStack stack, Axis axis, float angle) { stack.rotateDegrees(axis, angle); }
    static int modelLight(BlockModelRenderState model, int light) { return LightCoordsUtil.max(light, model.blockLightCoords); }
    static net.minecraft.world.entity.EntityType<?> frameType(boolean glow) {
        return glow ? net.minecraft.world.entity.EntityTypes.GLOW_ITEM_FRAME : net.minecraft.world.entity.EntityTypes.ITEM_FRAME;
    }
}
