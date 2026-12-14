package moyufu.wallmaps;

import com.google.common.collect.Iterables;
import it.unimi.dsi.fastutil.longs.Long2ObjectAVLTreeMap;
import it.unimi.dsi.fastutil.objects.Reference2LongOpenHashMap;
import it.unimi.dsi.fastutil.objects.ReferenceOpenHashSet;
import java.util.ArrayList;
import java.util.List;
import mwview.client.WallRenderer;
import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientEntityEvents;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientLevelEvents;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayConnectionEvents;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.decoration.ItemFrame;
import org.objectweb.asm.tree.AnnotationNode;
import org.slf4j.LoggerFactory;
import org.spongepowered.asm.mixin.Mixins;

/** Client-thread mirror of the ordinary entities, in the linked order of EntityLookup.byId.
 * Frame visibility is handled by the wall renderer and never changes membership here. */
public final class WallTraversal {
    public interface Source {}
    public interface BakeHook {}
    private static java.lang.reflect.Method baked;
    private static ClientLevel collecting;
    private static boolean projected;
    private static final Class<?> SOURCE = Iterables.unmodifiableIterable(new ArrayList<>()).getClass();
    // The vanilla linked map appends new identities. Keep their order keys even while a
    // wall owns a frame so that relinquishing it restores exactly the same position.
    private static final Reference2LongOpenHashMap<Entity> order = new Reference2LongOpenHashMap<>();
    private static final Long2ObjectAVLTreeMap<Entity> remaining = new Long2ObjectAVLTreeMap<>();
    private static final ReferenceOpenHashSet<ItemFrame> hidden = new ReferenceOpenHashSet<>();
    private static final Iterable<Entity> view = Iterables.unmodifiableIterable(remaining.values());
    private static ClientLevel world;
    private static long sequence;
    private static boolean initialized, checked, disabled;

    private WallTraversal() {}

    public static void init() {
        if (initialized) return;
        ClientEntityEvents.ENTITY_LOAD.register((entity, level) -> {
            if (world == level && !append(level, entity)) disable("unexpected entity insertion");
        });
        ClientEntityEvents.ENTITY_UNLOAD.register((entity, level) -> {
            if (world != level) return;
            long index = order.removeLong(entity);
            if (index == 0) { disable("unexpected entity removal"); return; }
            if (entity instanceof ItemFrame frame && hidden.remove(frame)) return;
            remaining.remove(index);
        });
        ClientLevelEvents.AFTER_CLIENT_LEVEL_CHANGE.register((mc, level) -> clear());
        ClientPlayConnectionEvents.DISCONNECT.register((handler, mc) -> clear());
        initialized = true;
    }

    private static boolean append(ClientLevel level, Entity entity) {
        if (entity.level() != level || level.getEntity(entity.getId()) != entity
                || order.containsKey(entity)) return false;
        long index = ++sequence;
        order.put(entity, index);
        if (entity instanceof ItemFrame frame && WallRenderer.owns(frame)) hidden.add(frame);
        else remaining.put(index, entity);
        return true;
    }

    public static void ownershipChanged(ItemFrame frame, boolean owned) {
        if (world == null || frame == null || frame.level() != world) return;
        long index = order.getLong(frame);
        if (index == 0) return; // Before ENTITY_LOAD or after ENTITY_UNLOAD.
        if (owned) {
            if (hidden.add(frame)) remaining.remove(index);
        } else if (hidden.remove(frame)) remaining.put(index, frame);
    }

    /** Releasing the complete wall renderer only affects previously owned frames. */
    public static void dirty() {
        for (ItemFrame frame : hidden) remaining.put(order.getLong(frame), frame);
        hidden.clear();
    }

    private static void clear() {
        world = null;
        sequence = 0;
        order.clear();
        remaining.clear();
        hidden.clear();
    }

    public static boolean canPrepare(ClientLevel level) {
        if (!initialized || disabled || level == null || level.getClass() != ClientLevel.class) return false;
        var mc = Minecraft.getInstance();
        if (mc.level != level || !mc.isSameThread()) return false;
        if (!WallRenderer.hasWork(level)) {
            if (world != null) clear();
            return false;
        }
        if (!checked) {
            checked = true;
            try {
                if (!(level instanceof Source) || !(mc.getConnection() instanceof WallRenderer.MapEvents)
                        || !(level.getChunkSource() instanceof WallRenderer.LightEvents)
                        || !WallRenderer.FrameEvents.class.isAssignableFrom(ItemFrame.class)
                        || !WallRenderer.PositionEvents.class.isAssignableFrom(ItemFrame.class)) {
                    disable("missing frame, map or light notifications");
                    return false;
                }
                if (FabricLoader.getInstance().isModLoaded("fastimageframes")) {
                    var frames = Class.forName("fastimageframes.bake.BakedFrames",false,WallTraversal.class.getClassLoader());
                    var access = Class.forName("fastimageframes.bake.BakeableFrame",false,WallTraversal.class.getClassLoader());
                    if (!BakeHook.class.isAssignableFrom(frames) || !access.isAssignableFrom(ItemFrame.class)) {
                        disable("incompatible FastImageFrames bake lifecycle");
                        return false;
                    }
                    baked = access.getMethod("fif$isBaked");
                }
                check(ClientLevel.class.getName(), "entitiesForRendering", "getEntities");
                check("net.minecraft.world.level.entity.LevelEntityGetterAdapter", "getAll");
                check("net.minecraft.world.level.entity.EntityLookup", "getAllEntities");
                check(Backend.EXTRACTOR, "extractVisibleEntities", "extractEntity", "isEntityVisible");
            } catch (ReflectiveOperationException | RuntimeException | LinkageError problem) {
                disable("could not verify entity filters: " + problem);
            }
        }
        return !disabled;
    }

    static boolean bakingEnabled() { return !disabled && baked != null; }
    static boolean baked(ItemFrame frame) {
        if (baked == null || frame == null) return false;
        try { return Boolean.TRUE.equals(baked.invoke(frame)); }
        catch (ReflectiveOperationException e) { throw new IllegalStateException("Cannot verify frame bake ownership",e); }
    }
    public static void enter(ClientLevel level) { collecting = level; projected = false; }
    public static boolean leave() { collecting = null; return projected && !disabled; }
    public static Iterable<Entity> filter(ClientLevel level, Iterable<Entity> source) {
        if (collecting != level || !Minecraft.getInstance().isSameThread()) return source;
        collecting = null;
        var result = project(level,source);
        projected = result != null;
        return projected ? result : source;
    }

    private static Iterable<Entity> project(ClientLevel level, Iterable<Entity> source) {
        if (!WallRenderer.hasActive()) return null;
        if (source == null || source.getClass() != SOURCE) {
            disable("non-vanilla entitiesForRendering source");
            return null;
        }
        if (world != level) {
            clear();
            for (Entity entity : source) {
                if (!append(level, entity)) {
                    disable("unexpected entity identity");
                    return null;
                }
            }
            world = level;
        }
        if (order.size() != level.getEntityCount() || remaining.size() + hidden.size() != order.size()) {
            disable("filtered or incomplete entity list");
            return null;
        }
        // A purely remote wall can still emit without changing local traversal.
        return hidden.isEmpty() ? source : view;
    }

    private static void disable(String reason) {
        if (!disabled) LoggerFactory.getLogger("MWView").warn("Keeping original entity traversal: {}", reason);
        disabled = true;
        clear();
    }

    // Check once after the classes have been transformed. A foreign source, replacement or
    // cancellable visibility filter must get its original per-entity callbacks.
    private static void check(String owner, String... names) {
        for (var mixin : Mixins.getMixinsForClass(owner)) {
            String type = mixin.getClassName().replace('/', '.');
            if (type.equals("moyufu.wallmaps.mixin.ExtractMixin")
                    || type.equals("moyufu.wallmaps.mixin.EntitySourceMixin")) continue;
            for (var m : mixin.getClassNode(0).methods) {
                // These operate on the remaining list or its individual entities. Carbon's
                // item-only replay reads the unfiltered list and rejects worlds with frames.
                if ((type.equals("first.carbon.mixin.ClientLevelMixin") && m.name.equals("imo$collect"))
                        || (type.equals("first.carbon.mixin.LevelRendererMixin") && m.name.equals("carbon$frustum"))
                        || (type.equals("dev.tr7zw.entityculling.mixin.WorldRendererMixin") && m.name.equals("extractEntityRedir"))
                        || (type.equals("fastimageframes.mixin.LevelRendererBakeMixin") && bakingEnabled()
                            && m.name.equals("fif$skipBakedFrames") && m.desc.startsWith("(Ljava/lang/Iterable;"))) continue;
                if (filtered(m.visibleAnnotations, m.name, names) || filtered(m.invisibleAnnotations, m.name, names)) {
                    disable(mixin.getClassName() + " modifies " + owner);
                    return;
                }
            }
        }
    }

    private static boolean filtered(List<AnnotationNode> annotations, String method, String[] names) {
        if (annotations == null) return false;
        for (var annotation : annotations) {
            if (annotation.desc.endsWith("/Overwrite;")) {
                for (String name : names) if (name.equals(method)) return true;
            }
            if (annotation.values == null) continue;
            if (annotation.desc.endsWith("/Inject;") && !Boolean.TRUE.equals(value(annotation,"cancellable"))) continue;
            if (!(value(annotation, "method") instanceof List<?> targets)) continue;
            for (Object target : targets) {
                String selector = target.toString();
                int args = selector.indexOf('(');
                if (args >= 0) selector = selector.substring(0, args);
                for (String name : names) if (selector.equals(name) || selector.endsWith(";" + name)) return true;
            }
        }
        return false;
    }

    private static Object value(AnnotationNode annotation, String key) {
        for (int i=0; i+1<annotation.values.size(); i+=2)
            if (key.equals(annotation.values.get(i))) return annotation.values.get(i+1);
        return null;
    }
}
