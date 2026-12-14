package moyufu.wallmaps.mixin;

import mwview.client.WallRenderer;
import net.minecraft.client.resources.MapTextureManager;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(MapTextureManager.class)
abstract class MapTextureMixin {
    @Inject(method = "resetData", at = @At("HEAD"))
    private void wallmaps$reset(CallbackInfo ci) {
        WallRenderer.resourcesChanged();
    }
}
