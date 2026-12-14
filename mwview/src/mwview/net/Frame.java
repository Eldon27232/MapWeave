package mwview.net;

import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;

/** Hanging block position, outward facing and unmodified vanilla item rotation. */
public record Frame(int entityId, BlockPos pos, Direction facing, int rotation, int mapId,
                    String name, boolean glow, boolean invisible) {}
