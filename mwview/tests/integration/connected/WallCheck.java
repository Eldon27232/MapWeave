package checks;

import com.mojang.authlib.GameProfile;
import io.netty.channel.ChannelFutureListener;
import io.netty.channel.embedded.EmbeddedChannel;
import java.util.*;
import net.fabricmc.fabric.api.gametest.v1.GameTest;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponents;
import net.minecraft.gametest.framework.GameTestHelper;
import net.minecraft.network.Connection;
import net.minecraft.network.DisconnectionDetails;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.PacketFlow;
import net.minecraft.network.protocol.common.ClientboundCustomPayloadPacket;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.CommonListenerCookie;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.MapItem;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.saveddata.maps.MapId;
import mwview.net.WallServer;

/** Independent server, no client mod. Capture the vanilla data sent by the real entity tracker. */
public final class WallCheck {
    private static final boolean BASELINE = Boolean.getBoolean("checks.baseline");

    private static void check(boolean ok, String reason) {
        if (!ok) throw new AssertionError(reason);
    }

    private static final class Peer extends Connection {
        final ServerPlayer player;
        final EmbeddedChannel wire;
        final Map<MapId, List<Integer>> patches = new HashMap<>();
        final Set<Integer> announced = new HashSet<>();
        int mwPayloads, pendingBatches;
        boolean gone;

        Peer(ServerLevel level, BlockPos near, String name) {
            super(PacketFlow.SERVERBOUND);
            GameProfile profile = new GameProfile(UUID.randomUUID(), name);
            var cookie = CommonListenerCookie.createInitial(profile, false);
            player = new ServerPlayer(level.getServer(), level, profile, cookie.clientInformation());
            wire = new EmbeddedChannel(this);
            level.getServer().getPlayerList().placeNewPlayer(this,player,cookie);
            player.setNoGravity(true);
            player.setPos(near.getX()+1,near.getY(),near.getZ()+5);
            player.connection.handleAcceptPlayerLoad(new ServerboundPlayerLoadedPacket());
            level.getChunkSource().move(player);
        }

        void pump() {
            if (gone || !wire.isOpen()) return;
            var sender=player.connection.chunkSender;
            while (pendingBatches>0) {
                pendingBatches--;
                sender.onChunkBatchReceivedByClient(16);
            }
            sender.sendNextChunks(player);
        }

        private void observe(Packet<?> packet) {
            if (packet instanceof ClientboundBundlePacket bundle) bundle.subPackets().forEach(this::observe);
            if (packet instanceof ClientboundCustomPayloadPacket custom && custom.payload().type().id().getNamespace().equals("mwview")) mwPayloads++;
            if (packet instanceof ClientboundAddEntityPacket add) announced.add(add.getId());
            if (packet instanceof ClientboundChunkBatchFinishedPacket) pendingBatches++;
            if (packet instanceof ClientboundMapItemDataPacket map)
                map.colorPatch().ifPresent(p -> patches.computeIfAbsent(map.mapId(), k -> new ArrayList<>()).add(p.mapColors().length));
        }

        @Override public void send(Packet<?> packet, ChannelFutureListener listener, boolean flush) {
            observe(packet);
            super.send(packet,listener,flush);
        }

        void leave() {
            check(!WallServer.ready(player) && mwPayloads == 0,"client mod required");
            player.connection.onDisconnect(new DisconnectionDetails(Component.literal("test finished")));
            check(!player.level().getServer().getPlayerList().getPlayers().contains(player),"peer not removed");
            gone=true;
        }

        List<Integer> patches(ItemFrame frame) {
            return patches.getOrDefault(frame.getItem().get(DataComponents.MAP_ID),List.of());
        }
    }

    private static ItemStack map(ServerLevel level, String name, int index) {
        ItemStack stack = MapItem.create(level, (index%2)*128, (index/2)*128, (byte)0, false, false);
        stack.set(DataComponents.CUSTOM_NAME, Component.literal(name));
        MapItem.getSavedData(stack,level).setColor(8,9,(byte)(33+index));
        return stack;
    }

    private static ItemFrame add(ServerLevel level, BlockPos pos, Direction direction, ItemStack stack) {
        level.setBlockAndUpdate(pos.relative(direction.getOpposite()),Blocks.STONE.defaultBlockState());
        ItemFrame frame = new ItemFrame(level,pos,direction);
        frame.setItem(stack,false);
        check(frame.survives() && level.addFreshEntity(frame),"spawn failed at "+pos);
        return frame;
    }

    private static ItemFrame[] wall(ServerLevel level, BlockPos pos, String prefix, String type) {
        ItemFrame[] frames = new ItemFrame[4];
        for (int i=0;i<4;i++) {
            if (type.equals("single") && i>0 || type.equals("gap") && i==3) continue;
            int row=i/2, col=i%2;
            String name=prefix+":"+(row+1)+"-"+(col+1);
            if (type.equals("wrong") && i==3) name=prefix+":2-3";
            if (type.equals("mixed") && i==3) name="MW4:foreign:2-2";
            Direction dir = type.equals("back") && i==3 ? Direction.NORTH : Direction.SOUTH;
            frames[i] = add(level,pos.offset(col,-row,0),dir,map(level,name,i));
        }
        return frames;
    }

    private static void members(ItemFrame[] wall, int... expected) {
        if (BASELINE) return;
        for (int i=0;i<wall.length;i++) {
            ItemFrame f=wall[i];
            if (f==null) continue;
            int size = mwview.server.WallControl.groupSize(f);
            int want = expected[expected.length==1?0:i];
            check(size==want && mwview.server.WallControl.active(f)==(want>1),
                  "membership "+f.getItem().getHoverName().getString()+" id="+f.getId()+" actual="+size+" expected="+want+" tick="+f.tickCount);
        }
    }

    @GameTest(maxTicks=520)
    public void lifecycle(GameTestHelper h) {
        ServerLevel level=h.getLevel();
        check(level.getServer().isDedicatedServer(),"requires a dedicated server");
        BlockPos pos=h.absolutePos(new BlockPos(1,3,2)).above(12);
        ItemFrame[] a=wall(level,pos,"MW4:complete","ok");
        ItemFrame[] b=wall(level,pos.east(4),"MW9:other","ok");
        ItemFrame[] ordinary=wall(level,pos.west(4),"plain","ok");
        var gap=wall(level,pos.south(4),"MW4:hole","gap");
        var odd=wall(level,pos.south(4).east(4),"MW9:wrong","wrong");
        var opposed=wall(level,pos.south(4).west(4),"MW4:opposed","back");
        var mixed=wall(level,pos.north(4),"MW4:mixed","mixed");
        var solo=wall(level,pos.north(4).east(4),"MW4:solo","single");
        var near=pos.north(8);
        var excluded=new ItemFrame[]{
                add(level,pos.north(4).west(4),Direction.SOUTH,new ItemStack(Items.DIAMOND)),
                add(level,near,Direction.SOUTH,map(level,"MW4:diag:1-1",0)),
                add(level,near.east().above(),Direction.SOUTH,map(level,"MW4:diag:2-2",1)),
                add(level,near.east(2),Direction.SOUTH,map(level,"MW4:diag:1-3",2)),
                add(level,near.east(3),Direction.SOUTH,map(level,"MW9:diag:1-4",3)),
                add(level,near.east(4),Direction.SOUTH,map(level,"MW9:diag:0-5",4))};
        var chain=new ItemFrame[5];
        for (int i=0;i<5;i++) chain[i]=add(level,pos.above(4).east(i),Direction.SOUTH,map(level,"MW9:chain:5-"+(i+1),i));
        var peer=new Peer(level,pos,"UnmoddedA");
        Peer[] next={null};
        h.onEachTick(()->{peer.pump(); if(next[0]!=null) next[0].pump();});
        ItemStack original=a[3].getItem().copy();
        h.runAfterDelay(48,()->{
            members(a,4); members(b,4); members(ordinary,0); members(excluded,0);
            members(gap,3); members(odd,4); members(opposed,3,3,3,0); members(mixed,3,3,3,0); members(solo,0);
            members(chain,5);
            var mid=chain[2];
            mid.discard();
            members(chain,2,2,0,2,2);
            chain[2]=add(level,mid.getPos(),Direction.SOUTH,map(level,"MW9:chain:22-55",2));
            check(a[0].getAnalogOutput()==1,"unexpected initial signal");
            check(peer.patches(a[0]).equals(List.of(16384)),"initial vanilla sync "+peer.patches(a[0]));
            check(peer.patches(ordinary[0]).equals(List.of(16384)),"ordinary map sync");
            check(peer.announced.contains(a[0].getId()),"untracked frame");
            System.out.println("VERIFY initial membership and vanilla sync, tracked="+peer.announced.contains(a[0].getId()));
            MapItem.getSavedData(a[0].getItem(),level).setColor(8,9,(byte)55);
            MapItem.getSavedData(ordinary[0].getItem(),level).setColor(8,9,(byte)55);
        });
        // Additions enter a bounded end-of-tick queue. The graph must not
        // load map data synchronously inside the entity-load callback.
        h.runAfterDelay(55,()->{
            members(chain,5);
            chain[2].getItem().set(DataComponents.CUSTOM_NAME,Component.literal("MW9:unrelated:1-1"));
            members(new ItemFrame[]{chain[2]},0);
        });
        h.runAfterDelay(84,()->{
            members(chain,2,2,0,2,2);
            chain[2].getItem().set(DataComponents.CUSTOM_NAME,Component.literal("MW9:chain:36-6"));
        });
        h.runAfterDelay(118,()->{
            members(chain,5);
            chain[2].getItem().set(DataComponents.CUSTOM_NAME,Component.literal("ordinary"));
            members(new ItemFrame[]{chain[2]},0);
            System.out.println("VERIFY irregular, missing corner, diagonal, orientation, scale, chain 5->2+2->5 and direct rename");
        });
        h.runAfterDelay(75,()->{
            check(peer.patches(a[0]).equals(List.of(16384,1)),"MW vanilla patch "+peer.patches(a[0]));
            check(peer.patches(a[0]).equals(peer.patches(ordinary[0])),"ordinary patch differs");
            System.out.println("VERIFY vanilla dirty patch "+peer.patches(a[0]));
            a[3].setRotation(1);
            members(a,4);
            check(a[3].getAnalogOutput()==2,"rotation signal");
        });
        h.runAfterDelay(105,()->{
            members(a,4); members(b,4);
            check(a[3].getRotation()==1,"rotation lost");
            a[3].setRotation(0);
        });
        h.runAfterDelay(145,()->{
            members(a,4);
            a[3].setItem(map(level,"plain",3),false);
            members(a,3,3,3,0);
            peer.leave();
        });
        h.runAfterDelay(175,()->{
            members(a,3,3,3,0); members(b,4);
            peer.wire.finishAndReleaseAll();
            a[3].setItem(original.copy(),false);
            next[0]=new Peer(level,pos,"UnmoddedB");
        });
        h.runAfterDelay(215,()->{
            members(a,4);
            check(next[0].patches(a[0]).equals(List.of(16384)),"new player did not get full map");
            next[0].leave();
            b[3].remove(Entity.RemovalReason.UNLOADED_TO_CHUNK);
            System.out.println("VERIFY rotate, comparator, swap, leave and late join");
        });
        h.runAfterDelay(245,()->{
            next[0].wire.finishAndReleaseAll();
            members(b,3,3,3,0); members(a,4);
            var old=b[3];
            b[3]=add(level,old.getPos(),Direction.SOUTH,old.getItem().copy());
            check(old.isRemoved() && level.getEntity(old.getId())==null,"stale unloaded entity");
        });
        h.runAfterDelay(285,()->{
            members(b,4);
            b[3].discard();
            level.removeBlock(a[0].getPos().north(),false);
            level.removeBlock(ordinary[0].getPos().north(),false);
        });
        h.runAfterDelay(410,()->{
            members(b,3,3,3,0); members(a,0,3,3,3);
            check(a[0].isRemoved() && ordinary[0].isRemoved(),"support loss not processed");
            check(a[0].tickCount==ordinary[0].tickCount && a[0].tickCount==303,"support check drift: "+a[0].tickCount+", "+ordinary[0].tickCount);
            check(a[1].isAlive() && b[0].isAlive() && ordinary[1].isAlive(),"unrelated entity removed");
            check(a[1].tickCount==ordinary[1].tickCount,"frame tick mismatch");
            System.out.println("VERIFY complete unload reason, reload, discard and support loss, tickCount="+a[1].tickCount);
            h.succeed();
        });
    }

    @GameTest(maxTicks=1200)
    public void reload(GameTestHelper h) {
        ServerLevel level=h.getLevel();
        int cx=100, cz=-100;
        BlockPos pos=new BlockPos(cx*16+5, 180, cz*16+5);
        check(level.setChunkForced(cx,cz,true),"test area already resident");
        level.getChunk(cx,cz);
        class Reload {
            ItemFrame[] frames;
            int stage;
            long resume;
            void advance() {
                if (h.getTick()<resume) return;
                if (stage==0 && level.isPositionEntityTicking(pos)) {
                    frames=wall(level,pos,"MW4:remote","ok");
                    stage=1;
                    resume=h.getTick()+25;
                } else if (stage==1) {
                    members(frames,4);
                    check(level.setChunkForced(cx,cz,false),"release ticket");
                    stage=2;
                } else if (stage==2 && !level.getChunkSource().hasChunk(cx,cz) && frames[0].isRemoved()) {
                    members(frames,0);
                    for (var old:frames) check(level.getEntity(old.getUUID())==null,"stale entity in unloaded chunk");
                    System.out.println("VERIFY real chunk unloading at "+h.getTick());
                    check(level.setChunkForced(cx,cz,true),"request reload");
                    level.getChunk(cx,cz);
                    stage=3;
                    resume=h.getTick()+25;
                } else if (stage==3 && level.isPositionEntityTicking(pos) && level.getEntity(frames[0].getUUID())!=null) {
                    var restored=new ItemFrame[4];
                    for (int i=0;i<4;i++) {
                        restored[i]=(ItemFrame)level.getEntity(frames[i].getUUID());
                        check(restored[i]!=null && restored[i]!=frames[i] && restored[i].getPos().equals(frames[i].getPos())
                                && ItemStack.matches(restored[i].getItem(),frames[i].getItem()),"saved frame/stack changed");
                    }
                    members(restored,4);
                    members(frames,0);
                    level.setChunkForced(cx,cz,false);
                    System.out.println("VERIFY real reload restored 4 UUIDs, original items, positions, graph");
                    h.succeed();
                }
            }
        }
        h.onEachTick(new Reload()::advance);
    }
}
