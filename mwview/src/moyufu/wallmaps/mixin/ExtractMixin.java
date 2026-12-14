package moyufu.wallmaps.mixin;

import com.llamalad7.mixinextras.injector.wrapoperation.WrapOperation;
import com.llamalad7.mixinextras.injector.wrapmethod.WrapMethod;
import com.llamalad7.mixinextras.injector.wrapoperation.Operation;
import moyufu.wallmaps.Backend;
import moyufu.wallmaps.WallTraversal;
import mwview.client.WallRenderer;
import net.minecraft.client.Camera;
import net.minecraft.client.DeltaTracker;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.renderer.culling.Frustum;
import net.minecraft.client.renderer.state.level.LevelRenderState;
import net.minecraft.world.entity.Entity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.Unique;
import org.spongepowered.asm.mixin.injection.At;

/** Only the visible-entity loop consumes the projected view. All other callers see the original level. */
@Mixin(targets = Backend.EXTRACTOR, priority = 500)
abstract class ExtractMixin {
    @Shadow private ClientLevel level;
    @Unique private boolean wallmaps$enabled, wallmaps$projected;

    @WrapMethod(method = "extractVisibleEntities", require = 0)
    private void wallmaps$extract(Camera camera, Frustum frustum, DeltaTracker delta,
                                  LevelRenderState output, Operation<Void> original) {
        boolean outer = wallmaps$enabled, prior = wallmaps$projected;
        wallmaps$enabled = !outer && WallTraversal.canPrepare(level);
        wallmaps$projected = false;
        try {
            if (wallmaps$enabled) WallRenderer.prepare(camera, frustum, delta.getGameTimeDeltaPartialTick(true));
            original.call(camera, frustum, delta, output);
            if (wallmaps$projected) WallRenderer.emit(output);
        } finally {
            wallmaps$enabled = outer;
            wallmaps$projected = prior;
        }
    }

    @WrapOperation(method = "extractVisibleEntities", require = 0, allow = 1,
            at = @At(value = "INVOKE", target = "Lnet/minecraft/client/multiplayer/ClientLevel;entitiesForRendering()Ljava/lang/Iterable;"))
    private Iterable<Entity> wallmaps$entities(ClientLevel source, Operation<Iterable<Entity>> original) {
        if (!wallmaps$enabled || !WallRenderer.hasActive() || source != level) return original.call(source);
        WallTraversal.enter(source);
        try {
            return original.call(source);
        } finally {
            wallmaps$projected = WallTraversal.leave();
        }
    }
}
