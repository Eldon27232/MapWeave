package mwview.client;

import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.blaze3d.systems.GpuDevice;
import com.mojang.blaze3d.systems.RenderSystem;
import com.mojang.blaze3d.textures.AddressMode;
import com.mojang.blaze3d.textures.FilterMode;
import com.mojang.blaze3d.textures.GpuTexture;
import com.mojang.blaze3d.textures.TextureFormat;
import mwview.Mode;
import net.minecraft.client.Minecraft;
import net.minecraft.client.renderer.texture.AbstractTexture;
import net.minecraft.resources.Identifier;

import java.nio.ByteBuffer;
import com.mojang.blaze3d.pipeline.RenderTarget;
import com.mojang.blaze3d.vertex.PoseStack;
import com.mojang.math.Axis;
import net.minecraft.client.Camera;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.renderer.LevelRenderer;
import net.minecraft.core.BlockPos;
import net.fabricmc.loader.api.FabricLoader;
import java.util.OptionalDouble;

import static mwview.client.MipOptions.LEVELS;

/** Use the active game device. Never open a second graphics context or switch drivers. */
final class Backend {
    static boolean vulkan() {
        return RenderSystem.getDevice().getBackendName().equalsIgnoreCase("Vulkan");
    }
    static String name() {
        String name = RenderSystem.getDevice().getBackendName();
        return !vulkan() && FabricLoader.getInstance().isModLoaded("iris") ? name + "+Iris" : name;
    }
    static Camera camera(Minecraft mc) { return mc.gameRenderer.getMainCamera(); }
    static RenderTarget target(Minecraft mc) { return mc.getMainRenderTarget(); }
    static boolean visible(LevelRenderer renderer, BlockPos p) { return renderer.isSectionCompiledAndVisible(p); }
    static int light(ClientLevel level, BlockPos pos) { return LevelRenderer.getLightCoords(level,pos); }
    static void rotate(PoseStack pose, Axis axis, float angle) { pose.mulPose(axis.rotationDegrees(angle)); }

    static int maxTextureSize() {
        return RenderSystem.getDevice().getMaxTextureSize();
    }

    static void upload(Page page, ByteBuffer[] mips, AtlasLayout.Region region, ByteBuffer scratch) {
        var encoder = RenderSystem.getDevice().createCommandEncoder();
        for (int level = 0; level < LEVELS; level++) {
            encoder.writeToTexture(page.getTexture(), region.pixels(level, mips[level], scratch), NativeImage.Format.RGBA,
                    level, 0, region.x(level), region.y(level), region.width(level), region.height(level));
        }
    }

    static void metadata(Page page, ByteBuffer pixels, int x, int y, int width) {
        RenderSystem.getDevice().createCommandEncoder().writeToTexture(page.getTexture(), pixels,
                NativeImage.Format.RGBA, 0, 0, x, y, width, 1);
    }

    static final class Page extends AbstractTexture {
        final Identifier id;

        Page(GpuDevice device, Identifier id, AtlasLayout layout, boolean renderable) {
            this.id = id;
            // AUTO integrates its own taps via texelFetch. The other two modes
            // use textureGrad. Keep a full texel of padding for hardware 2x AF.
            int af = WallRenderer.mode() == Mode.AUTO ? 1 : Math.min(2, device.getMaxSupportedAnisotropy());
            int maxLod = Math.min(LEVELS - 1, af > 1 ? 5 : 6);
            sampler = device.createSampler(AddressMode.CLAMP_TO_EDGE, AddressMode.CLAMP_TO_EDGE,
                    FilterMode.LINEAR, FilterMode.LINEAR, af, OptionalDouble.of(maxLod));
            try {
                texture = device.createTexture(id.toString(), GpuTexture.USAGE_TEXTURE_BINDING
                                | GpuTexture.USAGE_COPY_DST | GpuTexture.USAGE_COPY_SRC | (renderable ? GpuTexture.USAGE_RENDER_ATTACHMENT : 0),
                        TextureFormat.RGBA8, layout.width(), layout.height(), 1, LEVELS);
                textureView = device.createTextureView(texture);
                WallSampling.bind(device, id, layout.shared());
                Minecraft.getInstance().getTextureManager().register(id, this);
            } catch (RuntimeException | Error failure) {
                close();
                throw failure;
            }
        }

        boolean samplerAlive() { return sampler != null; }

        @Override public void close() {
            if (sampler == null) return;
            WallSampling.unbind(id);
            super.close();
            sampler.close();
            sampler = null;
        }
    }
}
