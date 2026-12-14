package mwview.client;

import java.io.IOException;
import java.nio.file.*;
import java.util.Locale;
import moyufu.wallmaps.Walls;
import moyufu.wallmaps.WallTraversal;
import mwview.ArtKey;
import mwview.Mode;
import mwview.net.WallClient;
import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.fabric.api.client.command.v2.ClientCommandRegistrationCallback;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.*;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayConnectionEvents;
import net.fabricmc.fabric.api.resource.v1.ResourceLoader;
import net.minecraft.resources.Identifier;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.resources.ResourceManagerReloadListener;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.client.Camera;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.core.BlockPos;
import net.minecraft.client.renderer.culling.Frustum;
import net.minecraft.client.renderer.state.level.LevelRenderState;
import net.minecraft.core.SectionPos;
import net.minecraft.network.chat.Component;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.level.saveddata.maps.MapId;
import org.slf4j.LoggerFactory;

import static net.fabricmc.fabric.api.client.command.v2.ClientCommands.literal;

public final class WallRenderer implements ClientModInitializer {
    public interface FrameEvents {}
    public interface PositionEvents {}
    public interface MapEvents {}
    public interface LightEvents {}
    private static final Path CONFIG = FabricLoader.getInstance().getConfigDir().resolve("mwview-mode.txt");
    private static Mode mode = Mode.AUTO;
    private static Scene scene;
    private static TileCache cache;
    private static volatile Walls walls;

    @Override public void onInitializeClient() {
        WallClient.init();
        WallTraversal.init();
        try {
            if (Files.isRegularFile(CONFIG)) mode = Mode.valueOf(Files.readString(CONFIG).strip());
        } catch (IOException | IllegalArgumentException e) {
            LoggerFactory.getLogger("MWView").warn("Ignoring invalid mode in {}", CONFIG);
        }
        WallSampling.init();
        ResourceLoader.get(PackType.CLIENT_RESOURCES).registerReloadListener(
                Identifier.fromNamespaceAndPath("mwview","wall_models"),
                (ResourceManagerReloadListener) manager -> resourcesChanged());
        ClientCommandRegistrationCallback.EVENT.register((dispatcher, registry) -> {
            var root = literal("mwview").executes(ctx -> {
                ctx.getSource().sendFeedback(Component.literal("/mwview auto | mixed | raw | status\n"
                        + "/mwview pixel <x> <z> <ID> | locate <ID> | check <ID>"));
                return 1;
            });
            root.then(literal("status").executes(ctx -> {
                ctx.getSource().sendFeedback(Component.literal(stats()));
                return 1;
            }));
            for (Mode option : Mode.values()) root.then(literal(option.name().toLowerCase(Locale.ROOT)).executes(ctx -> {
                if (mode != option) {
                    mode = option;
                    releaseWalls();
                }
                try {
                    Files.writeString(CONFIG, mode.name());
                } catch (IOException e) {
                    ctx.getSource().sendFeedback(Component.literal("无法写入配置，模式仅本次生效"));
                }
                ctx.getSource().sendFeedback(Component.literal("MWView · " + mode));
                return 1;
            }));
            ProofCommands.register(root);
            dispatcher.register(root);
        });

        ClientEntityEvents.ENTITY_LOAD.register((entity, level) -> {
            if (entity instanceof ItemFrame frame) changed(frame);
        });
        ClientEntityEvents.ENTITY_UNLOAD.register((entity, level) -> {
            if (entity instanceof ItemFrame && scene != null && scene.level == level)
                scene.changedFrames.add(entity.getId());
        });
        ClientChunkEvents.CHUNK_LOAD.register((level,chunk) -> {
            if (scene != null && scene.level == level) scene.chunkChanged(chunk.getPos().pack());
        });
        ClientChunkEvents.CHUNK_UNLOAD.register((level,chunk) -> {
            if (scene != null && scene.level == level) scene.chunkChanged(chunk.getPos().pack());
        });
        ClientTickEvents.END_CLIENT_TICK.register(client -> {
            if (scene != null && scene.level != client.level) reset();
            if (client.level == null) return;
            if (scene == null) scene = new Scene(client.level);
            update();
            if (cache != null) cache.tick();
        });
        // Fabric can report channel closure from Netty during clearLevel's
        // ENTITY_UNLOAD loop. Never clear the traversal index mid-rehash or
        // free a texture off the client thread. Ignore late work after rejoin.
        ClientPlayConnectionEvents.DISCONNECT.register((connection, client) -> client.schedule(() -> {
            var active = client.getConnection();
            if (active == null || active == connection) disconnect();
        }));
        // A replacement connection can win the race with that queued task,
        // including on the same dimension ID. Do not inherit the old manifest.
        ClientPlayConnectionEvents.JOIN.register((connection, sender, client) -> client.execute(() -> {
            if (client.getConnection() == connection) disconnect();
        }));
        ClientLifecycleEvents.CLIENT_STOPPING.register(client -> disconnect());
    }

    private static boolean disabled;
    private static volatile boolean reload;

    private static void releaseWalls() {
        if (walls != null) walls.close();
        walls = null;
        if (cache != null) cache.close();
        cache = null;
        WallTraversal.dirty();
    }

    private static void reset() {
        releaseWalls();
        scene = null;
        disabled = false;
        reload = false;
    }

    private static void disconnect() {
        WallClient.disconnected();
        WallTraversal.clear();
        reset();
    }

    public static void resourcesChanged() { reload = true; }
    public static void changed(ItemFrame frame) {
        // Pose callbacks run inside Entity's constructor. On 26.3 a client ID
        // is assigned later, from the spawn packet; getId() can throw until
        // then. ENTITY_LOAD will enqueue this frame after it joins the level.
        if (frame.level() != Minecraft.getInstance().level || frame.getUUID() == null
                || frame.level().getEntity(frame.getUUID()) != frame) return;
        if (scene == null || scene.level != frame.level()) {
            reset();
            scene = new Scene(Minecraft.getInstance().level);
        }
        var current = scene;
        if (current != null && frame.level() == current.level) current.changedFrames.add(frame.getId());
    }

    public static void mapChanged(MapId id, boolean pixels, boolean decorations, boolean locked) {
        if (scene == null) return;
        scene.changed(id.id(),pixels,locked);
        if (decorations && walls != null) walls.markers(id.id());
    }

    public static void relight(SectionPos section) {
        var current = walls;
        if (current != null) current.relight(section);
    }

    private static void update() {
        if (disabled || scene == null) return;
        try {
            if (reload) { releaseWalls(); reload = false; }
            scene.update(cache,walls);
            if (walls != null && scene.frames.isEmpty()) releaseWalls();
            if (walls == null && !scene.frames.isEmpty()) {
                cache = new TileCache();
                walls = new Walls(scene.level,cache);
                for (int id : scene.frames.keySet()) scene.publish(walls,id);
            }
        } catch (RuntimeException | LinkageError e) { fallback(e); }
    }

    private static void fallback(Throwable e) {
        disabled = true;
        LoggerFactory.getLogger("MWView").warn("Native map batching unavailable, keeping entity rendering",e);
        releaseWalls();
    }

    public static boolean owns(ItemFrame frame) { var owner = walls; return owner != null && owner.owns(frame); }
    public static boolean reserved(ItemFrame frame) { var owner = walls; return owner != null && owner.reserved(frame); }
    public static void bakesUpdated() {
        if (walls == null || !Minecraft.getInstance().isSameThread()) return;
        try { walls.bakesUpdated(); }
        catch (RuntimeException | LinkageError e) { fallback(e); }
    }
    public static boolean hasActive() { return walls != null && walls.hasActive(); }
    public static boolean hasWork(ClientLevel level) {
        return !disabled && scene != null && scene.level == level && (walls != null || !scene.frames.isEmpty());
    }
    public static int light(ClientLevel level, BlockPos pos) { return Backend.light(level, pos); }
    public static void prepare(Camera camera, Frustum frustum, float partial) {
        if (scene == null || disabled || scene.level != Minecraft.getInstance().level) return;
        if (reload || scene.hasChanges()) update();
        if (walls == null) return;
        try {
            cache.uploadReady();
            walls.prepare(camera,frustum,partial);
        } catch (RuntimeException | LinkageError e) { fallback(e); }
    }
    public static void emit(LevelRenderState output) { if (walls != null) walls.emit(output); }
    static Mode mode() { return mode; }
    static Scene activeScene() { return disabled ? null : scene; }
    static byte[][] snapshot(ArtKey key) { return scene == null ? null : scene.snapshot(key); }
    public static String stats() {
        return "MWView " + mode + " frames=" + (scene == null ? 0 : scene.frames.size())
                + " synced=" + WallClient.frames().size() + " backend=" + Backend.name()
                + (walls == null ? "" : " " + walls.stats())
                + " " + (cache == null ? (disabled ? "vanilla" : "idle") : cache.stats());
    }
}
