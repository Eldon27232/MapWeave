package third.mixin;

import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.phys.AABB;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import third.Counts;

@Mixin(ItemFrame.class)
abstract class SupportHook {
    @Inject(method="createBoundingBox", at=@At("RETURN"))
    private void third$record(BlockPos pos, Direction dir, boolean full, CallbackInfoReturnable<AABB> cir) {
        if(!full) Counts.calls.merge(((ItemFrame)(Object)this).getId(),1,Integer::sum);
    }
}
