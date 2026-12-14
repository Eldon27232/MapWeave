package mwview.server;

import mwview.ArtKey;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.saveddata.maps.MapId;
import net.minecraft.world.phys.AABB;

import java.util.*;

/** Server-side state associated with the shared per-level connectivity graph. */
final class Regions {
    static final class Tile {
        final ItemFrame frame;
        final BlockPos pos;
        final Direction normal;
        final ItemStack item;
        final Component custom;
        final ArtKey art;
        final String name;
        final MapId map;
        Object lastEntry;
        long revision;
        AABB popBox;
        String marker;

        Tile(ItemFrame frame, ArtKey art) {
            this.frame = frame;
            this.art = art;
            pos = frame.getPos().immutable();
            normal = frame.getDirection();
            item = frame.getItem();
            custom = item.get(DataComponents.CUSTOM_NAME);
            name = custom.getString();
            map = item.get(DataComponents.MAP_ID);
        }

        boolean matches() {
            if (frame.isRemoved() || frame.getItem() != item || item.isEmpty()
                    || !pos.equals(frame.getPos()) || normal != frame.getDirection()
                    || !map.equals(item.get(DataComponents.MAP_ID))) return false;
            // Component replacements are visible immediately. Avoid flattening chat components
            // for every player and marker. The event/update path also checks the actual text.
            return custom == item.get(DataComponents.CUSTOM_NAME);
        }
    }

    final Map<ItemFrame, Tile> tiles = new IdentityHashMap<>();

    void update(ItemFrame frame) {
        var old = tiles.get(frame);
        if (old != null && old.matches() && old.name.equals(old.custom.getString())) return;
        if (old != null) remove(frame);
        var art = ArtKey.from(frame.getItem());
        if (art == null || frame.isRemoved()) return;
        var tile = new Tile(frame, art);
        tiles.put(frame,tile);
    }

    void remove(ItemFrame frame) {
        tiles.remove(frame);
    }
}
