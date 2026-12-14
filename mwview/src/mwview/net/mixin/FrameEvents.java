package mwview.net.mixin;

import mwview.net.WallServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.decoration.ItemFrame;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

/** Data changes include rotation and invisibility. Both setDirection and setPos recompute the box. */
@Mixin(ItemFrame.class)
abstract class FrameEvents {
    @Inject(method={"onSyncedDataUpdated", "recalculateBoundingBox"}, at=@At("RETURN"), require=0)
    private void mwview$notifyNetwork(CallbackInfo ci) {
        var frame = (ItemFrame)(Object)this;
        if (frame.level() instanceof ServerLevel level) WallServer.changed(level,frame);
    }
}
