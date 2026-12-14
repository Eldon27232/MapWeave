package moyufu.wallmaps;

import com.mojang.blaze3d.vertex.PoseStack;
import com.mojang.blaze3d.vertex.VertexConsumer;
import java.util.Arrays;
import java.util.List;
import moyufu.wallmaps.mixin.NameAccess;
import mwview.client.WallSampling;
import mwview.client.MipOptions;
import net.minecraft.client.Minecraft;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.block.BlockModelResolver;
import net.minecraft.client.renderer.block.BlockModelRenderState;
import net.minecraft.client.renderer.entity.ItemFrameRenderer;
import net.minecraft.client.renderer.entity.state.ItemFrameRenderState;
import net.minecraft.client.renderer.rendertype.RenderType;
import net.minecraft.client.renderer.state.level.CameraRenderState;
import net.minecraft.resources.Identifier;
import net.minecraft.world.entity.EntityAttachment;
import net.minecraft.world.entity.decoration.ItemFrame;

/** One persistent state for a physical page. A rectangular image is always four vertices,
 * even when every map has different lighting and orientation. */
public final class WallView extends ItemFrameRenderState implements SubmitNodeCollector.CustomGeometryRenderer {
    public interface Sink {}
    private record Face(float x0,float y0,float x1,float y1,float u0,float v0,float u1,float v1) {}
    private final Face[] faces;
    private final RenderType material;
    private final FrameMesh mesh;
    private final float plane;
    private final boolean supported;
    private WallMarkers markers;
    private final ItemFrameRenderState label = new ItemFrameRenderState();
    private ItemFrame focused;
    private float partial;

    WallView(WallGrid.Page<Walls.Cell> page, Identifier texture) {
        var members = page.members();
        var first = members.getFirst();
        var f = first.info;
        var origin = f.pos();
        direction = f.facing();
        isGlowFrame = f.glow();
        isInvisible = f.invisible() || MipOptions.HIDE_FRAMES;
        entityType = Backend.frameType(isGlowFrame);
        x = origin.getX() + .5 - direction.getStepX() * .46875;
        y = origin.getY() + .5 - direction.getStepY() * .46875;
        z = origin.getZ() + .5 - direction.getStepZ() * .46875;
        lightCoords = first.light;
        plane = WallPose.plane(isInvisible);
        material = WallSampling.type(texture);
        var box = page.bounds();
        int w = box.width(), h = box.height();
        int[] occupancy = new int[w*h];
        Arrays.fill(occupancy,-1);
        for (var c : members) occupancy[box.index(c)] = c.info.glow() ? 1 : 0;
        var mc = Minecraft.getInstance();
        if (!isInvisible) {
            var resolver = new BlockModelResolver(mc.getModelManager());
            var models = new BlockModelRenderState[2];
            byte[] kinds = new byte[members.size()];
            int[] positions = new int[members.size()*3];
            byte[] neighbors = new byte[members.size()];
            int i = 0;
            for (var c : members) {
                positions[3*i] = c.u - first.u;
                positions[3*i+1] = c.v - first.v;
                positions[3*i+2] = c.light;
                int p = box.index(c);
                int kind = occupancy[p];
                if (models[kind] == null) {
                    models[kind] = c.info.glow() == isGlowFrame ? frameModel : new BlockModelRenderState();
                    resolver.updateForItemFrame(models[kind], c.info.glow(),true);
                }
                c.meshIndex = i;
                kinds[i] = (byte)kind;
                neighbors[i++] = (byte) ((p % w > 0 && occupancy[p-1] == kind ? 1 : 0)
                        | (p % w < w-1 && occupancy[p+1] == kind ? 2 : 0)
                        | (p >= w && occupancy[p-w] == kind ? 4 : 0)
                        | (p+w < occupancy.length && occupancy[p+w] == kind ? 8 : 0));
            }
            mesh = FrameMesh.bake(models,positions,neighbors,kinds);
        } else mesh = null;
        var renderer = mc.getEntityRenderDispatcher().getRenderer(this);
        supported = renderer instanceof Sink && renderer instanceof NameAccess
                && renderer.getClass() == ItemFrameRenderer.class && (isInvisible || mesh != null);
        // Per-map lighting (including glow) lives in the atlas, never in the tessellation.
        for (int i = 0; i < occupancy.length; ++i) if (occupancy[i] >= 0) occupancy[i] = 0;
        var rectangles = WallGrid.merge(w,h,occupancy);
        faces = new Face[rectangles.size()];
        for (int i=0; i<faces.length; ++i) {
            var r = rectangles.get(i);
            float x0 = first.u - box.u() + .5F - r.x(), y0 = first.v - box.v() + .5F - r.y();
            faces[i] = new Face(x0,y0,x0-r.w(),y0-r.h(),r.x()/(float)w,r.y()/(float)h,
                    (r.x()+r.w())/(float)w,(r.y()+r.h())/(float)h);
        }
        markers(members);
    }

    boolean supported() { return supported; }
    void markers(List<Walls.Cell> members) { markers = new WallMarkers(members); }
    void relight(Walls.Cell cell) {
        if (mesh != null) mesh.relight(cell.meshIndex,cell.light);
    }
    void target(ItemFrame frame, float partial) {
        focused = frame;
        this.partial = partial;
    }

    public void submitWall(PoseStack stack, SubmitNodeCollector output, CameraRenderState camera, NameAccess names) {
        stack.pushPose();
        stack.translate(-direction.getStepX() * .3F, .25F, -direction.getStepZ() * .3F);
        stack.translate(direction.getStepX() * .46875, direction.getStepY() * .46875, direction.getStepZ() * .46875);
        WallPose.orient(stack, direction);
        if (mesh != null) mesh.submit(stack,output);
        // Apply the same projection bias to the picture, marker sprites and marker
        // names. A biased picture alone would cover its own decorations at distance.
        stack.last().pose().mulLocal(MipOptions.BIAS);
        output.submitCustomGeometry(stack,material,this);
        markers.submit(stack,output,plane);
        stack.popPose();
        // The original hovered frame keeps its label; no map state or entity submit is extracted.
        if (focused == null || focused.isRemoved()) return;
        double distance = camera.pos.distanceToSqr(focused.position());
        if (distance >= 4096 || !names.wallmaps$show(focused,distance)) return;
        label.nameTag = names.wallmaps$name(focused);
        label.nameTagAttachment = focused.getAttachments().getNullable(EntityAttachment.NAME_TAG,0,focused.getYRot(partial));
        label.lightCoords = Minecraft.getInstance().getEntityRenderDispatcher().getPackedLightCoords(focused,partial);
        label.distanceToCameraSq = distance;
        label.entityType = focused.getType();
        label.x = focused.getX(); label.y = focused.getY(); label.z = focused.getZ();
        stack.pushPose();
        stack.translate(label.x-x,label.y-y,label.z-z);
        names.wallmaps$label(label,stack,output,camera);
        stack.popPose();
    }

    @Override public void render(PoseStack.Pose pose, VertexConsumer out) {
        float depth = plane - 1.01F/128F;
        for (var f : faces) {
            out.addVertex(pose,f.x0,f.y1,depth).setColor(-1).setUv(f.u0,f.v1).setLight(15728880);
            out.addVertex(pose,f.x1,f.y1,depth).setColor(-1).setUv(f.u1,f.v1).setLight(15728880);
            out.addVertex(pose,f.x1,f.y0,depth).setColor(-1).setUv(f.u1,f.v0).setLight(15728880);
            out.addVertex(pose,f.x0,f.y0,depth).setColor(-1).setUv(f.u0,f.v0).setLight(15728880);
        }
    }
}
