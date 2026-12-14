package mwview.net;

import java.util.*;
import it.unimi.dsi.fastutil.objects.ReferenceLinkedOpenHashSet;
import mwview.ArtKey;
import mwview.Connectivity;
import mwview.net.Wire.Entry;
import net.fabricmc.fabric.api.event.lifecycle.v1.*;
import net.fabricmc.fabric.api.networking.v1.ServerPlayConnectionEvents;
import net.fabricmc.fabric.api.networking.v1.ServerPlayNetworking;
import net.minecraft.core.component.DataComponents;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.world.entity.decoration.GlowItemFrame;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.item.Items;

/** Accessed only on the logical server. Never loads extra chunks or changes vanilla entities. */
public final class WallServer {
    private static final Map<ServerLevel, Index> LEVELS = new IdentityHashMap<>();
    private static final Map<ServerGamePacketListenerImpl, Peer> PEERS = new IdentityHashMap<>();
    private static final ReferenceLinkedOpenHashSet<ItemFrame> DIRTY = new ReferenceLinkedOpenHashSet<>();
    private static final ReferenceLinkedOpenHashSet<ItemFrame> AUDIT = new ReferenceLinkedOpenHashSet<>();
    private static final List<Listener> LISTENERS = new ArrayList<>();
    private static FastPath fastPath;
    private static long viewRevision;
    private static int auditCredit;

    /** Optional 26.1.2 server module. The ordinary path remains the default for every other frame. */
    public interface FastPath {
        boolean reuseFrame(ItemFrame frame);
        boolean alreadyRouted(ItemFrame frame, Object entry, long revision);
    }
    public static void optimize(FastPath path) { fastPath = path; }

    public static Set<ItemFrame> neighbours(ItemFrame frame) {
        var index = LEVELS.get(frame.level());
        return index == null ? Set.of() : index.graph.neighbours(frame);
    }

    public static int groupSize(ItemFrame frame) {
        var index = LEVELS.get(frame.level());
        return index == null ? 0 : index.graph.group(frame).size();
    }

    public interface Listener {
        void change(ServerLevel level, Frame frame);
        void remove(ServerLevel level, Frame frame);
    }

    public static void listen(Listener listener) { LISTENERS.add(listener); }

    public static Collection<Frame> frames(ServerLevel level) {
        var index = LEVELS.get(level);
        return index == null ? List.of() : Collections.unmodifiableCollection(index.frames.values());
    }

    /** Immutable snapshot. A different array is published whenever content changes. */
    public static byte[] colors(ServerLevel level, int mapId) {
        var index = LEVELS.get(level);
        var page = index == null ? null : index.pages.get(mapId);
        return page == null ? null : page.bytes;
    }

    public static boolean ready(ServerPlayer player) {
        return PEERS.containsKey(player.connection);
    }

    public static void init() {
        Wire.register();
        ServerPlayNetworking.registerGlobalReceiver(Wire.Request.TYPE, (request, ctx) -> {
            var peer = PEERS.get(ctx.player().connection);
            if (peer != null) peer.request(request);
        });
        // Always enqueue, even on the server thread: a disconnect inside send()
        // must not structurally modify PEERS while tick iterates it.
        ServerPlayConnectionEvents.DISCONNECT.register((conn, server) ->
                server.schedule(server.wrapRunnable(() -> PEERS.remove(conn))));
        ServerEntityEvents.ENTITY_LOAD.register((entity, level) -> {
            if (entity instanceof ItemFrame frame) observe(level,frame);
        });
        ServerEntityEvents.ENTITY_UNLOAD.register((entity, level) -> {
            if (entity instanceof ItemFrame frame) unwatch(level,frame);
        });
        ServerLevelEvents.UNLOAD.register((server, level) -> {
            LEVELS.remove(level);
            DIRTY.removeIf(frame -> frame.level() == level);
            AUDIT.removeIf(frame -> frame.level() == level);
            PEERS.values().removeIf(peer -> peer.level == level);
        });
        ServerTickEvents.END_SERVER_TICK.register(WallServer::tick);
        ServerLifecycleEvents.SERVER_STOPPED.register(server -> {
            DIRTY.clear();
            AUDIT.clear();
            LEVELS.clear();
            PEERS.clear();
            fastPath = null;
            viewRevision = 0;
            auditCredit = 0;
        });
    }

    /** Called after data/pose updates, including on integrated servers. Ignore constructor callbacks. */
    public static void changed(ServerLevel level, ItemFrame frame) {
        if (level.getServer() == null || !level.getServer().isSameThread() || frame.isRemoved()
                || frame.getUUID() == null || level.getEntity(frame.getUUID()) != frame) return;
        observe(level,frame);
    }

    private static void observe(ServerLevel level, ItemFrame frame) {
        if (frame.getClass() != ItemFrame.class && frame.getClass() != GlowItemFrame.class) return;
        var stack = frame.getItem();
        var name = stack.get(DataComponents.CUSTOM_NAME);
        if (frame.isRemoved() || name == null || !stack.is(Items.FILLED_MAP)) {
            if (AUDIT.contains(frame) || DIRTY.contains(frame)) unwatch(level,frame);
            return;
        }
        String text = name.getString();
        var mapId = frame.getFramedMapId(stack);
        if (mapId == null || text.length() > Wire.NAME_LIMIT || ArtKey.parse(text) == null) {
            unwatch(level,frame);
            return;
        }
        var index = LEVELS.computeIfAbsent(level, Index::new);
        var old = index.verified.get(frame);
        // Withdraw stale geometry immediately. Loading map data and copying pixels
        // stay in the bounded queue, outside entity loading and data callbacks.
        if (old != null && (!old.name().equals(text) || old.mapId() != mapId.id()
                || !old.pos().equals(frame.getPos()) || old.facing() != frame.getDirection()))
            index.detach(frame);
        AUDIT.remove(frame);
        DIRTY.add(frame);
    }

    private static void unwatch(ServerLevel level, ItemFrame frame) {
        AUDIT.remove(frame);
        DIRTY.remove(frame);
        var index = LEVELS.get(level);
        if (index != null) index.detach(frame);
    }

    private static void tick(MinecraftServer server) {
        // Fabric advertises registered payload channels independently on each connection.
        // Check after JOIN too: registration can arrive later and is repeated on reconfigure.
        if (server.getTickCount() % 10 == 0) {
            for (var player : server.getPlayerList().getPlayers()) {
                var conn = player.connection;
                if (ServerPlayNetworking.canSend(conn, Wire.Manifest.TYPE)
                        && ServerPlayNetworking.canSend(conn, Wire.Pixels.TYPE)) {
                    PEERS.computeIfAbsent(conn, ignored -> new Peer());
                } else PEERS.remove(conn);
            }
        }
        PEERS.forEach((conn, peer) -> peer.move(conn.player));
        // Only admitted MW frames are checked for direct ItemStack/color-array writes.
        // Reserve some capacity for those checks even during sustained chunk loads.
        auditCredit += AUDIT.size();
        int checks = Math.min(DIRTY.isEmpty() ? Wire.BATCH : Wire.BATCH / 4, auditCredit / 20);
        auditCredit %= 20;
        for (int i = 0; i < checks && !AUDIT.isEmpty(); i++) process(AUDIT.removeFirst());
        for (int i = checks; i < Wire.BATCH && !DIRTY.isEmpty(); i++) process(DIRTY.removeFirst());
        PEERS.forEach((conn, peer) -> peer.send(conn.player));
    }

    private static void process(ItemFrame frame) {
        var index = LEVELS.get(frame.level());
        if (index == null) return;
        if (frame.isRemoved() || index.level.getEntity(frame.getId()) != frame) {
            index.detach(frame);
            return;
        }
        AUDIT.add(frame);
        var entry = index.refresh(frame);
        if (entry != null && (fastPath == null || !fastPath.alreadyRouted(frame,entry,viewRevision)))
            for (var peer : PEERS.values()) peer.visit(index.level, entry);
    }

    private static final class Page {
        int refs;
        byte[] bytes, patch;
        UUID hash, base;

        void update(byte[] current) {
            if (Arrays.equals(bytes, current)) return;
            base = hash;
            patch = bytes == null ? null : TileBytes.diff(bytes, current);
            bytes = current.clone();
            hash = TileBytes.hash(bytes);
        }
    }

    private static final class Index {
        final ServerLevel level;
        final Map<ItemFrame, Frame> verified = new IdentityHashMap<>();
        final Set<ItemFrame> affected = Collections.newSetFromMap(new IdentityHashMap<>());
        final Connectivity<ItemFrame> graph = new Connectivity<>(group -> {}, affected::add);
        final Map<Integer, Frame> frames = new HashMap<>();
        final Map<Integer, Page> pages = new HashMap<>();
        final Map<Integer, Entry> entries = new HashMap<>();

        Index(ServerLevel level) { this.level = level; }

        void detach(ItemFrame entity) {
            if (verified.remove(entity) == null) return;
            graph.remove(entity);
            withdraw(entity.getId());
            reconcile(entity);
        }

        // Only endpoints of changed edges can enter or leave a non-singleton component.
        // This includes both neighbours of a removed bridge and overlapping slots.
        void reconcile(ItemFrame current) {
            for (var other : affected) {
                if (other == current) continue;
                if (graph.neighbours(other).isEmpty()) withdraw(other.getId());
                else if (!entries.containsKey(other.getId())) {
                    AUDIT.remove(other);
                    DIRTY.add(other);
                }
            }
            affected.clear();
        }

        Entry refresh(ItemFrame entity) {
            int id = entity.getId();
            var stack = entity.getItem();
            var mapId = entity.getFramedMapId(stack);
            var custom = stack.get(DataComponents.CUSTOM_NAME);
            String name = custom == null ? "" : custom.getString();
            var previous = verified.get(entity);
            boolean moved = previous == null || !previous.pos().equals(entity.getPos())
                    || previous.facing() != entity.getDirection() || !previous.name().equals(name);
            ArtKey art = moved && name.length() <= Wire.NAME_LIMIT ? ArtKey.parse(name) : null;
            if (mapId == null || !stack.is(Items.FILLED_MAP) || (moved && art == null)) {
                unwatch(level,entity);
                return null;
            }
            var old = entries.get(id);
            var data = level.getMapData(mapId);
            if (data == null || data.colors.length != TileBytes.SIZE) {
                detach(entity);
                return null;
            }
            if (moved) {
                graph.add(entity,art,entity.getPos(),entity.getDirection());
                reconcile(entity);
            }
            // Preserve the byte comparison even for locked maps. Mods can write colors directly.
            boolean unchanged = !moved && previous.mapId() == mapId.id()
                    && previous.rotation() == entity.getRotation() && previous.invisible() == entity.isInvisible();
            boolean isolated = graph.neighbours(entity).isEmpty();
            var frame = unchanged && (isolated || (fastPath != null && fastPath.reuseFrame(entity)))
                    ? previous : new Frame(id, entity.getPos().immutable(), entity.getDirection(), entity.getRotation(),
                    mapId.id(), name, entity instanceof GlowItemFrame, entity.isInvisible());
            verified.put(entity,frame);
            if (isolated) {
                withdraw(id);
                return null;
            }
            if (old != null && frame.mapId() != old.frame().mapId()) {
                // Preserve the page, its hash and any in-flight delta when only
                // rotation or visibility changes. A different map needs a new ref.
                discard(id);
                old = null;
            }
            var page = pages.computeIfAbsent(frame.mapId(), ignored -> new Page());
            if (old == null) page.refs++;
            page.update(data.colors);
            if (old != null && frame.equals(old.frame()) && old.hash().equals(page.hash)) return old;
            var entry = new Entry(frame, page.hash);
            entries.put(id, entry);
            frames.put(id, frame);
            for (var listener : LISTENERS) listener.change(level, frame);
            return entry;
        }

        void withdraw(int id) {
            if (!frames.containsKey(id)) return;
            for (var peer : PEERS.values()) if (peer.level == level) peer.forget(id);
            discard(id);
        }

        void discard(int id) {
            var frame = frames.remove(id);
            entries.remove(id);
            if (--pages.get(frame.mapId()).refs == 0) pages.remove(frame.mapId());
            for (var listener : LISTENERS) listener.remove(level, frame);
        }
    }

    /** Per-connection subscriptions, bounded metadata batches and demand-driven pixels. */
    private static final class Peer {
        ServerLevel level;
        int x, z, radius;
        final Map<Integer, Entry> known = new HashMap<>();
        final Map<Integer, Entry> changed = new LinkedHashMap<>();
        final Map<Integer, Wire.Request> requests = new LinkedHashMap<>();
        final Map<Integer, UUID> served = new HashMap<>();

        void move(ServerPlayer player) {
            boolean moved = level != player.level();
            if (moved) {
                level = player.level();
                known.clear();
                changed.clear();
                requests.clear();
                served.clear();
            }
            int nx = player.getBlockX() >> 4, nz = player.getBlockZ() >> 4;
            int nr = Math.max(2, Math.min(player.requestedViewDistance(),
                    level.getServer().getPlayerList().getViewDistance()));
            if (moved || nx != x || nz != z || nr != radius) viewRevision++;
            x = nx;
            z = nz;
            radius = nr;
        }

        boolean nearby(Frame frame) {
            return Math.abs((frame.pos().getX() >> 4) - x) <= radius
                    && Math.abs((frame.pos().getZ() >> 4) - z) <= radius;
        }

        void visit(ServerLevel world, Entry entry) {
            if (world != level) return;
            int id = entry.frame().entityId();
            if (!nearby(entry.frame())) { forget(id); return; }
            var previous = known.get(id);
            if (previous != entry) {
                known.put(id, entry);
                changed.put(id, entry);
                if (previous == null || !entry.hash().equals(previous.hash())
                        || entry.frame().mapId() != previous.frame().mapId()) {
                    requests.remove(id);
                    served.remove(id);
                }
            }
        }

        void forget(int id) {
            if (known.remove(id) == null) return;
            changed.put(id, null);
            requests.remove(id);
            served.remove(id);
        }

        void request(Wire.Request request) {
            int id = request.entityId();
            var entry = known.get(id);
            if (entry != null && !nearby(entry.frame())) { forget(id); return; }
            if (entry != null && entry.hash().equals(request.hash())
                    && !entry.hash().equals(served.get(id))) requests.putIfAbsent(id, request);
        }

        void send(ServerPlayer player) {
            if (!changed.isEmpty()) {
                var entries = new ArrayList<Entry>();
                var removed = new int[Wire.BATCH];
                int count = 0;
                var it = changed.entrySet().iterator();
                while (it.hasNext() && count + entries.size() < Wire.BATCH) {
                    var item = it.next();
                    if (item.getValue() == null) removed[count++] = item.getKey();
                    else entries.add(item.getValue());
                    it.remove();
                }
                ServerPlayNetworking.send(player, new Wire.Manifest(level.dimension().identifier(),
                        entries, Arrays.copyOf(removed, count)));
            }
            var index = LEVELS.get(level);
            if (requests.isEmpty() || index == null) return;
            var it = requests.values().iterator();
            int budget = 64 * 1024;
            for (int k = 0; k < 32 && it.hasNext() && budget >= TileBytes.SIZE; k++) {
                var request = it.next();
                it.remove();
                var entry = known.get(request.entityId());
                if (entry == null) continue;
                if (!nearby(entry.frame())) { forget(request.entityId()); continue; }
                var page = index.pages.get(entry.frame().mapId());
                if (page == null || !request.hash().equals(page.hash)) continue;
                boolean delta = page.patch != null && request.base().equals(page.base);
                byte[] bytes = delta ? page.patch : page.bytes;
                ServerPlayNetworking.send(player, new Wire.Pixels(page.hash,
                        delta ? page.base : TileBytes.FULL, bytes));
                served.put(request.entityId(), page.hash);
                budget -= bytes.length;
            }
        }
    }
}
