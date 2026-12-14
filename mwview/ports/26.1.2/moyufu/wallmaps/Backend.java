package moyufu.wallmaps;

import com.mojang.blaze3d.vertex.PoseStack;
import com.mojang.math.Axis;
import net.minecraft.client.renderer.block.BlockModelRenderState;

public final class Backend {
    public static final String EXTRACTOR = "net.minecraft.client.renderer.LevelRenderer";
    static void rotate(PoseStack stack, Axis axis, float angle) { stack.mulPose(axis.rotationDegrees(angle)); }
    static int modelLight(BlockModelRenderState model, int light) { return light; }
    static net.minecraft.world.entity.EntityType<?> frameType(boolean glow) {
        return glow ? net.minecraft.world.entity.EntityType.GLOW_ITEM_FRAME : net.minecraft.world.entity.EntityType.ITEM_FRAME;
    }
}
