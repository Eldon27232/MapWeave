package checks;

import mwview.server.WallControl;
import net.fabricmc.fabric.api.gametest.v1.GameTest;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponents;
import net.minecraft.gametest.framework.GameTestHelper;
import net.minecraft.network.chat.Component;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.item.MapItem;
import net.minecraft.world.level.block.Blocks;
import third.Counts;

public class ConflictCheck {
    @GameTest(maxTicks=100)
    public void coexistence(GameTestHelper h) {
        var level=h.getLevel();
        var origin=h.absolutePos(new BlockPos(1,3,2)).above(12);
        var frames=new ItemFrame[3];
        for (int i=0;i<3;i++) {
            var pos=origin.east(i);
            level.setBlockAndUpdate(pos.north(), Blocks.STONE.defaultBlockState());
            var map=MapItem.create(level,i*128,0,(byte)0,false,false);
            map.set(DataComponents.CUSTOM_NAME,Component.literal(i==2 ? "ordinary" : "MW4:probe:1-"+(i+1)));
            frames[i]=new ItemFrame(level,pos,Direction.SOUTH);
            frames[i].setItem(map,false);
            h.assertTrue(level.addFreshEntity(frames[i]),"frame spawn");
        }
        h.runAfterDelay(25,()->{
            for (int i=0;i<frames.length;i++) {
                var frame=frames[i];
                int size=WallControl.groupSize(frame);
                h.assertTrue(size==(i<2?2:0),"group size "+size);
                Counts.calls.remove(frame.getId());
                for (int k=0;k<5;k++) h.assertTrue(frame.survives(),"support check");
                int calls=Counts.calls.getOrDefault(frame.getId(),0);
                System.out.println("VERIFY third party createBoundingBox RETURN frame="+i+" size="+size+" calls="+calls);
                // One box for hasLevelCollision and one more inside canCoexist.
                h.assertTrue(calls==10,"unexpected third party count: "+calls);
            }
            System.out.println("VERIFY complete conflict fallback");
            h.succeed();
        });
    }
}
