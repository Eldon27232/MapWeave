import java.io.*;
import java.nio.file.*;
import java.util.*;
import java.util.zip.GZIPInputStream;
import it.unimi.dsi.fastutil.longs.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import static net.minecraft.nbt.Tag.*;

/** Verify a legacy projection against single legacy files or directories of material slices.
 * Positions stay in one global frame. EnclosingSize of each slice is its occupied extent.
 * Positive sizes, zero rotation. Keep only one NBT region at a time.
 * Metrics count region intersections with the schematic-local 16x16 and 16x16x16 grids.
 */
public final class VerifySparse {
    record Box(int x, int y, int z, int X, int Y, int Z, Block material) {
        boolean intersects(Box b) {
            return material == b.material && x < b.X && X > b.x && y < b.Y && Y > b.y && z < b.Z && Z > b.z;
        }
    }
    record Size(int x, int y, int z) {}
    final Long2ObjectOpenHashMap<BlockState> cells = new Long2ObjectOpenHashMap<>();
    final LongOpenHashSet chunks = new LongOpenHashSet();
    final Long2ObjectOpenHashMap<List<Box>> sections = new Long2ObjectOpenHashMap<>();
    final Set<String> names = new HashSet<>();
    Block sliceMaterial;
    int maxX, maxY, maxZ, minX=Integer.MAX_VALUE, minY=Integer.MAX_VALUE, minZ=Integer.MAX_VALUE;
    long volume, bytes, chunkVisits, sectionVisits;
    static void require(boolean ok, String message) { if (!ok) throw new IllegalStateException(message); }
    static Tag field(CompoundTag source, String key, int kind) {
        Tag tag = source.get(key);
        if (tag == null || tag.getId() != kind) throw new IllegalStateException("Missing or mistyped " + key);
        return tag;
    }
    static int number(CompoundTag t, String key) {
        field(t,key,TAG_INT); return t.getInt(key).orElseThrow();
    }
    static Size size(CompoundTag t, String key) {
        var v = (CompoundTag)field(t,key,TAG_COMPOUND);
        return new Size(number(v,"x"),number(v,"y"),number(v,"z"));
    }
    static void count(CompoundTag t, String key, long value) {
        field(t,key,value <= Integer.MAX_VALUE ? TAG_INT : TAG_LONG);
        require(t.getLong(key).orElseThrow() == value, "Incorrect " + key);
    }
    void index(Box a) {
        minX=Math.min(minX,a.x); minY=Math.min(minY,a.y); minZ=Math.min(minZ,a.z);
        maxX=Math.max(maxX,a.X); maxY=Math.max(maxY,a.Y); maxZ=Math.max(maxZ,a.Z);
        for (int x=a.x>>4; x<=((a.X-1)>>4); x++) for (int z=a.z>>4; z<=((a.Z-1)>>4); z++) {
            chunkVisits++;
            chunks.add(BlockPos.asLong(x,0,z));
            for (int y=a.y>>4; y<=((a.Y-1)>>4); y++) {
                sectionVisits++;
                var list=sections.computeIfAbsent(BlockPos.asLong(x,y,z), k -> new ArrayList<>(2));
                for (Box b:list) if (a.intersects(b)) throw new IllegalStateException("Overlapping regions " + a + " " + b);
                list.add(a);
            }
        }
    }
    void region(CompoundTag r, VerifySparse union) {
        int before=cells.size();
        Size p=size(r,"Position"), d=size(r,"Size");
        require(p.x>=0 && p.y>=0 && p.z>=0 && d.x>0 && d.y>0 && d.z>0, "Invalid coordinates");
        require((long)p.x+d.x<=33554432 && p.y+(long)d.y<=384 && (long)p.z+d.z<=33554432,"Out of bounds");
        var tags=(ListTag)field(r,"BlockStatePalette",TAG_LIST);
        var palette=new BlockState[tags.size()];
        for (int i=0;i<palette.length;i++) {
            var state=tags.getCompound(i).orElseThrow();
            palette[i]=NbtUtils.readBlockState(BuiltInRegistries.BLOCK,state);
            if (!NbtUtils.writeBlockState(palette[i]).equals(state)) throw new IllegalStateException("Invalid state " + state);
        }
        require(palette[0].isAir(),"Air must be first");
        for (String k : List.of("Entities","TileEntities","PendingBlockTicks","PendingFluidTicks"))
            require(((ListTag)field(r,k,TAG_LIST)).isEmpty(),"Nonempty " + k);
        field(r,"BlockStates",TAG_LONG_ARRAY);
        long[] words=r.getLongArray("BlockStates").orElseThrow();
        int n=Math.multiplyExact(d.x,Math.multiplyExact(d.y,d.z));
        int bits=Math.max(2,32-Integer.numberOfLeadingZeros(palette.length-1));
        require(((long)n*bits+63)/64 == words.length, "Wrong BlockStates length");
        volume+=n; bytes+=8L*words.length;
        index(new Box(p.x,p.y,p.z,p.x+d.x,p.y+d.y,p.z+d.z,null));
        long mask=(1L<<bits)-1;
        for (int i=0;i<n;) {
            long bit=(long)i*bits;
            int word=(int)(bit>>>6), offset=(int)bit&63;
            // Skip empty words without skipping an entry that straddles two words.
            if (words[word]==0 && offset+bits<=64) { i+=(64-offset)/bits; continue; }
            long value=words[word]>>>offset;
            if (offset+bits>64) value|=words[word+1]<<(64-offset);
            BlockState state=palette[(int)(value&mask)];
            if (!state.isAir()) {
                if (union!=null) {
                    if (sliceMaterial==null) sliceMaterial=state.getBlock();
                    require(sliceMaterial==state.getBlock(), "Mixed materials in one slice");
                }
                int row=i/d.x;
                long key=BlockPos.asLong(p.x+i%d.x,p.y+row/d.z,p.z+row%d.z);
                if (cells.put(key,state)!=null) throw new IllegalStateException("Duplicate block " + BlockPos.of(key));
            }
            i++;
        }
        if (union!=null && cells.size()==before)
            throw new IllegalStateException("Pure-air region in slice at " + p);
        // Air in one material file may enclose blocks in a different material file.
        // Still reject overlapping boxes of the same material and any occupied collision.
        if (union!=null) union.index(new Box(p.x,p.y,p.z,p.x+d.x,p.y+d.y,p.z+d.z,sliceMaterial));
    }
    void verifySlice(VerifySparse union, Size extent) {
        require(extent.x<=1920 && extent.z<=1080, "Slice exceeds 1920x1080 XZ");
        int x0=Integer.MAX_VALUE, y0=Integer.MAX_VALUE, z0=Integer.MAX_VALUE, x1=0, y1=0, z1=0;
        for (var e:cells.long2ObjectEntrySet()) {
            long key=e.getLongKey();
            var pos=BlockPos.of(key);
            if (union.cells.put(key,e.getValue())!=null)
                throw new IllegalStateException("Duplicate block in slices " + pos);
            x0=Math.min(x0,pos.getX()); y0=Math.min(y0,pos.getY()); z0=Math.min(z0,pos.getZ());
            x1=Math.max(x1,pos.getX()+1); y1=Math.max(y1,pos.getY()+1); z1=Math.max(z1,pos.getZ()+1);
        }
        require(minX==x0 && minY==y0 && minZ==z0 && maxX==x1 && maxY==y1 && maxZ==z1,
                "Slice region bounds do not match occupied bounds");
        union.volume+=volume; union.bytes+=bytes;
    }
    void load(Path path, VerifySparse union) throws IOException {
        long start=System.nanoTime();
        var root=new CompoundTag();
        boolean sawRegions=false;
        try (var in=new DataInputStream(new BufferedInputStream(new GZIPInputStream(Files.newInputStream(path),65536),65536))) {
            require(in.readUnsignedByte()==TAG_COMPOUND && in.readUTF().isEmpty(), "Root tag");
            for (int type; (type=in.readUnsignedByte())!=TAG_END;) {
                String name=in.readUTF();
                if (name.equals("Regions")) {
                    require(!sawRegions && type==TAG_COMPOUND,"Regions tag");
                    sawRegions=true;
                    for (int kind; (kind=in.readUnsignedByte())!=TAG_END;) {
                        require(kind==TAG_COMPOUND && names.add(in.readUTF()),"Invalid or duplicate region");
                        region(CompoundTag.TYPE.load(in, NbtAccounter.create(128L<<20)), union);
                    }
                } else {
                    require(!root.contains(name),"Duplicate header " + name);
                    root.put(name,TagTypes.getType(type).load(in,NbtAccounter.create(1L<<20)));
                }
            }
            require(in.read()==-1,"Trailing data");
        }
        require(number(root,"Version")==7 && number(root,"SubVersion")==1 && number(root,"MinecraftDataVersion")==4790,"Version");
        var meta=(CompoundTag)field(root,"Metadata",TAG_COMPOUND);
        for (String k: List.of("TimeCreated","TimeModified")) field(meta,k,TAG_LONG);
        for (String k: List.of("Name","Author","Description")) field(meta,k,TAG_STRING);
        require(sawRegions && !names.isEmpty() && number(meta,"RegionCount")==names.size(),"Region count");
        count(meta,"TotalBlocks",cells.size()); count(meta,"TotalVolume",volume);
        Size extent=new Size(maxX-minX,maxY-minY,maxZ-minZ);
        require(size(meta,"EnclosingSize").equals(extent),"EnclosingSize differs from maxExclusive - min");
        if (union==null) require(minX==0 && minY==0 && minZ==0,"Missing legacy origin");
        else verifySlice(union,extent);
        double ms=(System.nanoTime()-start)*1e-6;
        System.out.printf(Locale.ROOT,
            "%s%nPASS version=7.1 dataVersion=4790 min=%d,%d,%d size=%dx%dx%d blocks=%d regions=%d volume=%d blockStatesBytes=%d fileBytes=%d chunkVisits=%d uniqueChunks=%d sectionVisits=%d uniqueSections=%d offlineReadAndVerifyMs=%.2f%n",
            path,minX,minY,minZ,extent.x,extent.y,extent.z,cells.size(),names.size(),volume,bytes,Files.size(path),chunkVisits,chunks.size(),sectionVisits,sections.size(),ms);
    }
    void directory(Path dir) throws IOException {
        long start=System.nanoTime(), regions=0, fileBytes=0;
        List<Path> paths;
        try (var files=Files.list(dir)) {
            paths=files.filter(p -> p.getFileName().toString().endsWith(".litematic")).sorted().toList();
        }
        require(!paths.isEmpty(),"No slices in " + dir);
        for (Path file:paths) {
            var part=new VerifySparse();
            try { part.load(file,this); }
            catch (IOException | RuntimeException e) { throw new IOException("Invalid slice " + file,e); }
            regions+=part.names.size();
            fileBytes+=Files.size(file);
        }
        System.out.printf(Locale.ROOT,
            "SUM files=%d min=%d,%d,%d size=%dx%dx%d blocks=%d regions=%d volume=%d blockStatesBytes=%d fileBytes=%d chunkVisits=%d uniqueChunks=%d sectionVisits=%d uniqueSections=%d offlineReadAndVerifyMs=%.2f%n",
            paths.size(),minX,minY,minZ,maxX-minX,maxY-minY,maxZ-minZ,cells.size(),regions,volume,bytes,fileBytes,chunkVisits,chunks.size(),sectionVisits,sections.size(),(System.nanoTime()-start)*1e-6);
    }
    public static void main(String[] args) throws IOException {
        SharedConstants.tryDetectVersion();
        require(SharedConstants.getCurrentVersion().id().equals("26.1.2"),"Requires Java Edition 26.1.2");
        Bootstrap.bootStrap();
        var src=new VerifySparse(); src.load(Path.of(args[0]),null);
        for (int n=1; n<args.length; n++) {
            Path candidate=Path.of(args[n]);
            var out=new VerifySparse();
            if (Files.isDirectory(candidate)) out.directory(candidate);
            else {
                out.load(candidate,null);
                require(src.maxX==out.maxX && src.maxY==out.maxY && src.maxZ==out.maxZ,"Changed bounds");
            }
            require(src.cells.size()==out.cells.size(),"Changed block count");
            for (var e:src.cells.long2ObjectEntrySet()) {
                if (out.cells.get(e.getLongKey()) != e.getValue())
                    throw new IllegalStateException("Changed block/state at " + BlockPos.of(e.getLongKey()));
            }
            System.out.println("PASS identical global non-air positions and block states. No duplicates or missing blocks.");
        }
    }
}
