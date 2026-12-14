package mwview.client.mixin;

import mwview.client.WallRenderer;
import net.minecraft.client.multiplayer.ClientChunkCache;
import net.minecraft.client.multiplayer.ClientPacketListener;
import net.minecraft.core.SectionPos;
import net.minecraft.network.protocol.game.ClientboundMapItemDataPacket;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.world.entity.decoration.BlockAttachedEntity;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.level.LightLayer;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(ItemFrame.class)
abstract class FrameDataMixin implements WallRenderer.FrameEvents {
    @Inject(method = "recalculateBoundingBox", at = @At("RETURN"), require = 1)
    private void mwview$orientation(CallbackInfo ci) {
        var frame = (ItemFrame) (Object) this;
        if (frame.level().isClientSide()) WallRenderer.changed(frame);
    }

    @Inject(method = "onSyncedDataUpdated", at = @At("RETURN"), require = 1)
    private void mwview$changed(EntityDataAccessor<?> field, CallbackInfo ci) {
        var frame = (ItemFrame) (Object) this;
        if (frame.level().isClientSide()) WallRenderer.changed(frame);
    }
}

@Mixin(BlockAttachedEntity.class)
abstract class PositionMixin implements WallRenderer.PositionEvents {
    @Inject(method = "setPos(DDD)V", at = @At("RETURN"), require = 1)
    private void mwview$position(double x, double y, double z, CallbackInfo ci) {
        if ((Object) this instanceof ItemFrame frame && frame.level().isClientSide())
            WallRenderer.changed(frame);
    }
}

@Mixin(ClientPacketListener.class)
abstract class MapPacketMixin implements WallRenderer.MapEvents {
    @Inject(method = "handleMapItemData", at = @At("TAIL"), require = 1)
    private void mwview$changed(ClientboundMapItemDataPacket packet, CallbackInfo ci) {
        WallRenderer.mapChanged(packet.mapId(), packet.colorPatch().isPresent(),
                packet.decorations().isPresent(), packet.locked());
    }
}

@Mixin(ClientChunkCache.class)
abstract class LightUpdates implements WallRenderer.LightEvents {
    @Inject(method = "onLightUpdate", at = @At("RETURN"), require = 1)
    private void mwview$lighting(LightLayer layer, SectionPos section, CallbackInfo ci) {
        WallRenderer.relight(section);
    }
}
