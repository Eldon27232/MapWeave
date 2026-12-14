package moyufu.wallmaps;

import it.unimi.dsi.fastutil.longs.Long2ObjectOpenHashMap;
import java.util.Arrays;
import java.util.Random;

public final class GridTest {
    record Tile(int u, int v) implements WallGrid.Point {}
    static void check(boolean ok) { if (!ok) throw new AssertionError(); }
    public static void main(String[] args) {
        var full = new Long2ObjectOpenHashMap<Tile>();
        for (int i = 0; i < 940; i++) {
            int x = i % 47 - 4135, y = i / 47 - 75;
            full.put(WallGrid.key(x,y), new Tile(x,y));
        }
        var pages = WallGrid.pages(full, 128);
        check(pages.size()==1 && pages.getFirst().members().size()==940);
        check(pages.getFirst().bounds().equals(new WallGrid.Bounds(-4135,-75,47,20)));
        var lights = new int[940];
        Arrays.fill(lights, 15728850);
        check(WallGrid.merge(47,20,lights).equals(java.util.List.of(new WallGrid.Rect(0,0,47,20,15728850))));
        var split = WallGrid.pages(full,32);
        check(split.size()==2 && split.stream().mapToInt(p->p.members().size()).sum()==940);
        for (int angle = 0; angle < 4; angle++) {
            for (int y=0; y<128; ++y) for (int x=0;x<128;++x) {
                int u=x,v=y;
                for (int i=0; i<angle; ++i) {int p=u;u=127-v;v=p;}
                check(WallGrid.sourceIndex(u,v,angle)==128*y+x);
            }
        }
        var random = new Random(940);
        for (int test=0;test<64;test++) {
            int[] grid=new int[940];
            for (int i=0;i<grid.length;i++) grid[i]=random.nextInt(5)-1;
            int[] decoded=new int[940];
            Arrays.fill(decoded,-1);
            for (var r:WallGrid.merge(47,20,grid.clone())) {
                for(int x=r.x();x<r.x()+r.w();x++) for(int y=r.y();y<r.y()+r.h();y++){
                    check(x<47 && y<20 && decoded[y*47+x]==-1);
                    decoded[y*47+x]=r.light();
                }
            }
            check(Arrays.equals(grid,decoded));
        }
        System.out.println("OK 940 tiles, one quad, page limit, all rotations, holes and light partitions");
    }
}
