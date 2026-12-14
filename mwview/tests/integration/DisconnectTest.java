package checks;

import java.util.Map;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import mwview.net.WallServer;
import net.fabricmc.fabric.api.client.gametest.v1.FabricClientGameTest;
import net.fabricmc.fabric.api.client.gametest.v1.context.ClientGameTestContext;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayConnectionEvents;
import net.fabricmc.fabric.api.networking.v1.ServerPlayConnectionEvents;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientPacketListener;
import net.minecraft.server.MinecraftServer;

/**
 * A channel can close on Netty while clearLevel is unloading hundreds of frames.
 * Replay the installed MW callbacks alone, with the owning thread held at a
 * checkpoint. No external mods are notified and no packets are sent by this test.
 */
public final class DisconnectTest implements FabricClientGameTest {
    private static void check(boolean ok, String message) {
        if (!ok) throw new AssertionError(message);
    }

    // Fabric's test runtime has array-backed events. Read the listener snapshot
    // without replacing the invoker or changing the event registration order.
    private static Object[] handlers(Object event) {
        try {
            var field = event.getClass().getDeclaredField("handlers");
            field.setAccessible(true);
            return ((Object[]) field.get(event)).clone();
        } catch (ReflectiveOperationException e) {
            throw new AssertionError("Cannot inspect Fabric test callbacks", e);
        }
    }

    private static int orderSize() {
        try {
            var field = Class.forName("moyufu.wallmaps.WallTraversal").getDeclaredField("order");
            field.setAccessible(true);
            return ((Map<?,?>) field.get(null)).size();
        } catch (ReflectiveOperationException e) {
            throw new AssertionError(e);
        }
    }

    private static void network(Runnable task) {
        CompletableFuture.runAsync(task).orTimeout(5, TimeUnit.SECONDS).join();
    }

    private static void replayClient(Minecraft mc, ClientPacketListener closed) {
        var callbacks = handlers(ClientPlayConnectionEvents.DISCONNECT);
        String before = FrameTest.stats();
        int size = orderSize();
        int count = 0;
        check(size >= 920, "expected resident frame index " + size);
        // On the pre-fix build, stop as soon as the traversal index is mutated;
        // never intentionally call its legacy GPU cleanup on the wrong thread.
        for (String prefix : new String[]{"moyufu.wallmaps.WallTraversal", "mwview.net.WallClient",
                "mwview.client.WallRenderer"}) {
            for (Object listener : callbacks) {
                if (!listener.getClass().getName().startsWith(prefix + "$")) continue;
                var event = (ClientPlayConnectionEvents.Disconnect) listener;
                network(() -> event.onPlayDisconnect(closed, mc));
                count++;
                check(orderSize() == size, "network thread cleared live traversal index");
                check(FrameTest.stats().equals(before), "network thread modified client state");
                event.onPlayDisconnect(closed, mc);
                check(orderSize() == size, "reentrant disconnect cleared live traversal index");
            }
        }
        check(count == 1, "expected one client disconnect callback, got " + count);
        System.out.println("VERIFY network close queued, index unchanged: " + size);
    }

    private static void replayServer(MinecraftServer server) {
        var player = server.getPlayerList().getPlayers().getFirst();
        var connection = player.connection;
        check(WallServer.ready(player), "no peer to remove");
        int count = 0;
        for (Object listener : handlers(ServerPlayConnectionEvents.DISCONNECT)) {
            if (!listener.getClass().getName().startsWith("mwview.net.WallServer$")) continue;
            var event = (ServerPlayConnectionEvents.Disconnect) listener;
            network(() -> event.onPlayDisconnect(connection, server));
            check(WallServer.ready(player), "network thread modified server peers");
            event.onPlayDisconnect(connection, server);
            check(WallServer.ready(player), "reentrant disconnect modified server peers");
            count++;
        }
        check(count == 1, "server disconnect callback missing");
        System.out.println("VERIFY server close queued, live peer unchanged");
    }

    private static boolean resident() {
        String stats = FrameTest.stats();
        return FrameTest.field(stats, "synced") == 920 && FrameTest.field(stats, "owned") == 920
                && FrameTest.field(stats, "pending") == 0 && FrameTest.field(stats, "ready") == 0;
    }

    @Override public void runTest(ClientGameTestContext ctx) {
        ctx.runOnClient(m -> FrameTest.device(true));
        ClientPacketListener first;
        try (var world = ctx.worldBuilder().create()) {
            world.getServer().runOnServer(LargeWall::build);
            ctx.waitFor(m -> resident() && orderSize() >= 920, 500);
            first = ctx.computeOnClient(Minecraft::getConnection);
            ctx.runOnClient(m -> replayClient(m, first));
            ctx.waitFor(m -> FrameTest.field(FrameTest.stats(), "synced") == 0, 100);
            System.out.println("VERIFY owner-thread teardown ran after network event");
        }
        FrameTest.ids.clear();
        try (var world = ctx.worldBuilder().create()) {
            world.getServer().runOnServer(LargeWall::build);
            ctx.waitFor(m -> resident() && orderSize() >= 920, 500);
            ctx.runOnClient(m -> {
                check(m.getConnection() != first, "not a new connection");
                replayClient(m, first);
            });
            ctx.waitTicks(10);
            ctx.runOnClient(m -> check(resident(), "late callback damaged new world"));
            world.getServer().runOnServer(DisconnectTest::replayServer);
            ctx.runOnClient(m -> FrameTest.command(m, "mixed"));
            ctx.waitTicks(1);
        }
        ctx.waitTicks(5);
        ctx.runOnClient(m -> check(orderSize() == 0 && FrameTest.field(FrameTest.stats(), "synced") == 0,
                "client state survived world close"));
        System.out.println("VERIFY client rendered two 920-map worlds, disconnect, stale callback and immediate exit OK");
    }
}
