package moyufu.wallmaps.mixin;

import com.mojang.blaze3d.vertex.PoseStack;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.entity.EntityRenderer;
import net.minecraft.client.renderer.entity.state.EntityRenderState;
import net.minecraft.client.renderer.state.level.CameraRenderState;
import net.minecraft.network.chat.Component;
import net.minecraft.world.entity.Entity;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Invoker;

@Mixin(EntityRenderer.class)
public interface NameAccess {
    @Invoker("shouldShowName") boolean wallmaps$show(Entity frame, double distanceSq);
    @Invoker("getNameTag") Component wallmaps$name(Entity frame);
    @Invoker("submitNameDisplay") void wallmaps$label(EntityRenderState state, PoseStack pose,
            SubmitNodeCollector output, CameraRenderState camera);
}
