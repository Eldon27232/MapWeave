package mwview;

import java.util.*;
import java.util.function.Consumer;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;

/** One level, one owning thread. Values and the read-only group views have reference identity.
 * The listener sees the old members before a change. Consume them immediately, without
 * modifying the graph, as the same view may be reused for the resulting component. */
public final class Connectivity<T> {
    private record Site(BlockPos pos, Direction normal) {
        Site next(Direction direction) { return new Site(pos.relative(direction), normal); }
    }

    private static final class Group<T> {
        final Set<T> members = Collections.newSetFromMap(new IdentityHashMap<>(4));
        final Set<T> view = Collections.unmodifiableSet(members);
    }

    private static final class Node<T> {
        final T value;
        final ArtKey art;
        final Site site;
        final Set<T> links = Collections.newSetFromMap(new IdentityHashMap<>(4));
        final Set<T> neighbours = Collections.unmodifiableSet(links);
        Group<T> group = new Group<>();

        Node(T value, ArtKey art, Site site) {
            this.value = value;
            this.art = art;
            this.site = site;
            group.members.add(value);
        }
    }

    private final Map<T, Node<T>> nodes = new IdentityHashMap<>();
    private final Map<Site, Set<Node<T>>> occupied = new HashMap<>();
    private final Consumer<Set<T>> invalidated;
    private final Consumer<T> edgeChanged;

    public Connectivity() { this(group -> {}); }
    public Connectivity(Consumer<Set<T>> invalidated) {
        this(invalidated, value -> {});
    }
    /** Only the endpoints of changed edges are reported. Query their final state after add/remove. */
    public Connectivity(Consumer<Set<T>> invalidated, Consumer<T> edgeChanged) {
        this.invalidated = Objects.requireNonNull(invalidated);
        this.edgeChanged = Objects.requireNonNull(edgeChanged);
    }

    public Set<T> group(T value) {
        var node = nodes.get(value);
        return node == null ? Set.of() : node.group.view;
    }

    public Set<T> neighbours(T value) {
        var node = nodes.get(value);
        return node == null ? Set.of() : node.neighbours;
    }

    public void add(T value, ArtKey key, BlockPos pos, Direction normal) {
        Objects.requireNonNull(value);
        Objects.requireNonNull(key);
        var site = new Site(pos.immutable(), Objects.requireNonNull(normal));
        var old = nodes.get(value);
        if (old != null) {
            if (old.site.equals(site) && old.art.equals(key)) return;
            remove(value);
        }
        var here = occupied.computeIfAbsent(site, ignored -> new HashSet<>(2));
        // Never guess which frame owns an overlapping slot.
        if (here.size() == 1) {
            var existing = here.iterator().next();
            if (!existing.links.isEmpty()) {
                detach(existing);
                existing.group = new Group<>();
                existing.group.members.add(existing.value);
            }
        }
        var node = new Node<>(value, key, site);
        here.add(node);
        nodes.put(value, node);
        if (here.size() == 1) connect(node, false);
    }

    public void remove(T value) {
        var node = nodes.get(value);
        if (node == null) return;
        detach(node);
        nodes.remove(value);
        var here = occupied.get(node.site);
        here.remove(node);
        if (here.isEmpty()) occupied.remove(node.site);
        else if (here.size() == 1) connect(here.iterator().next(), true);
    }

    private void connect(Node<T> node, boolean previouslyIsolated) {
        var adjacent = new ArrayList<Node<T>>(4);
        var groups = new ArrayList<Group<T>>(5);
        groups.add(node.group);
        Group<T> largest = node.group;
        for (Direction direction : Direction.values()) {
            if (node.site.normal.getAxis() == direction.getAxis()) continue;
            var slot = occupied.get(node.site.next(direction));
            if (slot == null || slot.size() != 1) continue;
            var other = slot.iterator().next();
            if (node.art.n() != other.art.n() || !node.art.id().equals(other.art.id())) continue;
            adjacent.add(other);
            if (!groups.contains(other.group)) groups.add(other.group);
            if (other.group.members.size() > largest.members.size()) largest = other.group;
        }
        if (adjacent.isEmpty()) return;
        // Notify each old component once, even when two neighbours share it.
        for (int i = previouslyIsolated ? 0 : 1; i < groups.size(); i++)
            invalidated.accept(groups.get(i).view);
        for (var other : adjacent) {
            node.links.add(other.value);
            other.links.add(node.value);
            edgeChanged.accept(other.value);
        }
        edgeChanged.accept(node.value);
        for (var group : groups) {
            if (group == largest) continue;
            for (var member : group.members) nodes.get(member).group = largest;
            largest.members.addAll(group.members);
        }
    }

    private void detach(Node<T> node) {
        invalidated.accept(node.group.view);
        node.group.members.remove(node.value);
        if (!node.links.isEmpty()) edgeChanged.accept(node.value);
        for (var neighbour : node.links) {
            nodes.get(neighbour).links.remove(node.value);
            edgeChanged.accept(neighbour);
        }
        // Only former neighbours of a cut vertex can start new components. Stop
        // as soon as the remaining neighbours prove reachable from one another.
        while (node.links.size() > 1) {
            var queue = new ArrayDeque<T>();
            var seen = new Group<T>();
            var start = node.links.iterator().next();
            queue.add(start);
            seen.members.add(start);
            while (!queue.isEmpty()) {
                var member = queue.remove();
                node.links.remove(member);
                if (node.links.isEmpty()) return;
                for (var next : nodes.get(member).links)
                    if (seen.members.add(next)) queue.add(next);
            }
            for (var member : seen.members) {
                node.group.members.remove(member);
                nodes.get(member).group = seen;
            }
        }
        node.links.clear();
    }
}
