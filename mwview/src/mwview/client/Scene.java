package mwview.client;

import java.util.*;
import mwview.ArtKey;
import mwview.net.Frame;
import mwview.net.WallClient;
import mwview.sampling.TileSampler;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.core.component.DataComponents;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.entity.decoration.GlowItemFrame;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.saveddata.maps.MapId;

/** Client-thread index. All byte arrays handed to workers are immutable snapshots. */
final class Scene {
    // Only the client thread mutates this record of the latest packet. 'pixels' is
    // an immutable snapshot. 'local' is an identity check, never given to a worker.
    private static final class Source {
        final MapId id;
        byte[] pixels, remote, local;
        boolean locked, pending, pixelPacket, awaiting;
        Source(int id) { this.id = new MapId(id); }
    }
    final ClientLevel level;
    final Map<Integer, ArtKey> keys = new HashMap<>();
    final Map<Integer, Frame> frames = new LinkedHashMap<>();
    final Map<Integer, ItemFrame> tracked = new HashMap<>();
    final Set<Integer> changedFrames = new LinkedHashSet<>();
    private final Map<Integer, Set<Integer>> byMap = new HashMap<>();
    private final Map<Long, Set<Integer>> remoteChunks = new HashMap<>();
    private final Map<Integer, Long> remotePositions = new HashMap<>();
    private final Map<ArtKey, Set<Integer>> byTile = new HashMap<>();
    private final Map<ArtKey, byte[]> tiles = new HashMap<>();
    private final Map<Integer, Source> sources = new HashMap<>();
    private final Set<Integer> changedMaps = new HashSet<>();
    private final Set<ArtKey> changedTiles = new HashSet<>(), invalidate = new HashSet<>();

    Scene(ClientLevel level) {
        this.level = level;
        for (var frame : WallClient.frames()) changedFrames.add(frame.entityId());
    }

    void changed(int map, boolean pixels, boolean locked) {
        var source = sources.get(map);
        if (source == null || (!pixels && source.locked == locked)) return;
        source.locked = locked;
        source.pixelPacket |= pixels;
        if (!source.pending) {
            source.pending = true;
            changedMaps.add(map);
        }
    }

    void chunkChanged(long chunk) {
        var ids = remoteChunks.get(chunk);
        if (ids != null) changedFrames.addAll(ids);
    }

    private Frame resolve(int id) {
        var last = remotePositions.remove(id);
        if (last != null) {
            var set = remoteChunks.get(last);
            set.remove(id);
            if (set.isEmpty()) remoteChunks.remove(last);
        }
        var entity = level.getEntity(id);
        if (entity instanceof ItemFrame item) {
            var stack = item.getItem();
            if (ArtKey.from(stack) != null) {
                tracked.put(id, item);
                return new Frame(id, item.getPos(), item.getDirection(), item.getRotation(),
                        stack.get(DataComponents.MAP_ID).id(), stack.get(DataComponents.CUSTOM_NAME).getString(),
                        item instanceof GlowItemFrame, item.isInvisible());
            }
        }
        tracked.remove(id);
        // Local entities take priority even if an older remote entry is still in flight.
        var remote = entity == null ? WallClient.frame(id) : null;
        if (remote == null) return null;
        long chunk = ChunkPos.pack(remote.pos());
        remotePositions.put(id, chunk);
        remoteChunks.computeIfAbsent(chunk, ignored -> new HashSet<>()).add(id);
        return level.getChunkSource().hasChunk(remote.pos().getX() >> 4, remote.pos().getZ() >> 4) ? remote : null;
    }

    private void refresh(int id) {
        var f = resolve(id);
        var old = frames.get(id);
        if (f != null) changedMaps.add(f.mapId());
        if (Objects.equals(f, old)) return;
        if (old != null) {
            frames.remove(id);
            var key = keys.remove(id);
            changedTiles.add(key);
            var owners = byTile.get(key);
            owners.remove(id);
            if (owners.isEmpty()) byTile.remove(key);
            var uses = byMap.get(old.mapId());
            uses.remove(id);
            if (uses.isEmpty()) byMap.remove(old.mapId());
            changedMaps.add(old.mapId());
        }
        if (f == null) return;
        var key = ArtKey.parse(f.name());
        if (key == null) return;
        frames.put(id, f);
        keys.put(id, key);
        byMap.computeIfAbsent(f.mapId(), ignored -> new HashSet<>()).add(id);
        byTile.computeIfAbsent(key, ignored -> new HashSet<>()).add(id);
        changedTiles.add(key);
    }

    private void read(int id) {
        var uses = byMap.get(id);
        if (uses == null) {
            sources.remove(id);
            return;
        }
        var source = sources.computeIfAbsent(id, Source::new);
        var remote = WallClient.colors(id);
        var map = level.getMapData(source.id);
        byte[] local = map == null ? null : map.colors;
        if (!source.pending && !source.awaiting && source.remote == remote && source.local == local) return;
        if (!source.pending && source.local != local) source.locked = map != null && map.locked;
        boolean useLocal = local != null && (remote == null || source.pixelPacket);
        // A new manifest can precede its delta by many ticks. A verified
        // snapshot for the same map remains drawable during that interval.
        // A real vanilla pixel packet still wins; a removed binding does not.
        source.awaiting = !source.pixelPacket && remote == null && source.pixels != null && WallClient.pending(id);
        source.pending = source.pixelPacket = false;
        source.local = local;
        source.remote = remote;
        if (source.awaiting) return;
        byte[] data = useLocal ? local : remote;
        // MapMipMapMod's locked-map shortcut, scoped to our snapshots. A lock is
        // not proof of immutability: mods can edit pixels outside the packet patch.
        // Verify the final bytes once per batch, before copying or touching any tile.
        if (Arrays.equals(data, source.pixels)) return;
        source.pixels = useLocal ? data.clone() : data;
        for (int owner : uses) changedTiles.add(keys.get(owner));
    }

    private byte[] resolve(ArtKey key) {
        var owners = byTile.get(key);
        if (owners == null) return null;
        int id = -1;
        for (int owner : owners) {
            int map = frames.get(owner).mapId();
            // Two different maps claiming one address have no unique reconstruction.
            if (id != -1 && map != id) return null;
            id = map;
        }
        return sources.get(id).pixels;
    }

    boolean hasChanges() { return !changedFrames.isEmpty() || !changedMaps.isEmpty(); }

    void publish(moyufu.wallmaps.Walls walls, int id) {
        var key = keys.get(id);
        // Unavailable or ambiguous addresses remain vanilla. They must not block the
        // connected part of the wall that already has authoritative pixels.
        if (key == null || !tiles.containsKey(key)) walls.observe(id,null,null,null);
        else walls.observe(id,frames.get(id),key,tracked.get(id));
    }

    void update(TileCache cache, moyufu.wallmaps.Walls walls) {
        WallClient.drainChanges(changedFrames, changedMaps);
        if (changedFrames.isEmpty() && changedMaps.isEmpty()) return;
        for (int id : changedFrames) refresh(id);
        for (int map : changedMaps) read(map);
        for (ArtKey key : changedTiles) {
            byte[] pixels = resolve(key);
            byte[] old = pixels == null ? tiles.remove(key) : tiles.put(key, pixels);
            if (old == pixels || Arrays.equals(old, pixels)) continue;
            if (old == null || pixels == null) {
                var users = byTile.get(key);
                if (users != null) changedFrames.addAll(users);
            }
            invalidate.add(key);
            for (int dy = -1; dy <= 1; dy++) for (int dx = -1; dx <= 1; dx++) {
                if (dx == 0 && dy == 0) continue;
                var other = key.offset(dx, dy);
                if (tiles.containsKey(other) && overlapsEdit(old, pixels, dx, dy, key.n()))
                    invalidate.add(other);
            }
        }
        if (cache != null) for (var key : invalidate) cache.invalidate(key, tiles.containsKey(key));
        if (walls != null) for (int id : changedFrames) publish(walls,id);
        changedFrames.clear();
        changedMaps.clear();
        changedTiles.clear();
        invalidate.clear();
    }

    // A neighbour can read only its gutter plus at most N-1 samples to finish a group.
    private static boolean overlapsEdit(byte[] before, byte[] after, int dx, int dy, int n) {
        if (before == null || after == null) return true;
        int band = Math.min(128, TileSampler.GUTTER + n - 1);
        int x0 = dx > 0 ? 128 - band : 0, x1 = dx < 0 ? band : 128;
        int y0 = dy > 0 ? 128 - band : 0, y1 = dy < 0 ? band : 128;
        for (int y = y0; y < y1; y++) {
            int a = y * 128 + x0, b = y * 128 + x1;
            if (!Arrays.equals(before, a, b, after, a, b)) return true;
        }
        return false;
    }

    byte[][] snapshot(ArtKey key) {
        byte[][] data = new byte[9][];
        int i = 0;
        for (int dy = -1; dy <= 1; dy++)
            for (int dx = -1; dx <= 1; dx++) data[i++] = tiles.get(key.offset(dx, dy));
        return data;
    }

    // A handoff keeps last-known pixels on screen while a newer manifest
    // is pending. They are not proof of a match. Expose only unambiguous,
    // current snapshots; the byte arrays are immutable (see read).
    Map<ArtKey, byte[]> proof(String artwork) {
        var result = new HashMap<ArtKey, byte[]>();
        for (var entry : tiles.entrySet()) {
            var key = entry.getKey();
            if (!key.id().equals(artwork)) continue;
            var owners = byTile.get(key);
            if (owners == null || owners.isEmpty()) continue;
            int map = frames.get(owners.iterator().next()).mapId();
            var state = sources.get(map);
            if (state != null && !state.awaiting && !state.pending && !WallClient.pending(map))
                result.put(key, entry.getValue());
        }
        return result;
    }

}
