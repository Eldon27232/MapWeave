package moyufu.wallmaps.mixin;

import net.minecraft.client.renderer.block.dispatch.BlockStateModel;
import net.minecraft.client.renderer.block.model.BlockStateModelWrapper;
import org.joml.Matrix4fc;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

@Mixin(BlockStateModelWrapper.class)
public interface FrameModelAccess {
    @Accessor("model") BlockStateModel wallmaps$model();
    @Accessor("transformation") Matrix4fc wallmaps$transform();
}
