package checks.mixin;

import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

// Keep client codecs loaded in the shared process, but disable all companion
// server registration and processing, including handshake and map scanning.
@Mixin(targets="mwview.net.WallServer",remap=false)
public class NoPeer {
    @Inject(method="init()V",at=@At(value="INVOKE",target="Lmwview/net/Wire;register()V",shift=At.Shift.AFTER),cancellable=true)
    private static void clientOnly(CallbackInfo ci) {
        System.out.println("VERIFY test suppressing server networking and frame index");
        ci.cancel();
    }
}
