package mwview.server;

import java.util.IdentityHashMap;
import java.util.Map;
import mwview.net.Frame;
import mwview.net.WallServer;
import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.event.lifecycle.v1.*;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.decoration.GlowItemFrame;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.phys.AABB;

/** Server-thread only. Never owns a Minecraft entity, chunk ticket, player or packet. */
public final class WallControl implements ModInitializer, WallServer.FastPath {
    private static final Map<ServerLevel, Regions> LEVELS = new IdentityHashMap<>();
    private static boolean running;

    @Override public void onInitialize() {
        ServerLifecycleEvents.SERVER_STARTED.register(server -> {
            running = ServerOptions.start();
            WallServer.optimize(running ? this : null);
        });
        ServerLifecycleEvents.SERVER_STOPPED.register(server -> {
            running = false;
            WallServer.optimize(null);
            LEVELS.clear();
        });
        ServerLevelEvents.UNLOAD.register((server,level) -> LEVELS.remove(level));
        ServerEntityEvents.ENTITY_LOAD.register((entity,level) -> {
            if (entity instanceof ItemFrame frame && exact(frame) && ServerOptions.enabled())
                observe(level,frame);
        });
        ServerEntityEvents.ENTITY_UNLOAD.register((entity,level) -> {
            if (entity instanceof ItemFrame frame) {
                var graph = LEVELS.get(level);
                if (graph != null) {
                    try { graph.remove(frame); }
                    catch (RuntimeException | LinkageError ex) { stop(ex); }
                }
            }
        });
        // The bounded MW-only verification also catches direct component edits
        // by mods that never send a SynchedEntityData notification.
        WallServer.listen(new WallServer.Listener() {
            public void change(ServerLevel level, Frame snapshot) { refresh(level,snapshot); }
            public void remove(ServerLevel level, Frame snapshot) { refresh(level,snapshot); }
            private void refresh(ServerLevel level, Frame snapshot) {
                if (running && level.getEntity(snapshot.entityId()) instanceof ItemFrame frame) changed(frame);
            }
        });
    }

    private static boolean exact(ItemFrame frame) {
        return frame.getClass() == ItemFrame.class || frame.getClass() == GlowItemFrame.class;
    }

    private static void observe(ServerLevel level, ItemFrame frame) {
        try {
            LEVELS.computeIfAbsent(level, ignored -> new Regions()).update(frame);
        } catch (RuntimeException | LinkageError ex) {
            stop(ex);
        }
    }

    private static void stop(Throwable ex) {
        running = false;
        LEVELS.clear();
        WallServer.optimize(null);
        ServerOptions.stop(ex);
    }

    public static void changed(ItemFrame frame) {
        if (!running || !exact(frame) || !(frame.level() instanceof ServerLevel level)
                || !level.getServer().isSameThread() || frame.isRemoved()) return;
        try {
            if (level.getEntity(frame.getId()) == frame) observe(level,frame);
        } catch (RuntimeException | LinkageError ex) { stop(ex); }
    }

    private static Regions.Tile member(ItemFrame frame) {
        if (!running || frame == null || !(frame.level() instanceof ServerLevel level)
                || !level.getServer().isSameThread()) return null;
        var graph = LEVELS.get(level);
        if (graph == null) return null;
        try {
            var tile = graph.tiles.get(frame);
            if (tile == null) return null;
            if (!tile.matches()) {
                graph.update(frame);
                tile = graph.tiles.get(frame);
            }
            if (tile == null) return null;
            // A mod may have changed the neighbour's stack in place. Require a live edge.
            for (var other : WallServer.neighbours(frame)) {
                var neighbour = graph.tiles.get(other);
                if (neighbour != null && neighbour.matches() && neighbour.art.n() == tile.art.n()
                        && neighbour.art.id().equals(tile.art.id())) return tile;
            }
        } catch (RuntimeException | LinkageError ex) {
            stop(ex);
        }
        return null;
    }

    public static int groupSize(ItemFrame frame) {
        changed(frame);
        var tile = member(frame);
        return tile == null ? 0 : WallServer.groupSize(frame);
    }

    public static boolean active(ItemFrame frame) { return groupSize(frame) > 1; }

    @Override public boolean reuseFrame(ItemFrame frame) {
        return ServerOptions.tick && member(frame) != null;
    }

    @Override public boolean alreadyRouted(ItemFrame frame, Object entry, long revision) {
        if (!ServerOptions.sync) return false;
        var tile = member(frame);
        if (tile == null) return false;
        if (tile.lastEntry == entry && tile.revision == revision) return true;
        tile.lastEntry = entry;
        tile.revision = revision;
        return false;
    }

    public static boolean emptyPassengers(ItemFrame frame) {
        return ServerOptions.tracking && member(frame) != null && !frame.isVehicle();
    }

    public static AABB box(ItemFrame frame, BlockPos pos, Direction face, AABB computed) {
        if (!ServerOptions.support || face != frame.getDirection() || !pos.equals(frame.getPos())) return null;
        var tile = member(frame);
        if (tile == null) return null;
        if (computed != null) tile.popBox = computed;
        return tile.popBox;
    }

    public static String marker(ItemFrame frame, BlockPos pos, String computed) {
        if (!ServerOptions.markers || frame == null || !pos.equals(frame.getPos())) return null;
        var tile = member(frame);
        if (tile == null) return null;
        if (computed != null) tile.marker = computed;
        return tile.marker;
    }
}
