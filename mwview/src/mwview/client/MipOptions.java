package mwview.client;

import com.mojang.blaze3d.ProjectionType;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.StandardOpenOption;
import java.util.Properties;
import mwview.sampling.TileSampler;
import net.fabricmc.loader.api.FabricLoader;
import org.joml.Matrix4f;
import org.joml.Matrix4fc;
import org.slf4j.LoggerFactory;

/** MapMipMapMod 1.3.1 controls adapted to the owned wall atlas only. */
public final class MipOptions {
    private static final String DEFAULTS = """
            # MWView client. Applies to batched MW walls only. Restart after editing.
            gpuMipmaps=true
            # Maximum reduced level (1..6). AUTO needs level 1 for reconstruction.
            mipmapLevels=6
            # Maximum texture side in pixels; 0 uses the active device limit.
            atlasSize=0
            # Projection bias for the image and its markers (0..4).
            depthBias=1
            # Only skip the frame model in owned MW batches. Never changes entities.
            hideFrames=false
            """;
    static final boolean GPU;
    static final int LEVELS, ATLAS_SIZE;
    public static final boolean HIDE_FRAMES;
    public static final Matrix4fc BIAS;

    static {
        var file = FabricLoader.getInstance().getConfigDir().resolve("mwview-mipmaps.properties");
        Properties values = new Properties();
        try {
            if (Files.notExists(file)) Files.writeString(file,DEFAULTS,StandardOpenOption.CREATE_NEW);
            else try (var reader = Files.newBufferedReader(file)) { values.load(reader); }
        } catch (IOException | IllegalArgumentException e) {
            values.clear();
            LoggerFactory.getLogger("MWView").warn("Using default wall mip settings for {}",file,e);
        }
        GPU = !"false".equalsIgnoreCase(values.getProperty("gpuMipmaps","true").strip());
        HIDE_FRAMES = Boolean.parseBoolean(values.getProperty("hideFrames","false").strip());
        int limit = valuesInt(values,"atlasSize",0);
        ATLAS_SIZE = limit >= 512 ? limit : Integer.MAX_VALUE;
        LEVELS = 1 + Math.clamp(valuesInt(values,"mipmapLevels",6),1,TileSampler.LEVELS-1);
        int bias = Math.clamp(valuesInt(values,"depthBias",1),0,4);
        var transform = new Matrix4f();
        ProjectionType.PERSPECTIVE.applyLayeringTransform(transform,bias);
        BIAS = transform;
    }

    private static int valuesInt(Properties values, String key, int fallback) {
        var value = values.getProperty(key);
        if (value == null) return fallback;
        try { return Integer.parseInt(value.strip()); }
        catch (NumberFormatException invalid) {
            LoggerFactory.getLogger("MWView").warn("Invalid {}, using {}",key,fallback);
            return fallback;
        }
    }

    private MipOptions() {}
}
