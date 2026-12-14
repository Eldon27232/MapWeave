package moyufu.wallmaps;

import com.mojang.blaze3d.vertex.PoseStack;
import com.mojang.math.Axis;
import java.util.ArrayList;
import java.util.List;
import moyufu.wallmaps.mixin.MapRendererAccess;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.rendertype.RenderTypes;
import net.minecraft.client.renderer.state.MapRenderState.MapDecorationRenderState;
import net.minecraft.util.Mth;

/** Icons share the vanilla decoration atlas. Named markers keep vanilla's separate text pass. */
final class WallMarkers {
    private record Icon(int x, int y, int rotation, int order, int light, MapDecorationRenderState state) {}
    private final List<Icon> icons = new ArrayList<>();
    private boolean named;

    WallMarkers(List<Walls.Cell> members) {
        var origin = members.getFirst();
        for (var cell : members) {
            int i = 0;
            for (var d : cell.icons) {
                var marker = ((MapRendererAccess)Minecraft.getInstance().getMapRenderer()).wallmaps$decoration(d);
                named |= marker.name != null;
                icons.add(new Icon(origin.u - cell.u, origin.v - cell.v, cell.rotation, i++,
                    cell.info.glow() ? 15728850 : cell.light, marker));
            }
        }
    }

    private static void mapPose(PoseStack s, Icon icon, float z) {
        WallPose.map(s, icon.x, icon.y, icon.rotation, z);
    }

    void submit(PoseStack stack, SubmitNodeCollector output, float z) {
        if (icons.isEmpty()) return;
        var atlas = icons.getFirst().state.atlasSprite.atlasLocation();
        output.submitCustomGeometry(stack, RenderTypes.text(atlas), (base, out) -> {
            var s = new PoseStack();
            for (var icon : icons) {
                s.last().set(base);
                mapPose(s, icon, z);
                var marker = icon.state;
                s.translate(marker.x * .5F + 64, marker.y * .5F + 64, -.02F);
                Backend.rotate(s, Axis.ZP, marker.rot * 22.5F);
                s.scale(4, 4, 3);
                s.translate(-.125F, .125F, 0);
                var sprite = marker.atlasSprite;
                var p = s.last();
                float offset = -.001F * icon.order;
                out.addVertex(p,-1, 1,offset).setColor(-1).setUv(sprite.getU0(),sprite.getV0()).setLight(icon.light);
                out.addVertex(p, 1, 1,offset).setColor(-1).setUv(sprite.getU1(),sprite.getV0()).setLight(icon.light);
                out.addVertex(p, 1,-1,offset).setColor(-1).setUv(sprite.getU1(),sprite.getV1()).setLight(icon.light);
                out.addVertex(p,-1,-1,offset).setColor(-1).setUv(sprite.getU0(),sprite.getV1()).setLight(icon.light);
            }
        });
        if (!named) return;
        var font = Minecraft.getInstance().font;
        for (var icon : icons) {
            var m = icon.state;
            if (m.name == null) continue;
            stack.pushPose();
            mapPose(stack, icon, z);
            float width = font.width(m.name);
            float scale = Mth.clamp(25F / width, 0, 6F / 9F);
            stack.translate(m.x * .5F + 64 - width * scale * .5F, m.y * .5F + 68, -.025F);
            stack.scale(scale, scale, -1);
            stack.translate(0, 0, .1F);
            output.order(1).submitText(stack, 0, 0, m.name.getVisualOrderText(), false,
                Font.DisplayMode.NORMAL, icon.light, -1, Integer.MIN_VALUE, 0);
            stack.popPose();
        }
    }
}
