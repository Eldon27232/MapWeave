package moyufu.wallmaps.mixin;

import mwview.client.WallRenderer;
import moyufu.wallmaps.WallTraversal;
import net.minecraft.client.Minecraft;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.phys.Vec3;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Pseudo;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/** A frame belongs either to the section bake or to the normal extraction path, never both. */
@Pseudo
@Mixin(targets = "fastimageframes.bake.BakedFrames", remap = false)
abstract class FastImageFramesMixin implements WallTraversal.BakeHook {
    @Inject(method = "signature(Lnet/minecraft/client/Minecraft;Lnet/minecraft/world/entity/decoration/ItemFrame;Lnet/minecraft/world/phys/Vec3;)I",
        at = @At("HEAD"), cancellable = true)
    private void wallmaps$leaveMapFrames(Minecraft mc, ItemFrame frame, Vec3 camera, CallbackInfoReturnable<Integer> cir) {
        if (WallRenderer.reserved(frame)) cir.setReturnValue(0); // FIF's NOT_BAKEABLE
    }

    @Inject(method = "bakePending()V", at = @At("RETURN"))
    private void wallmaps$afterBake(CallbackInfo ci) { WallRenderer.bakesUpdated(); }
}
