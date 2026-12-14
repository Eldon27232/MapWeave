package mwview.net;

import java.util.*;
import mwview.ArtKey;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayNetworking;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.client.Minecraft;
import net.minecraft.resources.Identifier;
import net.minecraft.world.level.saveddata.maps.MapId;

/** Separate from vanilla map storage. Exposed arrays are never mutated after publication. */
public final class WallClient {
    private static final Map<Integer, Frame> FRAMES = new LinkedHashMap<>();
    private static final Collection<Frame> VIEW = Collections.unmodifiableCollection(FRAMES.values());
    private static final Map<Integer, Binding> MAPS = new HashMap<>();
    private static final Map<UUID, Content> BLOBS = new HashMap<>();
    private static final Set<Content> MISSING = new LinkedHashSet<>();
    private static RawCache disk;
    private static long revision;
    private static Identifier dimension;
    private static final Set<Integer> changedFrames = new HashSet<>();
    private static final Set<Integer> changedMaps = new HashSet<>();

    public static Collection<Frame> frames() { return VIEW; }
    public static Frame frame(int id) { return FRAMES.get(id); }
    /** Coalesce multiple manifests, edits and cache reads in the same client tick. */
    public static void drainChanges(Set<Integer> frames, Set<Integer> maps) {
        frames.addAll(changedFrames);
        maps.addAll(changedMaps);
        changedFrames.clear();
        changedMaps.clear();
    }
    public static long revision() { return revision; }
    public static byte[] colors(int mapId) {
        var binding = MAPS.get(mapId);
        return binding == null ? null : binding.content.bytes;
    }
    public static boolean pending(int mapId) {
        var binding = MAPS.get(mapId);
        return binding != null && binding.content.bytes == null;
    }

    public static void init() {
        disk = new RawCache(FabricLoader.getInstance().getGameDir().resolve(".mwview/map-data-v1"));
        ClientPlayNetworking.registerGlobalReceiver(Wire.Manifest.TYPE,
                (packet, ctx) -> manifest(ctx.client(), packet));
        ClientPlayNetworking.registerGlobalReceiver(Wire.Pixels.TYPE, (packet, ctx) -> pixels(packet));
        ClientTickEvents.END_CLIENT_TICK.register(WallClient::tick);
    }

    private static final class Binding {
        final Set<Integer> frames = new LinkedHashSet<>();
        Content content;
    }

    private static final class Content {
        final UUID hash;
        final Set<Integer> maps = new LinkedHashSet<>();
        byte[] bytes, base;
        UUID baseHash = TileBytes.FULL;
        int requestedFrom = -1;
        Content(UUID hash) { this.hash = hash; }

        void remove(int mapId) {
            maps.remove(mapId);
            if (maps.isEmpty()) {
                BLOBS.remove(hash);
                MISSING.remove(this);
            }
        }

        void publish(byte[] data) {
            bytes = data;
            changedMaps.addAll(maps);
            base = null;
            MISSING.remove(this);
            revision++;
        }
    }

    /** Discard per-session notifications along with the outgoing scene. */
    public static void disconnected() {
        clear();
        changedFrames.clear();
        changedMaps.clear();
    }

    private static void clear() {
        changedFrames.addAll(FRAMES.keySet());
        FRAMES.clear();
        MAPS.clear();
        BLOBS.clear();
        MISSING.clear();
        dimension = null;
        revision++;
    }

    private static void remove(int id) {
        var frame = FRAMES.remove(id);
        if (frame == null) return;
        changedFrames.add(id);
        var binding = MAPS.get(frame.mapId());
        binding.frames.remove(id);
        if (binding.frames.isEmpty()) {
            MAPS.remove(frame.mapId());
            binding.content.remove(frame.mapId());
        }
        if (binding.content.requestedFrom == id && binding.content.bytes == null
                && !binding.content.maps.isEmpty()) MISSING.add(binding.content);
    }

    private static void manifest(Minecraft mc, Wire.Manifest packet) {
        if (mc.level == null || !mc.level.dimension().identifier().equals(packet.dimension())) return;
        if (!packet.dimension().equals(dimension)) {
            clear();
            dimension = packet.dimension();
        }
        for (int id : packet.removed()) remove(id);
        for (var entry : packet.entries()) {
            var frame = entry.frame();
            if (frame.rotation() > 7 || frame.mapId() < 0 || ArtKey.parse(frame.name()) == null) continue;
            int id = frame.entityId(), mapId = frame.mapId();
            var oldFrame = FRAMES.get(id);
            if (oldFrame != null && oldFrame.mapId() != mapId) remove(id);
            FRAMES.put(id, frame);
            if (!frame.equals(oldFrame)) changedFrames.add(id);
            var binding = MAPS.computeIfAbsent(mapId, ignored -> new Binding());
            binding.frames.add(id);
            var previous = binding.content;
            if (previous != null) {
                if (previous.hash.equals(entry.hash())) continue;
                previous.remove(mapId);
                if (previous.requestedFrom == id && previous.bytes == null && !previous.maps.isEmpty())
                    MISSING.add(previous);
            }
            Content blob = BLOBS.get(entry.hash());
            if (blob == null) {
                blob = new Content(entry.hash());
                BLOBS.put(entry.hash(), blob);
                resolve(mc, mapId, blob, previous);
            }
            binding.content = blob;
            blob.maps.add(mapId);
            changedMaps.add(mapId);
        }
        revision++;
    }

    private static void resolve(Minecraft mc, int mapId, Content blob, Content previous) {
        var vanilla = mc.level.getMapData(new MapId(mapId));
        if (vanilla != null && blob.hash.equals(TileBytes.hash(vanilla.colors))) {
            blob.publish(vanilla.colors.clone());
            disk.store(blob.hash, blob.bytes);
            return;
        }
        if (previous != null && previous.bytes != null) {
            blob.baseHash = previous.hash;
            blob.base = previous.bytes;
        }
        disk.read(blob.hash, raw -> mc.execute(() -> {
            if (BLOBS.get(blob.hash) != blob) return;
            if (raw == null) MISSING.add(blob);
            else blob.publish(raw);
        }));
    }

    private static void tick(Minecraft mc) {
        if (dimension == null) return;
        if (mc.level == null || !dimension.equals(mc.level.dimension().identifier())) {
            clear();
            return;
        }
        if (MISSING.isEmpty() || !ClientPlayNetworking.canSend(Wire.Request.TYPE)) return;
        var it = MISSING.iterator();
        for (int n = 0; n < 32 && it.hasNext(); n++) {
            var blob = it.next();
            it.remove();
            int map = blob.maps.iterator().next();
            int entity = MAPS.get(map).frames.iterator().next();
            var vanilla = mc.level.getMapData(new MapId(map));
            if (vanilla != null && blob.hash.equals(TileBytes.hash(vanilla.colors))) {
                blob.publish(vanilla.colors.clone());
                disk.store(blob.hash, blob.bytes);
                continue;
            }
            blob.requestedFrom = entity;
            ClientPlayNetworking.send(new Wire.Request(entity, blob.hash, blob.baseHash));
        }
    }

    private static void pixels(Wire.Pixels packet) {
        var blob = BLOBS.get(packet.hash());
        if (blob == null || blob.bytes != null) return;
        byte[] result;
        if (packet.base().equals(TileBytes.FULL)) result = packet.data();
        else if (blob.base != null && packet.base().equals(blob.baseHash)) {
            result = TileBytes.patch(blob.base, packet.data());
        } else return;
        if (result == null || result.length != TileBytes.SIZE || !blob.hash.equals(TileBytes.hash(result))) return;
        blob.publish(result);
        disk.store(blob.hash, result);
    }
}
