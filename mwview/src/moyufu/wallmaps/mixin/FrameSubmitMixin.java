package moyufu.wallmaps.mixin;

import com.mojang.blaze3d.vertex.PoseStack;
import moyufu.wallmaps.WallView;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.entity.ItemFrameRenderer;
import net.minecraft.client.renderer.entity.state.ItemFrameRenderState;
import net.minecraft.client.renderer.state.level.CameraRenderState;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(value = ItemFrameRenderer.class, priority = 1500)
abstract class FrameSubmitMixin implements WallView.Sink {
    @Inject(method = "submit(Lnet/minecraft/client/renderer/entity/state/ItemFrameRenderState;Lcom/mojang/blaze3d/vertex/PoseStack;Lnet/minecraft/client/renderer/SubmitNodeCollector;Lnet/minecraft/client/renderer/state/level/CameraRenderState;)V",
        at = @At("HEAD"), cancellable = true)
    private void wallmaps$submit(ItemFrameRenderState state, PoseStack pose, SubmitNodeCollector output,
                                 CameraRenderState camera, CallbackInfo ci) {
        if (state instanceof WallView wall) {
            wall.submitWall(pose, output, camera, (NameAccess) this);
            ci.cancel();
        }
    }
}
