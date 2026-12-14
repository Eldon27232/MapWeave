package mwview.server;

import java.util.List;
import java.util.Set;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.spongepowered.asm.mixin.Mixins;
import org.spongepowered.asm.mixin.extensibility.IMixinConfigPlugin;
import org.spongepowered.asm.mixin.extensibility.IMixinInfo;

/** Inspect the affected operations after higher-priority mixins. No bytecode rewriting. */
public final class ServerPlugin implements IMixinConfigPlugin {
    public void onLoad(String pkg) { ServerOptions.load(); }
    public String getRefMapperConfig() { return null; }
    public List<String> getMixins() { return null; }
    public void preApply(String target,ClassNode node,String mixin,IMixinInfo info) {}

    public void acceptTargets(Set<String> targets, Set<String> others) {
        if (others.contains("net.minecraft.world.level.saveddata.maps.MapFrame")) {
            ServerOptions.markers = false;
            ServerOptions.LOG.info("Another mixin targets MapFrame, retaining original marker keys");
        }
    }

    // The tracker calls methods on Entity itself. A different mod may change those
    // without ever injecting into ChunkMap. Inspect applied mixins once at server start.
    static boolean passengerQueriesUnmodified() {
        try {
            for (var info : Mixins.getMixinsForClass("net.minecraft.world.entity.Entity")) {
                for (var method : info.getClassNode(0).methods) {
                    if (method.name.contains("IndirectPassengers") || method.name.equals("isVehicle")
                            || refersToPassengers(method.visibleAnnotations)
                            || refersToPassengers(method.invisibleAnnotations)) {
                        ServerOptions.LOG.info("Leaving passenger tracking to {}",info.getClassName());
                        return false;
                    }
                }
            }
            return true;
        } catch (RuntimeException | LinkageError ex) {
            ServerOptions.LOG.warn("Cannot verify passenger mixins, disabling tracker shortcut",ex);
            return false;
        }
    }

    private static boolean refersToPassengers(List<org.objectweb.asm.tree.AnnotationNode> annotations) {
        if (annotations == null) return false;
        for (var annotation : annotations) if (annotation.values != null) {
            String args = annotation.values.toString();
            if (args.contains("IndirectPassengers") || args.contains("isVehicle")) return true;
        }
        return false;
    }

    public boolean shouldApplyMixin(String target, String mixin) {
        if (!ServerOptions.enabled()) return false;
        return switch (mixin.substring(mixin.lastIndexOf('.')+1)) {
            case "SupportCache" -> ServerOptions.support;
            case "TrackingCache" -> ServerOptions.tracking;
            case "MarkerCache" -> ServerOptions.markers;
            case "FrameEvents", "PositionEvents" -> true;
            default -> false;
        };
    }

    private static boolean hooked(ClassNode node,String method,String hook) {
        for (var m : node.methods) if (m.name.equals(method))
            for (var insn : m.instructions)
                if (insn instanceof MethodInsnNode call && call.name.contains(hook)) return true;
        return false;
    }

    private static boolean clean(ClassNode node,String name) {
        for (var m : node.methods) if (m.name.equals(name)) {
            if (m.visibleAnnotations != null && m.visibleAnnotations.stream()
                    .anyMatch(a -> a.desc.endsWith("/MixinMerged;") || a.desc.endsWith("/Overwrite;"))) return false;
            for (var insn : m.instructions) if (insn instanceof MethodInsnNode call
                    && call.owner.equals(node.name) && call.name.contains("$") && !call.name.contains("mwview$"))
                return false;
            return true;
        }
        return false;
    }

    public void postApply(String target,ClassNode node,String mixin,IMixinInfo info) {
        try {
            boolean ok = switch (info.getName()) {
                case "FrameEvents" -> ServerOptions.events = hooked(node,"onSyncedDataUpdated","mwview$frameChanged");
                case "PositionEvents" -> ServerOptions.positions = hooked(node,"setPos","mwview$positionChanged");
                case "SupportCache" -> ServerOptions.support &= clean(node,"getPopBox") && clean(node,"createBoundingBox");
                case "TrackingCache" -> ServerOptions.tracking &= clean(node,"getEffectiveRange");
                case "MarkerCache" -> ServerOptions.markers &= clean(node,"tickCarriedBy");
                default -> false;
            };
            if (!ok) ServerOptions.LOG.warn("{} on {} unavailable or modified, retaining original logic",mixin,target);
        } catch (RuntimeException | LinkageError ex) { ServerOptions.stop(ex); }
    }
}
