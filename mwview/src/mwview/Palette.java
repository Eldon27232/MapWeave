package mwview;

import net.minecraft.world.level.material.MapColor;

public final class Palette {
    private Palette() {}
    public static int[] argb() {
        int[] colors = new int[256];
        for (int code = 4; code < colors.length; code++)
            colors[code] = MapColor.getColorFromPackedId(code);
        return colors;
    }
}
