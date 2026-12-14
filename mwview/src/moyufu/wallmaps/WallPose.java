package moyufu.wallmaps;

import com.mojang.blaze3d.vertex.PoseStack;
import com.mojang.math.Axis;
import net.minecraft.core.Direction;

/** Shared by the picture and marker paths after the dispatcher offset cancels. */
final class WallPose {
    private WallPose() {}

    static float plane(boolean invisible) { return invisible ? .5F : .4375F; }

    static void orient(PoseStack stack, Direction direction) {
        if (direction.getAxis().isHorizontal()) {
            Backend.rotate(stack, Axis.YP, 180F - direction.toYRot());
        } else {
            Backend.rotate(stack, Axis.XP, -90F * direction.getAxisDirection().getStep());
            Backend.rotate(stack, Axis.YP, 180F);
        }
    }

    static void map(PoseStack stack, int x, int y, int rotation, float z) {
        stack.translate(x, y, z);
        Backend.rotate(stack, Axis.ZP, rotation * 90F + 180F);
        stack.scale(1F / 128F, 1F / 128F, 1F / 128F);
        stack.translate(-64, -64, -1);
    }
}
