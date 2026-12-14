package mwview.server.mixin;

import com.llamalad7.mixinextras.injector.wrapoperation.Operation;
import com.llamalad7.mixinextras.injector.wrapoperation.WrapOperation;
import com.llamalad7.mixinextras.sugar.Local;
import java.util.List;
import mwview.server.WallControl;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.decoration.BlockAttachedEntity;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.level.saveddata.maps.MapFrame;
import net.minecraft.world.level.saveddata.maps.MapItemSavedData;
import net.minecraft.world.phys.AABB;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(ItemFrame.class)
abstract class FrameEvents {
    @Inject(method="onSyncedDataUpdated",at=@At("RETURN"),require=0)
    private void mwview$frameChanged(CallbackInfo ci) {
        WallControl.changed((ItemFrame)(Object)this);
    }
}

@Mixin(BlockAttachedEntity.class)
abstract class PositionEvents {
    @Inject(method="setPos(DDD)V",at=@At("RETURN"),require=0)
    private void mwview$positionChanged(CallbackInfo ci) {
        if ((Object)this instanceof ItemFrame frame) WallControl.changed(frame);
    }
}

/** Do not cache a survival decision. The world, border and overlapping entities remain live. */
@Mixin(ItemFrame.class)
abstract class SupportCache {
    @WrapOperation(method="getPopBox",at=@At(value="INVOKE",
            target="Lnet/minecraft/world/entity/decoration/ItemFrame;createBoundingBox(Lnet/minecraft/core/BlockPos;Lnet/minecraft/core/Direction;Z)Lnet/minecraft/world/phys/AABB;"),require=0)
    private AABB mwview$popBox(ItemFrame frame, BlockPos pos, Direction face, boolean full, Operation<AABB> original) {
        if (full) return original.call(frame,pos,face,true);
        var cached = WallControl.box(frame,pos,face,null);
        if (cached != null) return cached;
        var result = original.call(frame,pos,face,false);
        WallControl.box(frame,pos,face,result);
        return result;
    }
}

@Mixin(targets="net.minecraft.server.level.ChunkMap$TrackedEntity")
abstract class TrackingCache {
    @WrapOperation(method="getEffectiveRange",at=@At(value="INVOKE",
            target="Lnet/minecraft/world/entity/Entity;getIndirectPassengers()Ljava/lang/Iterable;"),require=0)
    private Iterable<Entity> mwview$passengers(Entity entity, Operation<Iterable<Entity>> original) {
        if (entity instanceof ItemFrame frame && WallControl.emptyPassengers(frame)) return List.of();
        return original.call(entity);
    }
}

/** Only share the immutable frame key. Preserve decoration dirtiness and all per-player packets. */
@Mixin(MapItemSavedData.class)
abstract class MarkerCache {
    @WrapOperation(method="tickCarriedBy",at=@At(value="INVOKE",
            target="Lnet/minecraft/world/level/saveddata/maps/MapFrame;frameId(Lnet/minecraft/core/BlockPos;)Ljava/lang/String;"),require=0)
    private String mwview$marker(BlockPos pos, Operation<String> original, @Local(argsOnly=true) ItemFrame frame) {
        var key = WallControl.marker(frame,pos,null);
        if (key != null) return key;
        var result = original.call(pos);
        WallControl.marker(frame,pos,result);
        return result;
    }

    @WrapOperation(method="tickCarriedBy",at=@At(value="INVOKE",ordinal=1,
            target="Lnet/minecraft/world/level/saveddata/maps/MapFrame;getId()Ljava/lang/String;"),require=0)
    private String mwview$markerId(MapFrame current, Operation<String> original, @Local(argsOnly=true) ItemFrame frame) {
        var key = WallControl.marker(frame,current.pos(),null);
        return key == null ? original.call(current) : key;
    }
}
