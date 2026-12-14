package checks;
import net.fabricmc.fabric.api.gametest.v1.GameTest;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.gametest.framework.GameTestHelper;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.item.MapItem;
import net.minecraft.server.level.ServerLevel;
import java.util.Collection;
public class ServerTest {
    private static void index(ServerLevel level, ItemFrame frame, int val, int angle) {
        try{
            var type=Class.forName("mwview.net.WallServer");
            var frames=(Collection<?>)type.getMethod("frames",ServerLevel.class).invoke(null,level);
            if(frames.size()!=2)throw new AssertionError("connected pair not populated, "+frames.size());
            var snapshot=frames.stream().map(mwview.net.Frame.class::cast)
                    .filter(f->f.entityId()==frame.getId()).findFirst().orElseThrow();
            if(!snapshot.getClass().getMethod("rotation").invoke(snapshot).equals(angle))throw new AssertionError("rotation not updated");
            int mapId=frame.getItem().get(DataComponents.MAP_ID).id();
            var pixels=(byte[])type.getMethod("colors",ServerLevel.class,int.class).invoke(null,level,mapId);
            if(pixels==null || pixels[56+66*128]!=val)throw new AssertionError("server snapshot mismatch");
        }catch(ReflectiveOperationException exc){throw new AssertionError(exc);}
    }
    @GameTest(maxTicks=180)
    public void standalone(GameTestHelper h){
        var level=h.getLevel();
        h.assertTrue(FabricLoader.getInstance().isModLoaded("mwview"),"MWView not loaded");
        h.assertTrue(level.getServer().isDedicatedServer(),"not a dedicated test server");
        var pos=h.absolutePos(new BlockPos(1,2,2));
        level.setBlockAndUpdate(pos.north(),Blocks.STONE.defaultBlockState());
        var frame=new ItemFrame(level,pos,Direction.SOUTH);
        var stack=MapItem.create(level,0,0,(byte)0,false,false);
        stack.set(DataComponents.CUSTOM_NAME,Component.literal("MW9:standalone:1-1"));
        var data=MapItem.getSavedData(stack,level);
        data.setColor(56,66,(byte)42);
        frame.setItem(stack,false);
        h.assertTrue(level.addFreshEntity(frame),"frame spawn failed");
        h.runAfterDelay(15,()->{
            h.assertTrue(mwview.net.WallServer.frames(level).isEmpty(),"singleton indexed");
            var next=pos.east();
            level.setBlockAndUpdate(next.north(),Blocks.STONE.defaultBlockState());
            var adjacent=new ItemFrame(level,next,Direction.SOUTH);
            var other=MapItem.create(level,128,0,(byte)0,false,false);
            other.set(DataComponents.CUSTOM_NAME,Component.literal("MW9:standalone:1-2"));
            adjacent.setItem(other,false);
            h.assertTrue(level.addFreshEntity(adjacent),"second frame spawn failed");
        });
        h.runAfterDelay(35,()->{
            h.assertTrue(frame.isAlive() && frame.getItem().getHoverName().getString().equals("MW9:standalone:1-1"),"frame changed");
            h.assertTrue(data.colors[56+66*128]==42,"map data changed");
            index(level,frame,42,0);
            frame.setRotation(1);
            data.setColor(56,66,(byte)54);
        });
        h.runAfterDelay(75,()->{
            h.assertTrue(frame.isAlive() && frame.getRotation()==1 && data.colors[56+66*128]==54,"metadata or map edit reverted");
            index(level,frame,54,1);
            System.out.println("VERIFY standalone server, MW9 frame lifecycle, map and metadata preserved");
            h.succeed();
        });
    }
}
