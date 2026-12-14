package checks;

import java.util.*;
import net.fabricmc.fabric.api.client.gametest.v1.FabricClientGameTest;
import net.fabricmc.fabric.api.client.gametest.v1.context.ClientGameTestContext;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.item.MapItem;
import net.minecraft.server.MinecraftServer;

public class LargeWall implements FabricClientGameTest {
    static final int W=40,H=23,COUNT=W*H;

    static void build(MinecraftServer server) {
        var level=server.overworld();
        var p=server.getPlayerList().getPlayers().getFirst();
        int x0=p.blockPosition().getX(), z0=p.blockPosition().getZ();
        for(int dx=-3;dx<=3;dx++)for(int dz=-3;dz<=3;dz++)
            level.setBlockAndUpdate(new BlockPos(x0+dx,199,z0+dz),Blocks.STONE.defaultBlockState());
        p.teleportTo(level,x0,200,z0+.5,Set.of(),0,0,true);
        for(int row=0;row<H;row++)for(int col=0;col<W;col++){
            var pos=new BlockPos(x0+19-col,212-row,z0+22);
            level.setBlockAndUpdate(pos.south(),Blocks.STONE.defaultBlockState());
            ItemFrame frame=new ItemFrame(level,pos,Direction.NORTH);
            String name="MW4:large:"+(row+1)+"-"+(col+1);
            var stack=MapItem.create(level,128*col,128*row,(byte)0,false,false);
            stack.set(DataComponents.CUSTOM_NAME,Component.literal(name));
            FrameTest.ids.put(stack.get(DataComponents.MAP_ID),name);
            var tile=MapItem.getSavedData(stack,level);
            for(int y=0;y<128;y++)for(int x=0;x<128;x++){
                int u=x+128*col, v=y+128*row;
                if(v>=2880)continue;
                int color=1+Math.floorMod(u/19 + v/33 + (u*v/853),58);
                tile.colors[x+y*128]=(byte)(4*color+Math.floorMod((u/2+v/2)^(u+v),3));
            }
            tile.setDirty();
            frame.setItem(stack,false);
            if(!level.addFreshEntity(frame))throw new AssertionError("spawn failed "+name);
        }
        System.out.println("VERIFY Large 40x23 synthetic MW4 in 5120x2944, 5120x2880 nonpadding, "+FrameTest.ids.size()+" unique maps");
    }

    @Override public void runTest(ClientGameTestContext ctx) {
        ctx.runOnClient(m->FrameTest.device(true));
        try(var world=ctx.worldBuilder().create()){
            world.getServer().runOnServer(LargeWall::build);
            long previous=-1,lastDraws=0;
            int stable=0;
            for(int t=0;t<1000;t+=20){
                ctx.waitTicks(20);
                String line=ctx.computeOnClient(m->FrameTest.stats());
                long uploads=FrameTest.field(line,"uploads"),draws=FrameTest.wallSubmissions.get();
                System.out.println("VERIFY Large +"+(t+20)+" ticks wallSubmissions="+draws+" "+line);
                if(line.endsWith(" vanilla"))throw new AssertionError("fallback activated "+line);
                if(FrameTest.field(line,"frames")==COUNT&&FrameTest.field(line,"synced")==COUNT&&
                        FrameTest.field(line,"owned")==COUNT&&FrameTest.field(line,"pending")==0&&
                        FrameTest.field(line,"sharedPages")==FrameTest.field(line,"activePages")&&
                        FrameTest.field(line,"ready")==0&&uploads==previous&&draws>lastDraws)stable++;
                else stable=0;
                previous=uploads;
                lastDraws=draws;
                if(stable>=2){
                    ctx.runOnClient(m->FrameTest.report(m,"large"));
                    System.out.println("VERIFY client rendered 920 frames; all resident, submission continued, upload count stable >=40 ticks");
                    return;
                }
            }
            throw new AssertionError("wall never reached full stable residency");
        }
    }
}
