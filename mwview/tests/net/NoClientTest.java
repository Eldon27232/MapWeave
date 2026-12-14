package mwview.net;

import com.mojang.authlib.GameProfile;
import io.netty.channel.embedded.EmbeddedChannel;
import java.util.UUID;
import net.fabricmc.fabric.api.gametest.v1.GameTest;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponents;
import net.minecraft.gametest.framework.GameTestHelper;
import net.minecraft.network.Connection;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.PacketFlow;
import net.minecraft.network.protocol.common.ClientboundCustomPayloadPacket;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.CommonListenerCookie;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.item.MapItem;
import net.minecraft.world.level.block.Blocks;

/** Dedicated Fabric GameTest. The embedded peer never registers MWView channels. */
public class NoClientTest {
    @GameTest(maxTicks = 160)
    public void noChannels(GameTestHelper h) {
        var level = h.getLevel();
        var server = level.getServer();
        var profile = new GameProfile(UUID.randomUUID(), "NoMWClient");
        var cookie = CommonListenerCookie.createInitial(profile, false);
        var player = new ServerPlayer(server, level, profile, cookie.clientInformation());
        var connection = new Connection(PacketFlow.SERVERBOUND);
        var channel = new EmbeddedChannel(connection);
        server.getPlayerList().placeNewPlayer(connection, player, cookie);
        var pos = h.absolutePos(new BlockPos(1, 2, 2));
        player.setPos(pos.getX(), pos.getY(), pos.getZ() + 2);
        player.setNoGravity(true);
        level.setBlockAndUpdate(pos.north(), Blocks.STONE.defaultBlockState());
        var frame = new ItemFrame(level, pos, Direction.SOUTH);
        var stack = MapItem.create(level, 0, 0, (byte) 0, false, false);
        int map = stack.get(DataComponents.MAP_ID).id();
        stack.set(DataComponents.CUSTOM_NAME, Component.literal("MW4:test:1-1"));
        frame.setItem(stack, false);
        h.assertTrue(level.addFreshEntity(frame), "frame spawn");
        var neighbour = new ItemFrame(level, pos.east(), Direction.SOUTH);
        level.setBlockAndUpdate(pos.east().north(), Blocks.STONE.defaultBlockState());
        var second = MapItem.create(level, 128, 0, (byte) 0, false, false);
        second.set(DataComponents.CUSTOM_NAME, Component.literal("MW4:test:1-2"));
        neighbour.setItem(second, false);
        h.assertTrue(level.addFreshEntity(neighbour), "neighbour spawn");
        h.runAfterDelay(65, () -> {
            h.assertTrue(!WallServer.ready(player), "unmodded peer was opted in");
            h.assertTrue(WallServer.frames(level).size() == 2, "missing connected pair");
            h.assertTrue(WallServer.colors(level, map) != null, "missing map");
            frame.discard();
        });
        h.runAfterDelay(85, () -> {
            h.assertTrue(!WallServer.ready(player) && !player.hasDisconnected(), "peer changed state");
            h.assertTrue(WallServer.frames(level).isEmpty() && WallServer.colors(level, map) == null,
                    "stale frame or orphan map");
            int count = 0;
            for (Object packet; (packet = channel.readOutbound()) != null; count++) {
                if (packet instanceof ClientboundCustomPayloadPacket custom)
                    h.assertTrue(!custom.payload().type().id().getNamespace().equals("mwview"), "unexpected MW payload");
            }
            h.assertTrue(count > 0, "empty capture");
            System.out.println("VERIFY unadvertised channels, no MW packets among " + count
                    + " outbound packets, removed frame and last content reference");
            h.succeed();
        });
    }
}
