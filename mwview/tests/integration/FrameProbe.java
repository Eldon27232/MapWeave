package checks.mixin;
import checks.FrameTest;
import net.minecraft.client.renderer.entity.ItemFrameRenderer;
import net.minecraft.client.renderer.entity.state.ItemFrameRenderState;
import com.mojang.blaze3d.vertex.PoseStack;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.state.level.CameraRenderState;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
@Mixin(value=ItemFrameRenderer.class,priority=2000)
public class FrameProbe {
    @Inject(method="submit(Lnet/minecraft/client/renderer/entity/state/ItemFrameRenderState;Lcom/mojang/blaze3d/vertex/PoseStack;Lnet/minecraft/client/renderer/SubmitNodeCollector;Lnet/minecraft/client/renderer/state/level/CameraRenderState;)V", at=@At("HEAD"))
    private void frame(ItemFrameRenderState s, PoseStack poses, SubmitNodeCollector col, CameraRenderState camera, CallbackInfo ci) {
        FrameTest.recordFrame(s);
    }
}

// FrameSubmitMixin cancels the vanilla submit for owned pages. Observe the
// page method itself rather than depending on the order of two HEAD hooks.
@Mixin(targets="moyufu.wallmaps.WallView",remap=false)
abstract class WallProbe {
    @Inject(method="submitWall",at=@At("HEAD"))
    private void submit(CallbackInfo ci) { FrameTest.wallSubmissions.incrementAndGet(); }
}
