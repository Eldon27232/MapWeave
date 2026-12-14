package mwview;

import java.util.regex.Pattern;
import net.minecraft.core.component.DataComponents;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;

/** Public names count from 1. The raster and all internal indices count from 0. */
public record ArtKey(String id, int n, int row, int col) {
    private static final Pattern NAME = Pattern.compile("MW(4|9):([^:\\p{Cntrl}]+):([0-9]+)-([0-9]+)");

    public static ArtKey parse(String name) {
        if (name == null || !name.startsWith("MW")) return null;
        var m = NAME.matcher(name);
        if (!m.matches() || m.group(2).isBlank()) return null;
        try {
            int row = Integer.parseInt(m.group(3)), col = Integer.parseInt(m.group(4));
            return row == 0 || col == 0 ? null :
                    new ArtKey(m.group(2), m.group(1).equals("4") ? 2 : 3, row - 1, col - 1);
        } catch (NumberFormatException tooLarge) {
            return null;
        }
    }

    public static ArtKey from(ItemStack stack) {
        if (!stack.is(Items.FILLED_MAP) || !stack.has(DataComponents.MAP_ID)) return null;
        var name = stack.get(DataComponents.CUSTOM_NAME);
        return name == null ? null : parse(name.getString());
    }

    public ArtKey offset(int dx, int dy) {
        return new ArtKey(id, n, row + dy, col + dx);
    }
}
