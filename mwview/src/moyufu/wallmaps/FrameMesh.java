package moyufu.wallmaps;

import com.mojang.blaze3d.vertex.PoseStack;
import com.mojang.blaze3d.vertex.QuadInstance;
import com.mojang.blaze3d.vertex.VertexConsumer;
import java.util.ArrayList;
import java.util.List;
import moyufu.wallmaps.mixin.FrameModelAccess;
import net.minecraft.client.Minecraft;
import net.minecraft.client.model.geom.builders.UVPair;
import net.minecraft.client.renderer.SubmitNodeCollector;
import net.minecraft.client.renderer.block.BlockModelRenderState;
import net.minecraft.client.renderer.block.dispatch.BlockStateModelPart;
import net.minecraft.client.renderer.chunk.ChunkSectionLayer;
import net.minecraft.client.renderer.rendertype.RenderType;
import net.minecraft.client.renderer.rendertype.RenderTypes;
import net.minecraft.client.renderer.texture.OverlayTexture;
import net.minecraft.data.AtlasIds;
import net.minecraft.client.resources.model.BlockStateDefinitions;
import net.minecraft.client.resources.model.geometry.BakedQuad;
import net.minecraft.core.Direction;
import org.joml.Matrix4fc;
import org.joml.Vector3f;

/** Immutable wall-local geometry, with independently addressable light ranges per frame. */
final class FrameMesh implements SubmitNodeCollector.CustomGeometryRenderer {
    private static final Direction[] DIRECTIONS = Direction.values();
    private static final int QUAD_STRIDE = 4 * 5;
    private final float[] xyzuv;
    private final int[] lights;
    private final byte[] directions;
    private final int[] offsets;
    private final int[] emission;
    private final BlockModelRenderState[] models;
    private final QuadInstance instance = new QuadInstance();
    private final RenderType material = RenderTypes.entitySolidZOffsetForward(
            Minecraft.getInstance().getAtlasManager().getAtlasOrThrow(AtlasIds.BLOCKS).location());

    private FrameMesh(int count, int frames) {
        xyzuv = new float[count * QUAD_STRIDE];
        lights = new int[count];
        directions = new byte[count];
        emission = new int[count];
        offsets = new int[frames+1];
        models = new BlockModelRenderState[frames];
    }

    private static BakedQuad[][] modelFaces(BlockModelRenderState model, boolean glow) {
        if (model.isEmpty() || !model.tintLayers().isEmpty()) return null;

        // Fabric can convert the render state's parts to a MutableMesh. Use the same
        // resource-pack model as BlockModelResolver before that conversion.
        var fake = BlockStateDefinitions.getItemFrameFakeState(glow, true);
        var wrapper = Minecraft.getInstance().getModelManager().getBlockModelSet().get(fake);
        if (!(wrapper instanceof FrameModelAccess access)
                || (access.wallmaps$transform().properties() & Matrix4fc.PROPERTY_IDENTITY) == 0) return null;
        var parts = new ArrayList<BlockStateModelPart>();
        access.wallmaps$model().collectParts(model.scratchRandomSource(42L), parts);
        var quads = new ArrayList<BakedQuad>();
        for (var part : parts) {
            for (Direction dir : DIRECTIONS) quads.addAll(part.getQuads(dir));
            quads.addAll(part.getQuads(null));
        }
        if (quads.isEmpty()) return null;
        for (var quad : quads) {
            var material = quad.materialInfo();
            if (material.isTinted() || (material.flags() & BakedQuad.FLAG_ANIMATED) != 0) return null;
        }
        return visibleFaces(quads, true);
    }

    static FrameMesh bake(BlockModelRenderState[] models, int[] positions, byte[] neighbors, byte[] kinds) {
        BakedQuad[][][] faces = new BakedQuad[2][][];
        for (int k = 0; k < 2; k++) {
            if (models[k] == null) continue;
            faces[k] = modelFaces(models[k], k == 1);
            if (faces[k] == null) return null;
        }
        long count = 0;
        for (int i = 0; i < kinds.length; i++) count += faces[kinds[i]][neighbors[i]].length;
        if (count == 0 || count > Integer.MAX_VALUE / QUAD_STRIDE) return null;
        var mesh = new FrameMesh((int) count,kinds.length);
        int q = 0, v = 0;
        for (int i = 0; i < positions.length; i += 3) {
            float x = -positions[i] - .5F, y = -positions[i + 1] - .5F;
            int cell = i/3;
            mesh.models[cell] = models[kinds[cell]];
            for (var quad : faces[kinds[cell]][neighbors[cell]]) {
                mesh.directions[q] = (byte) quad.direction().ordinal();
                mesh.emission[q++] = quad.materialInfo().lightEmission();
                for (int j = 0; j < 4; j++) {
                    var p = quad.position(j);
                    long uv = quad.packedUV(j);
                    mesh.xyzuv[v++] = p.x() + x;
                    mesh.xyzuv[v++] = p.y() + y;
                    mesh.xyzuv[v++] = p.z() - .5F;
                    mesh.xyzuv[v++] = UVPair.unpackU(uv);
                    mesh.xyzuv[v++] = UVPair.unpackV(uv);
                }
            }
            mesh.offsets[cell+1] = q;
            mesh.relight(cell,positions[i+2]);
        }
        return mesh;
    }

    void relight(int cell, int light) {
        instance.setLightCoords(Backend.modelLight(models[cell],light));
        for (int q = offsets[cell]; q < offsets[cell+1]; ++q)
            lights[q] = instance.getLightCoordsWithEmission(0,emission[q]);
    }

    void submit(PoseStack stack, SubmitNodeCollector output) {
        output.submitCustomGeometry(stack, material, this);
    }

    @Override
    public void render(PoseStack.Pose pose, VertexConsumer out) {
        // The view matrix changes each frame. All quads share its six transformed normals.
        var normals = new Vector3f[DIRECTIONS.length];
        for (int i = 0; i < normals.length; i++) {
            normals[i] = pose.transformNormal(DIRECTIONS[i].getUnitVec3f(), new Vector3f());
        }
        var matrix = pose.pose();
        var p = new Vector3f();
        int v = 0;
        for (int q = 0; q < lights.length; q++) {
            var n = normals[directions[q]];
            int light = lights[q];
            for (int j = 0; j < 4; j++, v += 5) {
                matrix.transformPosition(xyzuv[v], xyzuv[v + 1], xyzuv[v + 2], p);
                out.addVertex(p.x, p.y, p.z, -1, xyzuv[v + 3], xyzuv[v + 4],
                        OverlayTexture.NO_OVERLAY, light, n.x, n.y, n.z);
            }
        }
    }

    // Only hide coincident, opposite, opaque faces on the unit cell boundary.
    // A custom model may stop short of the next frame or have an open edge.
    private static BakedQuad[][] visibleFaces(List<BakedQuad> quads, boolean tiled) {
        var masks = new BakedQuad[tiled ? 16 : 1][];
        masks[0] = quads.toArray(BakedQuad[]::new);
        if (!tiled) return masks;
        int[] sides = new int[quads.size()];
        for (int i = 0; i < sides.length; i++) {
            var q = quads.get(i);
            var dir = q.direction();
            if (dir.getAxis() == Direction.Axis.Z || q.materialInfo().layer() != ChunkSectionLayer.SOLID) continue;
            for (var other : quads) {
                if (other.direction() == dir.getOpposite() && other.materialInfo().layer() == ChunkSectionLayer.SOLID
                        && coincides(q, other, dir)) {
                    sides[i] = switch (dir) {
                        case EAST -> 1; case WEST -> 2; case UP -> 4; case DOWN -> 8;
                        default -> 0;
                    };
                    break;
                }
            }
        }
        var keep = new ArrayList<BakedQuad>(quads.size());
        for (int mask = 1; mask < masks.length; mask++) {
            keep.clear();
            for (int i = 0; i < sides.length; i++) if ((mask & sides[i]) == 0) keep.add(quads.get(i));
            masks[mask] = keep.toArray(BakedQuad[]::new);
        }
        return masks;
    }

    private static boolean coincides(BakedQuad a, BakedQuad b, Direction dir) {
        float edge = dir.getAxisDirection().getStep() > 0 ? 1 : 0;
        for (int i = 0; i < 4; i++) {
            var p = a.position(i);
            if ((dir.getStepX() != 0 ? p.x() : p.y()) != edge) return false;
            boolean found = false;
            for (int j = 0; j < 4; j++) {
                var q = b.position(j);
                if (p.x() == q.x() + dir.getStepX() && p.y() == q.y() + dir.getStepY() && p.z() == q.z()) {
                    found = true;
                    break;
                }
            }
            if (!found) return false;
        }
        return true;
    }
}
