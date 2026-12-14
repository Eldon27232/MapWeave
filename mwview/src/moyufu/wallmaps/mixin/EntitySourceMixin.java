package moyufu.wallmaps.mixin;

import com.llamalad7.mixinextras.injector.ModifyExpressionValue;
import moyufu.wallmaps.WallTraversal;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.world.entity.Entity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;

/** Project before Carbon's return hook and FastImageFrames' iterable wrapper.
 * Outside the specific extraction call the level's iterable is untouched. */
@Mixin(ClientLevel.class)
abstract class EntitySourceMixin implements WallTraversal.Source {
    @ModifyExpressionValue(method = "entitiesForRendering", require = 1, allow = 1,
        at = @At(value = "INVOKE", target = "Lnet/minecraft/world/level/entity/LevelEntityGetter;getAll()Ljava/lang/Iterable;"))
    private Iterable<Entity> wallmaps$source(Iterable<Entity> entities) {
        return WallTraversal.filter((ClientLevel)(Object)this, entities);
    }
}
