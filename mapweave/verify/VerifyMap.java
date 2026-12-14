// SPDX-License-Identifier: GPL-3.0-only
import java.awt.image.BufferedImage;
import java.io.*;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.*;
import java.util.*;
import java.util.zip.GZIPInputStream;
import javax.imageio.ImageIO;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.item.*;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.MapColor;
import net.minecraft.world.level.material.MapColor.Brightness;

/**
 * Offline, independent verification of MapWeave outputs on the 26.1.2 game classpath.
 * Retains only one NBT region at a time. One XZ location has a single state, with
 * up to ten consecutive blocks of it for a fluid column. Never infer height from a PNG.
 */
public final class VerifyMap {
    static void check(boolean ok, String message) {
        if (!ok) throw new AssertionError(message);
    }
    static BlockPos position(CompoundTag t, String key) {
        var v = t.getCompound(key).orElseThrow();
        return new BlockPos(v.getInt("x").orElseThrow(), v.getInt("y").orElseThrow(), v.getInt("z").orElseThrow());
    }
    static String material(BlockState state) {
        return BuiltInRegistries.BLOCK.getKey(state.getBlock()).toString();
    }

    final int width, length, nx, nz;
    final byte[] ids;
    final short[] top, mask;
    final List<BlockState> states = new ArrayList<>(List.of(Blocks.AIR.defaultBlockState()));
    final IdentityHashMap<BlockState,Integer> indices = new IdentityHashMap<>();
    final long[] counts = new long[256];
    final BufferedImage image;
    final Path directory;

    VerifyMap(Path directory) throws IOException {
        this.directory = directory;
        image = Objects.requireNonNull(ImageIO.read(directory.resolve("map.png").toFile()));
        width = image.getWidth();
        length = Math.addExact(image.getHeight(), 1);
        nx = Math.ceilDiv(width,128);
        nz = Math.ceilDiv(length-1,128);
        int size = Math.multiplyExact(width,length);
        ids = new byte[size];
        top = new short[size];
        mask = new short[size];
    }

    int stateIndex(BlockState s) {
        return indices.computeIfAbsent(s, k -> {
            check(states.size() < 256, "Too many different states");
            states.add(k);
            return states.size()-1;
        });
    }

    void block(int x, int y, int z, int id, boolean slice) {
        int i = z*width+x;
        if (slice) {
            int delta = top[i]-y;
            if (id != (ids[i]&255) || delta < 0 || delta >= 10 || (mask[i] & (1 << delta)) == 0)
                throw new AssertionError("Extra, duplicate or different split block at "+x+","+y+","+z);
            mask[i] &= ~(1 << delta); // Consume exactly one occurrence from the full schematic.
            return;
        }
        if (mask[i]==0) {
            ids[i]=(byte)id;
            top[i]=(short)y;
            mask[i]=1;
        } else {
            int delta = y-top[i];
            check(id==(ids[i]&255) && Math.abs(delta)<10, "Mixed or oversized column");
            int bits = delta>0 ? (mask[i]<<delta) : mask[i];
            int bit = 1 << Math.max(0,-delta);
            check(bits<1024 && (bits & bit)==0, "Duplicate block or excessive water depth");
            top[i]=(short)Math.max(y,top[i]);
            mask[i]=(short)(bits|bit);
        }
        counts[id]++;
    }

    final class Projection {
        int x0=Integer.MAX_VALUE,y0=Integer.MAX_VALUE,z0=Integer.MAX_VALUE,x1,y1,z1;
        long volume, blocks, bytes;
        final String expected;
        final Set<String> regions = new HashSet<>();

        Projection(String expected) { this.expected=expected; }
        void region(CompoundTag region) {
            var off=position(region,"Position");
            var dim=position(region,"Size");
            int w=dim.getX(),h=dim.getY(),l=dim.getZ();
            check(w>0 && h>0 && l>0 && off.getX()>=0 && off.getY()>=0 && off.getZ()>=0
                  && off.getX()<=width-w && off.getY()<=384-h && off.getZ()<=length-l, "Region bounds");
            x0=Math.min(x0,off.getX()); y0=Math.min(y0,off.getY()); z0=Math.min(z0,off.getZ());
            x1=Math.max(x1,off.getX()+w); y1=Math.max(y1,off.getY()+h); z1=Math.max(z1,off.getZ()+l);
            for (String key : List.of("Entities","TileEntities","PendingBlockTicks","PendingFluidTicks"))
                check(region.getList(key).orElseThrow().isEmpty(), "Unexpected "+key);
            var tags=region.getList("BlockStatePalette").orElseThrow();
            int[] palette=new int[tags.size()];
            check(palette.length>1 && palette.length<=256, "Invalid palette size");
            for (int i=0;i<palette.length;i++) {
                var tag=tags.getCompound(i).orElseThrow();
                var state=NbtUtils.readBlockState(BuiltInRegistries.BLOCK,tag);
                if (!NbtUtils.writeBlockState(state).equals(tag)) throw new AssertionError("Invalid state "+tag);
                check(state.isAir()==(i==0),"Air must be first and unique");
                if (i!=0) {
                    check(expected==null || material(state).equals(expected), "Wrong slice material");
                    palette[i]=stateIndex(state);
                }
            }
            long before=blocks;
            long[] words=region.getLongArray("BlockStates").orElseThrow();
            int n=Math.multiplyExact(w,Math.multiplyExact(h,l));
            int bits=Math.max(2,32-Integer.numberOfLeadingZeros(palette.length-1));
            check(((long)n*bits+63)/64==words.length, "Wrong packed word count");
            volume+=n;
            bytes+=8L*words.length;
            int bitmask=(1<<bits)-1;
            for (int i=0;i<n;) {
                long bit=(long)i*bits;
                int word=(int)(bit>>>6),shift=(int)bit&63;
                // A run of air can be skipped, but the last index may straddle the next word.
                if (words[word]==0 && shift+bits<=64) { i+=(64-shift)/bits; continue; }
                long packed=words[word]>>>shift;
                if (shift+bits>64) packed|=words[word+1]<<(64-shift);
                int id=palette[(int)packed&bitmask];
                if (id!=0) {
                    int row=i/w;
                    block(off.getX()+i%w,off.getY()+row/l,off.getZ()+row%l,id,expected!=null);
                    blocks++;
                }
                i++;
            }
            check(blocks>before, "Air-only region");
        }

        void read(Path file) throws IOException {
            var root=new CompoundTag();
            boolean seen=false;
            try (var input=new DataInputStream(new BufferedInputStream(
                    new GZIPInputStream(Files.newInputStream(file),65536),65536))) {
                check(input.readUnsignedByte()==Tag.TAG_COMPOUND && input.readUTF().isEmpty(), "Root tag");
                for (int type; (type=input.readUnsignedByte())!=Tag.TAG_END;) {
                    String name=input.readUTF();
                    if (name.equals("Regions")) {
                        check(!seen && type==Tag.TAG_COMPOUND, "Regions");
                        seen=true;
                        for (int kind; (kind=input.readUnsignedByte())!=Tag.TAG_END;) {
                            check(kind==Tag.TAG_COMPOUND && regions.add(input.readUTF()),"Duplicate region");
                            region(CompoundTag.TYPE.load(input,NbtAccounter.create(128L<<20)));
                        }
                    } else {
                        check(!root.contains(name),"Duplicate header");
                        root.put(name,TagTypes.getType(type).load(input,NbtAccounter.create(1L<<20)));
                    }
                }
                check(input.read()==-1,"Trailing bytes");
            }
            check(root.getIntOr("MinecraftDataVersion",-1)==4790 && root.getIntOr("Version",-1)==7
                && root.getIntOr("SubVersion",-1)==1, "Wrong version "+file);
            var meta=root.getCompound("Metadata").orElseThrow();
            var dim=new BlockPos(x1-x0,y1-y0,z1-z0);
            check(seen && !regions.isEmpty() && regions.size()==meta.getInt("RegionCount").orElseThrow(),"Region count");
            check(dim.equals(position(meta,"EnclosingSize")),"EnclosingSize "+file);
            check(volume==meta.getLong("TotalVolume").orElseThrow(),"TotalVolume "+file);
            check(blocks==meta.getLong("TotalBlocks").orElseThrow(),"TotalBlocks "+file);
            if (expected!=null) check(dim.getX()<=1920 && dim.getZ()<=1080,"Oversize slice "+file);
        }
    }

    Map<String,Long> inventory() throws IOException {
        var amounts=new TreeMap<String,Long>();
        for (int i=1; i<states.size(); i++) amounts.merge(material(states.get(i)),counts[i],Long::sum);
        var read=new TreeMap<String,Long>();
        for (var line : Files.readAllLines(directory.resolve("materials.csv")).stream().skip(1).toList()) {
            var f=line.split(",",3);
            check(read.put(f[0],Long.valueOf(f[1]))==null,"Duplicate CSV material");
        }
        check(amounts.equals(read),"materials.csv differs");
        Path stock=directory.resolve("supplies.csv");
        if (Files.exists(stock)) {
            Set<String> pending=new HashSet<>(amounts.keySet());
            for (var line : Files.readAllLines(stock).stream().skip(1).toList()) {
                var fields=line.split(",");
                check(pending.remove(fields[0]),"Unexpected material in supplies.csv");
                long n=amounts.get(fields[0]);
                check(line.equals(String.join(",",fields[0],""+n,""+Math.ceilDiv(n,64),""+Math.ceilDiv(n,1728),
                     ""+(n/1728),""+(n%1728/64),""+(n%64))),"Incorrect packing "+fields[0]);
            }
            check(pending.isEmpty(),"Incomplete supplies.csv");
        }
        return amounts;
    }

    void replay() throws Exception {
        var resolve=MapItem.class.getDeclaredMethod("getCorrectStateForFluidBlock",Level.class,BlockState.class,BlockPos.class);
        resolve.setAccessible(true);
        var dummy=EmptyBlockGetter.INSTANCE;
        int[] north=new int[width];
        byte[] codes=new byte[width*(length-1)];
        long wet=0;
        var pos=new BlockPos.MutableBlockPos();
        for (int z=0;z<length;z++) for (int x=0;x<width;x++) {
            int i=z*width+x, y=top[i], n=Integer.bitCount(mask[i]);
            if (n==0 || mask[i]!=(1<<n)-1) throw new AssertionError("Missing or hollow column at "+x+","+z);
            pos.set(x,y,z);
            var state=states.get(ids[i]&255);
            boolean fluid=!state.getFluidState().isEmpty();
            if (fluid) {
                check(state.getBlock() instanceof LeavesBlock && state.getValue(LeavesBlock.PERSISTENT),"Nonpersistent water");
                wet+=n;
                state=(BlockState)resolve.invoke(Items.FILLED_MAP,null,state,pos);
            } else check(n==1,"Multiple dry blocks per column");
            var color=state.getMapColor(dummy,pos);
            check(color!=MapColor.NONE && (color==MapColor.WATER)==fluid,"Unexpected game map colour");
            int parity=(x+z-1)&1;
            Brightness shade;
            if (fluid) {
                double s=n*0.1+parity*0.2;
                shade=s<0.5?Brightness.HIGH:s>0.9?Brightness.LOW:Brightness.NORMAL;
            } else {
                double s=(y-north[x])*4.0/5+(parity-0.5)*0.4;
                shade=s>0.6?Brightness.HIGH:s< -0.6?Brightness.LOW:Brightness.NORMAL;
            }
            north[x]=y;
            if (z==0) continue;
            if (color.calculateARGBColor(shade)!=image.getRGB(x,z-1))
                throw new AssertionError("map.png differs at "+x+","+(z-1));
            codes[i-width]=color.getPackedId(shade);
        }
        System.out.printf("pixels=%d mismatches=0 wetLeaves=%d%n",codes.length,wet);
        Path template=directory.resolve("full.mwtemplate");
        if (Files.exists(template)) checkTemplate(template,codes);
        else check(!Files.exists(directory.resolve("tiles.csv")),"Missing template");
    }

    void checkTemplate(Path path, byte[] codes) throws IOException {
        var b=ByteBuffer.wrap(Files.readAllBytes(path)).order(ByteOrder.LITTLE_ENDIAN);
        check(b.getLong()==0x00004c504d54574dL && b.getShort()==1 && b.getShort()==128,"Template magic/version");
        int scale=b.getShort();
        check(scale>0 && b.getShort()==scale*scale,"Scale");
        b.position(32);
        check(b.getInt()*scale==width && b.getInt()*scale==length-1 && b.getInt()==width
                && b.getInt()==length-1 && b.getInt()==nx && b.getInt()==nz,"Template dimensions");
        check(b.getInt()==0 && b.getInt()==0 && b.getInt()==1 && b.getInt()==4790, "Template origin and data version");
        int name=b.getInt();
        check(name>=0 && b.remaining()==name+18448L*nx*nz,"Template length");
        b.position(b.position()+name);
        Path tiles=directory.resolve("tiles.csv");
        List<String> rows=Files.exists(tiles)?Files.readAllLines(tiles):null;
        if (rows!=null) check(rows.size()==1+nx*nz,"tiles.csv length");
        long covered=0;
        for (int r=0;r<nz;r++) for (int c=0;c<nx;c++) {
            int x0=c*128,z0=r*128+1,w=Math.min(width-x0,128),h=Math.min(length-z0,128);
            check(b.getInt()==r+1 && b.getInt()==c+1 && b.getInt()==x0 && b.getInt()==z0, "Template tile position");
            int start=b.position(),valid=0,blocks=0,water=0,lo=384,hi=0;
            for (int j=0;j<16384;j++) {
                int x=x0+j%128,z=z0+j/128;
                boolean active=(b.get(start+16384+j/8)&(1<<(j%8)))!=0;
                if (x>=width || z>=length) check(!active && b.get(start+j)==0,"Padded pixel not empty");
                else {
                    if (active) valid++;
                    if (b.get(start+j)!=codes[(z-1)*width+x]) throw new AssertionError("Template mismatch "+x+","+z);
                }
            }
            for (int z=r==0?0:z0;z<z0+h;z++) for (int x=x0;x<x0+w;x++) {
                int i=z*width+x, n=Integer.bitCount(mask[i]);
                blocks+=n;
                if(!states.get(ids[i]&255).getFluidState().isEmpty()) water+=n;
                lo=Math.min(lo,top[i]+1-n);
                hi=Math.max(hi,top[i]);
            }
            if (rows!=null) check(rows.get(1+r*nx+c).equals((r+1)+","+(c+1)+","+x0+","+z0+","+w+","+h+","+
                    valid+","+blocks+","+water+","+lo+","+hi),"Tile inventory "+r+","+c);
            covered+=valid;
            b.position(start+18432);
        }
        System.out.printf("template=%dx%d valid=%d padding=OK tileManifest=%b%n",nx,nz,covered,rows!=null);
    }

    void run() throws Exception {
        var full=new Projection(null);
        full.read(directory.resolve("full.litematic"));
        var amounts=inventory();
        replay();
        System.out.printf("full: blocks=%d regions=%d volume=%d rawPackedBytes=%d CSV=OK%n",
                full.blocks,full.regions.size(),full.volume,full.bytes);
        Path split=directory.resolve("split"), index=directory.resolve("slices.csv");
        if (Files.isDirectory(split)) {
            Set<String> lines=Files.exists(index) ? new HashSet<>(Files.readAllLines(index).stream().skip(1).toList()) : null;
            int files=0;
            try (var stream=Files.newDirectoryStream(split,"*.litematic")) {
                for (var file:stream) {
                    String name="minecraft:"+file.getFileName().toString().replaceFirst("(?:__x[0-9]+_z[0-9]+)?[.]litematic$","");
                    var s=new Projection(name);
                    s.read(file);
                    if (lines!=null) check(lines.remove(name+",split/"+file.getFileName()+","+s.blocks+","+s.x0+","+s.y0+","+s.z0+
                        ","+(s.x1-s.x0)+","+(s.y1-s.y0)+","+(s.z1-s.z0)),"Missing slice row "+file);
                    files++;
                }
            }
            check(lines==null || lines.isEmpty(),"Unmatched slice rows");
            check(files>=amounts.size(),"Missing slices");
            for (short bits : mask) check(bits==0,"Missing block in split union");
            System.out.printf("split=%d coordinates, counts and states identical%n",files);
        } else check(!Files.exists(index),"Missing split directory");
        System.out.println("PASS");
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        check(SharedConstants.getCurrentVersion().id().equals("26.1.2"),"Requires Java Edition 26.1.2");
        Bootstrap.bootStrap();
        for (String arg : args) new VerifyMap(Path.of(arg)).run();
    }
}
