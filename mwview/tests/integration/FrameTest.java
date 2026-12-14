package checks;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import net.fabricmc.fabric.api.client.gametest.v1.FabricClientGameTest;
import net.fabricmc.fabric.api.client.gametest.v1.context.ClientGameTestContext;
import net.fabricmc.fabric.api.client.command.v2.ClientCommands;
import net.fabricmc.fabric.api.client.command.v2.FabricClientCommandSource;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.client.Minecraft;
import net.minecraft.client.renderer.entity.state.ItemFrameRenderState;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.item.MapItem;
import net.minecraft.world.level.saveddata.maps.MapItemSavedData;
import net.minecraft.world.level.saveddata.maps.MapId;
import net.minecraft.server.MinecraftServer;

public class FrameTest implements FabricClientGameTest {
    static final Map<MapId,String> ids=new ConcurrentHashMap<>();
    static final Set<String> submitted=ConcurrentHashMap.newKeySet();
    static final AtomicInteger count=new AtomicInteger();
    public static final AtomicInteger wallSubmissions=new AtomicInteger();
    static long field(String line,String key) {
        for(String token:line.split(" ")) if(token.startsWith(key+"="))return Long.parseLong(token.substring(key.length()+1));
        return -1;
    }
    // The device API differs between 26.1.2 and 26.3. Use the actual runtime
    // backend reported by the mod rather than binding tests to a specific API.
    static void device(boolean requireVulkan) {
        String status=stats();
        System.out.println("VERIFY client "+status);
        if(requireVulkan && !status.toLowerCase(Locale.ROOT).contains("backend=vulkan"))
            throw new AssertionError("unintended backend "+status);
    }
    static MapId edited;
    static int wallX,wallZ;
    static int uploads(){
        return Integer.parseInt(stats().split("uploads=")[1].split(" ")[0]);
    }
    record Expected(BlockPos pos, int rotation, MapId map, String name, byte[] pixels) {}
    static final Map<Integer, Expected> expected=new ConcurrentHashMap<>();
    static long verifyNetwork(boolean afterEdit) {
        try {
            var net=Class.forName("mwview.net.WallClient");
            var frames=(Collection<?>)net.getMethod("frames").invoke(null);
            var colors=net.getMethod("colors",int.class);
            var revision=(long)net.getMethod("revision").invoke(null);
            if(Boolean.getBoolean("check.nopeer")){
                if(!frames.isEmpty() || colors.invoke(null,edited.id())!=null)throw new AssertionError("unexpected companion data");
                var s=stats();
                if(!s.contains("frames=10 synced=0 ") || field(s,"owned")!=10 || wallSubmissions.get()==0)
                    throw new AssertionError("no local rendering "+s);
                int uploads=Integer.parseInt(s.split("uploads=")[1].split(" ")[0]);
                System.out.println("VERIFY no companion, local uploads="+uploads+" afterEdit="+afterEdit+" "+s);
                return uploads;
            }
            if(frames.size()!=expected.size()) throw new AssertionError("manifest count="+frames.size()+" expected="+expected.size());
            for(Object frame:frames) {
                var f=frame.getClass();
                var exp=expected.get(f.getMethod("entityId").invoke(frame));
                if(exp==null || !exp.pos.equals(f.getMethod("pos").invoke(frame))
                        || Direction.NORTH!=f.getMethod("facing").invoke(frame)
                        || exp.rotation!=(int)f.getMethod("rotation").invoke(frame)
                        || exp.map.id()!=(int)f.getMethod("mapId").invoke(frame)
                        || !exp.name.equals(f.getMethod("name").invoke(frame))) throw new AssertionError("wrong frame "+frame);
                byte[] want=exp.pixels.clone();
                if(afterEdit&&exp.map.equals(edited))want[8+9*128]=(byte)241;
                var got=(byte[])colors.invoke(null,exp.map.id());
                if(!Arrays.equals(want,got))throw new AssertionError("sync mismatch "+exp.name);
            }
            System.out.println("VERIFY negotiated "+expected.size()+" exact MW frames, revision="+revision+" afterEdit="+afterEdit);
            return revision;
        }catch(ReflectiveOperationException e){throw new AssertionError(e);}
    }
    static String stats(){
        if(!FabricLoader.getInstance().isModLoaded("mwview")) return "baseline";
        try {
            var method=Class.forName("mwview.client.WallRenderer").getDeclaredMethod("stats");
            method.setAccessible(true);
            return (String)method.invoke(null);
        }
        catch(ReflectiveOperationException e){throw new AssertionError(e);}
    }
    static void command(Minecraft mc,String arg){
        try {
            var source=(FabricClientCommandSource)(Object)mc.getConnection().getSuggestionsProvider();
            int value=ClientCommands.getActiveDispatcher().execute("mwview "+arg,source);
            System.out.println("VERIFY command="+arg+" result="+value);
        } catch(Exception e){throw new AssertionError("command "+arg,e);}
    }
    static void report(Minecraft m,String when){
        try{
            if(Boolean.getBoolean("check.iris")){
                var api=Class.forName("net.irisshaders.iris.api.v0.IrisApi");
                var iris=api.getMethod("getInstance").invoke(null);
                System.out.println("VERIFY Iris isShaderPackInUse="+api.getMethod("isShaderPackInUse").invoke(iris));
            }
            var tm=m.getTextureManager();
            var byPath=tm.getClass().getDeclaredField("byPath");
            byPath.setAccessible(true);
            var pages=new TreeMap<String,String>();
            for(var entry:((Map<?,?>)byPath.get(tm)).entrySet()){
                String id=entry.getKey().toString();
                if(!id.startsWith("mwview:wall/")) continue;
                var gpu=((net.minecraft.client.renderer.texture.AbstractTexture)entry.getValue()).getTexture();
                pages.put(id,gpu.getWidth(0)+"x"+gpu.getHeight(0)+" mip="+gpu.getMipLevels());
            }
            int nearby=0;
            for(var e:m.level.entitiesForRendering()) if(e instanceof ItemFrame)nearby++;
            System.out.println("VERIFY "+when+" tracked="+nearby+" atlas="+pages+" stats="+stats());
        }catch(ReflectiveOperationException e){throw new AssertionError(e);}
    }
    public static void recordFrame(ItemFrameRenderState s){
        if(s.mapId==null)return;
        String id=ids.get(s.mapId);
        if(id!=null) {
            submitted.add(id);
            count.incrementAndGet();
        }
    }

    static void build(MinecraftServer server) {
        var level=server.overworld();
        var p=server.getPlayerList().getPlayers().getFirst();
        int x0=p.blockPosition().getX(), z0=p.blockPosition().getZ();
        wallX=x0;wallZ=z0+5;
        for(int dx=-2;dx<=2;dx++)for(int dz=-2;dz<=2;dz++)
            level.setBlockAndUpdate(new BlockPos(x0+dx,199,z0+dz),Blocks.STONE.defaultBlockState());
        p.teleportTo(level,x0+.5,200,z0+.5,Set.of(),0,0,true);
        for(int row=0;row<2;row++)for(int col=0;col<6;col++){
            int i=row*6+col;
            var pos=new BlockPos(x0+3-col,202-row,z0+5);
            level.setBlockAndUpdate(pos.south(),Blocks.STONE.defaultBlockState());
            ItemFrame frame=new ItemFrame(level,pos,Direction.NORTH);
            String name=col<2 ? "MW4:demo:"+(row+1)+"-"+(col+1) :
                    col<5 ? "MW9:detail:"+(row+1)+"-"+(col-1) : (row==0?"Unrelated":"MW4:invalid:0-0");
            var stack=MapItem.create(level,128*col,128*row,(byte)0,false,false);
            stack.set(DataComponents.CUSTOM_NAME,Component.literal(name));
            var id=stack.get(DataComponents.MAP_ID);
            ids.put(id,name);
            if(i==2)edited=id;
            var data=MapItem.getSavedData(stack,level);
            for(int z=0;z<128;z++)for(int x=0;x<128;x++)
                data.setColor(x,z,(byte)(4*(1+(i*9+x/6+z/9)%54)+(x+z)%3));
            frame.setItem(stack,false);
            if(col==4&&row==1)frame.setRotation(1);
            if(!level.addFreshEntity(frame))throw new AssertionError("spawn failed "+name);
            if(col!=5)expected.put(frame.getId(),new Expected(pos,frame.getRotation(),id,name,data.colors.clone()));
        }
        System.out.println("VERIFY spawned 4 MW4, 6 MW9 (one rotated), 2 plain frames");
    }

    @Override public void runTest(ClientGameTestContext ctx){
        ctx.runOnClient(m->device(Boolean.getBoolean("check.vulkan")));
        try(var world=ctx.worldBuilder().create()) {
            world.getServer().runOnServer(FrameTest::build);
            ctx.waitFor(m->m.level!=null && ids.keySet().stream().allMatch(k->m.level.getMapData(k)!=null),500);
            ctx.waitTicks(40);
            ctx.runOnClient(m->System.out.println("VERIFY before edit "+stats()+"; draws="+count+"; walls="+wallSubmissions+"; names="+submitted));
            ctx.waitFor(m->field(stats(),"owned")==10 && wallSubmissions.get()>0,200);
            if(!submitted.contains("Unrelated")||!submitted.contains("MW4:invalid:0-0"))throw new AssertionError("vanilla pass missing "+submitted);
            long rev1=ctx.computeOnClient(m->verifyNetwork(false));
            ctx.waitTicks(30);
            if(ctx.computeOnClient(m->verifyNetwork(false))!=rev1)throw new AssertionError("unchanged maps published again");
            int baseline=ctx.computeOnClient(m->uploads());
            world.getServer().runOnServer(s->s.overworld().getMapData(edited).setColor(8,9,(byte)241));
            ctx.waitFor(m->m.level.getMapData(edited).colors[8+9*128]==(byte)241,200);
            ctx.waitTicks(25);
            ctx.runOnClient(m->System.out.println("VERIFY after edit "+stats()+"; draws="+count));
            if(ctx.computeOnClient(m->verifyNetwork(true))<=rev1)throw new AssertionError("no network update after edit");
            int first=ctx.computeOnClient(m->uploads());
            world.getServer().runOnServer(s->s.overworld().getMapData(edited).setColor(127,127,(byte)34));
            ctx.waitFor(m->m.level.getMapData(edited).colors[127*128+127]==(byte)34,200);
            ctx.waitTicks(30);
            int second=ctx.computeOnClient(m->uploads());
            if(first-baseline!=1 || second-first!=4) throw new AssertionError("edit footprint "+baseline+"/"+first+"/"+second);
            System.out.println("VERIFY MW9:detail:1-1 baseline uploads="+baseline+" after (8,9)="+first+" after (127,127)="+second);
            ctx.runOnClient(m->{report(m,"auto");command(m,"raw");});
            ctx.waitTicks(10);
            ctx.runOnClient(m->{report(m,"raw");command(m,"mixed");});
            ctx.waitTicks(20);
            ctx.runOnClient(m->{report(m,"mixed");command(m,"auto");});
            ctx.waitTicks(15);
            world.getServer().runOnServer(server->{
                var p=server.getPlayerList().getPlayers().getFirst();
                var level=server.overworld();
                for(int x=-1;x<=1;x++)for(int z=-1;z<=1;z++)
                    level.setBlockAndUpdate(new BlockPos(wallX+x,199,wallZ-80+z),Blocks.STONE.defaultBlockState());
                p.teleportTo(level,wallX+.5,200,wallZ-80+.5,Set.of(),0,0,true);
            });
            ctx.waitTicks(45);
            ctx.runOnClient(m->report(m,"80blocks"));
            System.out.println("VERIFY client rendered wall including ordinary frames and received incremental update");
        }
    }
}
