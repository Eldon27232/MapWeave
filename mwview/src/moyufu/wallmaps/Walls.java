package moyufu.wallmaps;

import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import mwview.ArtKey;
import mwview.Connectivity;
import mwview.client.TileCache;
import mwview.client.MipOptions;
import mwview.client.WallRenderer;
import mwview.net.Frame;
import net.minecraft.client.Camera;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.renderer.culling.Frustum;
import net.minecraft.client.renderer.entity.ItemFrameRenderer;
import net.minecraft.client.renderer.state.level.LevelRenderState;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.SectionPos;
import net.minecraft.world.entity.decoration.GlowItemFrame;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.level.saveddata.maps.MapDecoration;
import net.minecraft.world.level.saveddata.maps.MapId;
import net.minecraft.world.phys.AABB;

/** The graph is modified by lifecycle events. Only resident pages participate in culling. */
public final class Walls implements AutoCloseable {
    private final ClientLevel level;
    private final TileCache cache;
    private final Map<Integer,Cell> cells = new HashMap<>();
    private final Map<Integer,Set<Cell>> byMap = new HashMap<>();
    private final Map<Long,Set<Cell>> bySection = new ConcurrentHashMap<>();
    private final Set<Long> changedSections = ConcurrentHashMap.newKeySet();
    private final Map<Integer,ItemFrame> owned = new ConcurrentHashMap<>();
    private final Map<Integer,ItemFrame> reserved = new ConcurrentHashMap<>();
    private final Set<Cell> pendingBakes = new HashSet<>();
    private final Map<Set<Cell>,List<Surface>> groups = new IdentityHashMap<>();
    private final Connectivity<Cell> graph = new Connectivity<>(this::retire);
    private final Set<Cell> changed = new LinkedHashSet<>();
    private final Set<Surface> retired = new LinkedHashSet<>();
    private final Map<Cell,Surface> previous = new IdentityHashMap<>();
    private final Set<Surface> pages = new LinkedHashSet<>();
    private final List<WallView> visible = new ArrayList<>();
    private int active;

    public Walls(ClientLevel level, TileCache cache) {
        this.level = level;
        this.cache = cache;
    }

    private static int column(Direction d, BlockPos p) {
        return switch (d) {
            case NORTH -> -p.getX();
            case SOUTH, UP, DOWN -> p.getX();
            case EAST -> -p.getZ();
            case WEST -> p.getZ();
        };
    }
    private static int row(Direction d, BlockPos p) {
        return switch (d) {
            case UP -> p.getZ();
            case DOWN -> -p.getZ();
            default -> -p.getY();
        };
    }

    static final class Cell implements WallGrid.Point {
        final int u, v;
        final long section;
        Frame info;
        ArtKey key;
        ItemFrame frame;
        MapId map;
        List<MapDecoration> icons = List.of();
        Surface surface;
        int slot, rotation, light, meshIndex;

        Cell(Frame f, ArtKey key, ItemFrame frame) {
            u = column(f.facing(),f.pos());
            v = row(f.facing(),f.pos());
            section = SectionPos.asLong(f.pos());
            this.info = f;
            this.map = new MapId(f.mapId());
            this.key = key;
            this.frame = frame;
            rotation = f.rotation() & 3;
        }
        public int u() { return u; }
        public int v() { return v; }
    }

    private static boolean supported(ItemFrame frame) {
        if (frame == null) return true;
        var mc = Minecraft.getInstance();
        return (frame.getClass() == ItemFrame.class || frame.getClass() == GlowItemFrame.class)
                && !frame.isPassenger() && !frame.displayFireAnimation() && !mc.shouldEntityAppearGlowing(frame)
                && !frame.isRemoved() && frame instanceof WallRenderer.FrameEvents
                && frame instanceof WallRenderer.PositionEvents
                && mc.getEntityRenderDispatcher().getRenderer(frame).getClass() == ItemFrameRenderer.class;
    }

    private void retire(Set<Cell> component) {
        var old = groups.remove(component);
        if (old == null) return;
        changed.addAll(component);
        for (var page : old) {
            page.activate(false);
            pages.remove(page);
            retired.add(page);
            for (var c : page.layout.members()) {
                previous.put(c,page);
                release(c);
                c.surface = null;
            }
        }
    }

    private static <T> void unlink(Map<T,Set<Cell>> index, T key, Cell cell) {
        var uses = index.get(key);
        uses.remove(cell);
        if (uses.isEmpty()) index.remove(key);
    }

    public void observe(int id, Frame f, ArtKey key, ItemFrame frame) {
        Cell old = cells.get(id);
        if (key == null || f == null || !supported(frame)) f = null;
        if (old != null && f != null && old.info.pos().equals(f.pos()) && old.info.facing() == f.facing()
                && old.info.glow() == f.glow() && old.info.invisible() == f.invisible()
                && old.key.equals(key)) {
            if (old.frame == frame && old.info.equals(f)) return;
            boolean replaceMap = old.info.mapId() != f.mapId();
            if (replaceMap) {
                old.map = new MapId(f.mapId());
                unlink(byMap,old.info.mapId(),old);
                byMap.computeIfAbsent(f.mapId(), ignored -> new HashSet<>()).add(old);
            }
            var page = old.surface;
            boolean liveChange = frame != old.frame;
            if (liveChange && page != null) {
                ownership(old,false);
                release(old);
            }
            old.info = f;
            old.key = key;
            old.frame = frame;
            old.rotation = f.rotation() & 3;
            readMarkers(old);
            if (page != null) {
                if (replaceMap) cache.invalidate(key,false);
                page.refresh(old);
                page.markersDirty = true;
                if (liveChange && (page.view == null || page.view.supported())) {
                    reserve(old);
                    if (page.active && page.waiting == 0) ownership(old,true);
                }
            }
            return;
        }
        if (old != null) {
            graph.remove(old);
            cells.remove(id);
            changed.remove(old);
            unlink(byMap,old.info.mapId(),old);
            unlink(bySection,old.section,old);
        }
        if (f == null) return;
        Cell c = new Cell(f,key,frame);
        cells.put(id,c);
        byMap.computeIfAbsent(f.mapId(), ignored -> new HashSet<>()).add(c);
        bySection.computeIfAbsent(c.section, ignored -> new HashSet<>()).add(c);
        graph.add(c,key,f.pos(),f.facing());
        changed.add(c);
    }

    private boolean readMarkers(Cell cell) {
        var data = level.getMapData(cell.map);
        // A locked map can receive player/marker traffic without changing the wall.
        // Only materialize a new list after the first differing visible icon.
        List<MapDecoration> changedIcons = null;
        int matched = 0;
        if (data != null) for (var icon : data.getDecorations()) {
            if (!icon.renderOnFrame()) continue;
            if (changedIcons == null) {
                if (matched < cell.icons.size() && icon.equals(cell.icons.get(matched))) {
                    matched++;
                    continue;
                }
                changedIcons = new ArrayList<>(cell.icons.subList(0,matched));
            }
            changedIcons.add(icon);
        }
        if (changedIcons == null && matched == cell.icons.size()) return false;
        cell.icons = changedIcons != null ? changedIcons : List.copyOf(cell.icons.subList(0,matched));
        return true;
    }
    public void markers(int map) {
        var uses = byMap.get(map);
        if (uses != null) for (var c : uses)
            if (c.surface != null && readMarkers(c)) c.surface.markersDirty = true;
    }

    public void relight(SectionPos section) {
        long key = section.asLong();
        if (bySection.containsKey(key)) changedSections.add(key);
    }
    private int light(Cell cell) {
        return cell.frame == null ? WallRenderer.light(level,cell.info.pos())
                : Minecraft.getInstance().getEntityRenderDispatcher().getPackedLightCoords(cell.frame,1F);
    }

    // Reuse a texture only when the physical slot mapping is unchanged.
    private record Layout(WallGrid.Bounds box, Direction dir, int depth, boolean invisible) {
        static Layout of(WallGrid.Page<Cell> page) {
            Frame f = page.members().getFirst().info;
            var p = f.pos();
            return new Layout(page.bounds(), f.facing(), f.facing().getAxis().choose(p.getX(),p.getY(),p.getZ()),
                    f.invisible() || MipOptions.HIDE_FRAMES);
        }
    }

    private final class Surface {
        final WallGrid.Page<Cell> layout;
        final TileCache.Page gpu;
        final AABB box;
        WallView view;
        boolean metadataDirty = true, markersDirty, active;
        int waiting;

        Surface(WallGrid.Page<Cell> layout, TileCache.Page gpu) {
            this.layout = layout;
            this.gpu = gpu;
            AABB union = null;
            var occupied = new BitSet();
            for (var c : layout.members()) {
                c.surface = this;
                reserve(c);
                c.slot = layout.bounds().index(c);
                occupied.set(c.slot);
                var cellBox = new AABB(c.info.pos());
                union = union == null ? cellBox : union.minmax(cellBox);
                readMarkers(c);
                refresh(c);
            }
            gpu.occupancy(occupied);
            box = union.inflate(.125);
        }
        void refresh(Cell c) {
            int next = light(c);
            if (next != c.light) {
                c.light = next;
                if (view != null) view.relight(c);
                if (!c.icons.isEmpty()) markersDirty = true;
            }
            gpu.metadata(c.slot, c.key, c.info.glow() ? 15728850 : c.light, c.rotation);
            metadataDirty = true;
        }
        void activate(boolean target) {
            if (active == target) return;
            active = target;
            for (var c : layout.members()) ownership(c,target);
        }
        boolean prepare() {
            if (view != null && !view.supported()) return false;
            if (metadataDirty) {
                gpu.flush();
                metadataDirty = false;
            }
            if (waiting > 0 || !gpu.ready()) { activate(false); return false; }
            if (view == null) {
                view = new WallView(layout,gpu.id());
                if (!view.supported()) for (var cell : layout.members()) release(cell);
                markersDirty = false;
            } else if (markersDirty) {
                view.markers(layout.members());
                markersDirty = false;
            }
            activate(view.supported());
            return active;
        }
    }

    private void reserve(Cell cell) {
        if (cell.frame == null || !WallTraversal.bakingEnabled()) return;
        reserved.put(cell.frame.getId(),cell.frame);
        if (WallTraversal.baked(cell.frame) && pendingBakes.add(cell)) cell.surface.waiting++;
    }
    private void release(Cell cell) {
        if (cell.frame != null) reserved.remove(cell.frame.getId(),cell.frame);
        if (pendingBakes.remove(cell)) cell.surface.waiting--;
    }
    public void bakesUpdated() {
        if (pendingBakes.isEmpty()) return;
        for (var it = pendingBakes.iterator(); it.hasNext();) {
            var cell = it.next();
            if (!WallTraversal.baked(cell.frame)) {
                cell.surface.waiting--;
                it.remove();
            }
        }
    }
    public boolean reserved(ItemFrame frame) {
        return WallTraversal.bakingEnabled() && reserved.get(frame.getId()) == frame;
    }

    private void ownership(Cell c, boolean on) {
        var frame = c.frame;
        if (frame == null) return;
        if (on) owned.put(frame.getId(),frame);
        else owned.remove(frame.getId(),frame);
        WallTraversal.ownershipChanged(frame,on);
    }

    private record Plan(List<Surface> destination, WallGrid.Page<Cell> page, Surface reuse) {}

    private void install(Plan plan, TileCache.Page gpu) {
        var batch = new Surface(plan.page,gpu);
        pages.add(batch);
        plan.destination.add(batch);
    }

    private static ArtKey[] addresses(WallGrid.Page<Cell> page) {
        var bounds = page.bounds();
        ArtKey[] keys = new ArtKey[bounds.width()*bounds.height()];
        for (var member : page.members()) keys[bounds.index(member)] = member.key;
        return TileCache.addressOrder(keys, bounds.width());
    }

    private void rebuild() {
        var recycle = new HashMap<Layout,ArrayDeque<Surface>>();
        for (var page : retired)
            recycle.computeIfAbsent(Layout.of(page.layout), ignored -> new ArrayDeque<>()).add(page);
        var plans = new ArrayList<Plan>();
        int side = TileCache.maxSide();
        for (var c : changed) {
            var group = graph.group(c);
            if (side < 1 || group.size() < 2 || groups.containsKey(group)) continue;
            var output = new ArrayList<Surface>();
            groups.put(group,output);
            var materials = new HashMap<Integer,List<Cell>>();
            for (var member : group) {
                int flags = member.info.invisible() || MipOptions.HIDE_FRAMES ? 1 : 0;
                materials.computeIfAbsent(flags, ignored -> new ArrayList<>()).add(member);
            }
            var pieces = new ArrayList<WallGrid.Page<Cell>>();
            for (var part : materials.values()) WallGrid.split(part,side,pieces);
            for (var piece : pieces) {
                var old = recycle.get(Layout.of(piece));
                Surface reuse = old == null ? null : old.poll();
                if (reuse != null && !reuse.gpu.accepts(addresses(piece))) reuse = null;
                if (reuse != null) retired.remove(reuse);
                plans.add(new Plan(output,piece,reuse));
            }
        }
        changed.clear();
        var deferred = new ArrayList<Plan>();
        for (var plan : plans) {
            var bounds = plan.page.bounds();
            var keys = addresses(plan.page);
            if (plan.reuse != null) {
                var gpu = plan.reuse.gpu;
                for (int i = 0; i < keys.length; ++i) gpu.update(i,keys[i]);
                install(plan,gpu);
                continue;
            }
            var overlap = new IdentityHashMap<Surface,Integer>();
            Surface best = null;
            int most = 0;
            for (var cell : plan.page.members()) {
                var prior = previous.get(cell);
                if (prior == null || !retired.contains(prior)) continue;
                int count = overlap.merge(prior,1,Integer::sum);
                if (count > most) { best = prior; most = count; }
            }
            if (best == null) { deferred.add(plan); continue; }
            var before = best.layout.bounds();
            // A cropped region can keep its original allocation and UV basis.
            if (before.contains(bounds) && before.width()*before.height() <= 3*plan.page.members().size()) {
                var cropped = new WallGrid.Page<>(before,plan.page.members());
                var subset = addresses(cropped);
                if (best.gpu.accepts(subset)) {
                    retired.remove(best);
                    for (int i = 0; i < subset.length; ++i) best.gpu.update(i,subset[i]);
                    install(new Plan(plan.destination,cropped,best),best.gpu);
                    continue;
                }
            }
            var gpu = cache.allocate(bounds.width(),bounds.height(),keys);
            if (gpu == null) { deferred.add(plan); continue; }
            gpu.migrate(best.gpu,before.u()-bounds.u(),before.v()-bounds.v());
            install(plan,gpu);
        }
        for (var page : retired) page.gpu.close();
        retired.clear();
        previous.clear();
        // Never exceed the cache budget while growing or joining large walls.
        for (var plan : deferred) {
            var bounds = plan.page.bounds();
            var gpu = cache.allocate(bounds.width(),bounds.height(),addresses(plan.page));
            if (gpu != null) install(plan,gpu);
        }
    }

    public boolean owns(ItemFrame frame) { return owned.get(frame.getId()) == frame; }
    public boolean hasActive() { return active > 0; }
    public void prepare(Camera camera, Frustum frustum, float partial) {
        visible.clear();
        active = 0;
        if (!changed.isEmpty() || !retired.isEmpty()) rebuild();
        if (!changedSections.isEmpty()) for (var it = changedSections.iterator(); it.hasNext();) {
            var members = bySection.get(it.next());
            it.remove();
            if (members == null) continue;
            for (var cell : members) if (cell.surface != null) cell.surface.refresh(cell);
        }
        var mc = Minecraft.getInstance();
        Cell target = mc.crosshairPickEntity instanceof ItemFrame frame ? cells.get(frame.getId()) : null;
        for (var page : pages) {
            if (!page.prepare()) continue;
            active++;
            if (!frustum.isVisible(page.box)) continue;
            var view = page.view;
            view.distanceToCameraSq = page.box.distanceToSqr(camera.position());
            view.target(target != null && target.surface == page ? target.frame : null, partial);
            visible.add(view);
        }
    }
    public void emit(LevelRenderState output) {
        if (visible.isEmpty()) return;
        output.entityRenderStates.addAll(visible);
        output.lastEntityRenderStateCount = output.entityRenderStates.size();
    }
    public String stats() {
        return "regions=" + groups.size() + " activePages=" + active + " owned=" + owned.size()
                + " visiblePages=" + visible.size();
    }
    @Override public void close() {
        owned.clear();
        pendingBakes.clear();
        reserved.clear();
        for (var page : pages) page.gpu.close();
        for (var page : retired) page.gpu.close();
        pages.clear();
        retired.clear();
        visible.clear();
        active = 0;
    }
}
