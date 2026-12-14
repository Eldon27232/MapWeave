package mwview.client;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.BitSet;
import java.util.Comparator;
import java.util.HashSet;
import java.util.HashMap;
import java.util.HexFormat;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.Map;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.regex.Pattern;
import java.util.zip.CRC32C;
import mwview.ArtKey;
import mwview.Mode;
import mwview.Palette;
import mwview.sampling.TileSampler;
import net.minecraft.client.Minecraft;
import net.minecraft.resources.Identifier;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/** Only the render thread touches slot ownership, snapshots, or GPU state.
 * A worker gets immutable map arrays and an invalidatable ticket. The in-flight
 * limit includes completed tiles waiting for the next upload budget. */
public final class TileCache implements AutoCloseable {
    private static final Logger LOG = LoggerFactory.getLogger("MWView");
    private static final int LIMIT = 64;
    // A resident LOD change never enters the upload path.
    private static final long UPLOAD_BUDGET_NS = 800_000;
    private static final int WORKERS = Math.clamp(Runtime.getRuntime().availableProcessors() / 3, 1, 4);
    private static final Disk DISK = new Disk();
    private final ThreadPoolExecutor executor = new ThreadPoolExecutor(WORKERS, WORKERS, 0L,
            TimeUnit.SECONDS, new ArrayBlockingQueue<>(LIMIT),
            Thread.ofPlatform().daemon().name("MWView tiles ", 0).factory());
    private static final long GPU_LIMIT = 320L << 20;
    private static final int MAX_CELLS = 1024;
    private final int[] palette = Palette.argb();
    private final TileSampler sampler = new TileSampler(palette);
    private final LinkedHashSet<Page> pages = new LinkedHashSet<>();
    private final BitSet ids = new BitSet();
    private final Map<ArtKey, Tile> tiles = new HashMap<>();
    private final LinkedHashSet<Tile> waiting = new LinkedHashSet<>();
    private final LinkedHashMap<Tile, Long> retry = new LinkedHashMap<>();
    private final ConcurrentLinkedQueue<Ready> ready = new ConcurrentLinkedQueue<>();
    private final ConcurrentLinkedQueue<ByteBuffer[]> staging = new ConcurrentLinkedQueue<>();
    private final ConcurrentLinkedQueue<byte[]> codeBuffers = new ConcurrentLinkedQueue<>();
    private final Ready[] batch = new Ready[MipBatch.LIMIT];
    private ByteBuffer crop;
    private MipBatch gpu;
    private boolean initialized;
    private volatile boolean closed;
    private boolean failed;
    private int pending;
    private long tick, uploads, hits, gpuBytes, batches;

    // Repeated installations of the same map share one snapshot and build.
    // A new installation only dirties its own slot.
    private static final class Tile {
        final ArtKey key;
        final LinkedHashSet<Cell> cells = new LinkedHashSet<>();
        final LinkedHashSet<Cell> dirty = new LinkedHashSet<>();
        Job job;
        Tile(ArtKey key) { this.key = key; }
    }

    private static final class Cell {
        final Page page;
        final int index;
        final Tile tile;
        boolean initialized;
        Cell(Page page, int index, Tile tile) {
            this.page = page;
            this.index = index;
            this.tile = tile;
        }
    }

    private static final class Job {
        final Tile tile;
        volatile boolean obsolete;
        Job(Tile tile) { this.tile = tile; }
    }
    private record Ready(Job job, ByteBuffer[] mips, byte[] codes, boolean hit) {}

    public static int maxSide() {
        int limit = Math.min(MipOptions.ATLAS_SIZE,Backend.maxTextureSize());
        return Math.clamp((limit - AtlasLayout.META_ROWS) / TileSampler.SIZE, 0, MAX_CELLS);
    }

    public static ArtKey[] addressOrder(ArtKey[] keys, int cols) {
        return AtlasLayout.order(keys, cols);
    }

    public Page allocate(int cols, int rows, ArtKey[] cells) {
        if (closed || cols <= 0 || rows <= 0 || (long) cols * rows > MAX_CELLS
                || cells == null || cells.length != cols * rows) return null;
        if (!initialized) {
            initialized = true;
            try {
                if (MipOptions.GPU && MipDevice.available()) {
                    gpu = new MipBatch(palette);
                    gpuBytes += gpu.bytes;
                }
            } catch (RuntimeException | LinkageError | AssertionError error) { cpuFallback(error); }
        }
        var layout = AtlasLayout.choose(cols, rows, cells);
        long bytes = layout.bytes(MipOptions.LEVELS);
        if (gpuBytes + bytes > GPU_LIMIT || Math.max(cols, rows) > maxSide()) return null;
        int number = ids.nextClearBit(0);
        Atlas texture;
        try {
            try {
                texture = new Atlas(number,layout,gpu != null);
            } catch (RuntimeException | LinkageError | AssertionError error) {
                if (gpu == null) throw error;
                cpuFallback(error);
                texture = new Atlas(number,layout,false);
            }
        } catch (RuntimeException | LinkageError | AssertionError error) {
            LOG.warn("Unable to allocate {} by {} map wall, using original frames", cols, rows, error);
            return null;
        }
        Page page = new Page(texture, number, bytes, cells.length);
        ids.set(number);
        pages.add(page);
        gpuBytes += bytes;
        for (int i = 0; i < cells.length; i++) page.update(i, cells[i]);
        return page;
    }

    public final class Page implements AutoCloseable {
        private final Atlas texture;
        private final int number;
        private final long bytes;
        private final Cell[] cells;
        private int count, missing, physicalCount;
        private int colOrigin, rowOrigin;
        private boolean disposed;

        private Page(Atlas texture, int number, long bytes, int size) {
            this.texture = texture;
            this.number = number;
            this.bytes = bytes;
            cells = new Cell[size];
        }

        public Identifier id() { return texture.id(); }

        public boolean accepts(ArtKey[] keys) {
            return texture.layout.equals(AtlasLayout.choose(texture.cols, texture.rows, keys));
        }

        private AtlasLayout.Region region(int i) {
            return texture.layout.region(i, cells);
        }

        public boolean ready() {
            return !disposed && count > 0 && missing == 0 && physicalCount > 0 && texture.ready(physicalCount);
        }

        /** New allocation only. Cells omitted from this copy still have their normal build
         * tickets, so stale, missing or reassigned pixels can never become visible. */
        public void migrate(Page previous, int dx, int dy) {
            if (disposed || previous.disposed || previous == this || previous.count == previous.missing) return;
            if (texture.layout.pitch() != previous.texture.layout.pitch()) return;
            int x = Math.max(0,dx), y = Math.max(0,dy);
            int w = Math.min(texture.cols,previous.texture.cols + dx) - x;
            int h = Math.min(texture.rows,previous.texture.rows + dy) - y;
            if (w <= 0 || h <= 0) return;
            texture.copy(previous.texture,x,y,x-dx,y-dy,w,h);
            for (int row = y; row < y+h; ++row) for (int col = x; col < x+w; ++col) {
                var cell = cells[row*texture.cols+col];
                if (cell == null) continue;
                var src = previous.cells[(row-dy)*previous.texture.cols + col-dx];
                var tile = cell.tile;
                if (src == null || src.tile != tile || !previous.resident(src.index)) continue;
                cell.initialized = true;
                missing--;
                tile.dirty.remove(cell);
                if (tile.dirty.isEmpty()) {
                    waiting.remove(tile);
                    retry.remove(tile);
                }
            }
        }

        // A shared slot may have borrowed part of its halo from an adjacent
        // upload. Do not migrate an uninitialised or stale part of that halo.
        private boolean resident(int i) {
            int w = texture.cols, x = i % w, y = i / w;
            int radius = texture.layout.shared() ? 1 : 0;
            for (int v = Math.max(0,y-radius); v <= Math.min(texture.rows-1,y+radius); v++)
                for (int u = Math.max(0,x-radius); u <= Math.min(w-1,x+radius); u++) {
                    var cell = cells[v*w+u];
                    if (cell != null && (!cell.initialized || cell.tile.dirty.contains(cell))) return false;
                }
            return true;
        }

        /** Replacing the identity must hide the old image. In-place map edits
         * use invalidate instead and keep the previous pixels until committed. */
        public void update(int index, ArtKey key) {
            if (disposed) return;
            Cell old = cells[index];
            if (old == null ? key == null : old.tile.key.equals(key)) return;
            if (old != null) {
                if (key == null && texture.layout.shared() && (!old.initialized || old.tile.dirty.contains(old)))
                    restoreHalo(index);
                detach(old);
                cells[index] = null;
                count--;
                if (!old.initialized) missing--;
            }
            if (key == null) return;
            if (texture.layout.shared()) {
                colOrigin = key.col() - index % texture.cols;
                rowOrigin = key.row() - index / texture.cols;
            }
            Tile tile = tiles.computeIfAbsent(key, Tile::new);
            Cell cell = cells[index] = new Cell(this, index, tile);
            count++;
            missing++;
            tile.cells.add(cell);
            tile.dirty.add(cell);
            schedule(tile);
        }

        // A still-pending neighbour can disappear while its map remains
        // available in another installation. Fill its newly exposed gutter.
        private void restoreHalo(int i) {
            int w = texture.cols, x = i % w, y = i / w;
            for (int v = Math.max(0,y-1); v <= Math.min(texture.rows-1,y+1); v++)
                for (int u = Math.max(0,x-1); u <= Math.min(w-1,x+1); u++) {
                    var near = cells[v*w+u];
                    if (near == null || !near.initialized || near.index == i) continue;
                    near.initialized = false;
                    missing++;
                    near.tile.dirty.add(near);
                    schedule(near.tile);
                }
        }

        // Physical metadata is independent of logical slot ownership. A
        // repeated logical map may light and rotate several different frames.
        public void occupancy(BitSet occupied) {
            physicalCount = occupied.cardinality();
            for (int i = occupied.nextClearBit(0); i < cells.length; i = occupied.nextClearBit(i+1)) {
                texture.clear(i);
            }
        }

        public void metadata(int index, ArtKey key, int packedLight, int rotation) {
            if (disposed) return;
            int slot = texture.layout.shared()
                    ? (key.row()-rowOrigin) * texture.cols + key.col()-colOrigin : index;
            if (slot < 0 || slot >= cells.length || cells[slot] == null || !cells[slot].tile.key.equals(key))
                throw new IllegalStateException("Bad map address");
            texture.metadata(index, slot, packedLight, rotation);
        }

        public void flush() {
            if (disposed) return;
            try {
                texture.flush();
            } catch (RuntimeException | LinkageError error) {
                fail(error);
            }
        }

        @Override public void close() {
            if (disposed) return;
            disposed = true;
            for (Cell cell : cells) if (cell != null) detach(cell);
            pages.remove(this);
            ids.clear(number);
            gpuBytes -= bytes;
            if (gpu != null) gpu.release(texture);
            texture.close();
        }
    }

    private void detach(Cell cell) {
        Tile tile = cell.tile;
        tile.cells.remove(cell);
        tile.dirty.remove(cell);
        if (!tile.cells.isEmpty()) return;
        if (tile.job != null) tile.job.obsolete = true;
        waiting.remove(tile);
        retry.remove(tile);
        tiles.remove(tile.key);
    }

    public void invalidate(ArtKey key, boolean available) {
        Tile tile = tiles.get(key);
        if (tile == null) return;
        if (tile.job != null) tile.job.obsolete = true;
        tile.dirty.addAll(tile.cells);
        if (!available) for (Cell cell : tile.cells) {
            if (cell.initialized) {
                cell.initialized = false;
                cell.page.missing++;
            }
        }
        schedule(tile);
    }

    private void schedule(Tile tile) {
        retry.remove(tile);
        if (tile.job == null) waiting.add(tile);
    }

    private void dispatch() {
        int attempts = LIMIT - pending;
        while (attempts-- > 0 && !waiting.isEmpty()) {
            Tile tile = waiting.removeFirst();
            byte[][] maps = WallRenderer.snapshot(tile.key);
            if (maps == null || maps[4] == null) {
                retry.putLast(tile, tick + 20);
                continue;
            }
            Mode mode = WallRenderer.mode();
            Job job = tile.job = new Job(tile);
            pending++;
            boolean packed = gpu != null && tile.key.n() <= 3;
            executor.execute(() -> build(job,maps,mode,packed));
        }
    }

    private void build(Job job, byte[][] maps, Mode mode, boolean packed) {
        ArtKey key = job.tile.key;
        boolean hit = false;
        int[][] mips = null;
        ByteBuffer[] pixels = null;
        byte[] codes = null;
        String hash = null;
        try {
            if (job.obsolete || closed) return;
            TileSampler.TileSource source = (x,y) -> {
                int dx = x - key.col(), dy = y - key.row();
                return Math.abs(dx) <= 1 && Math.abs(dy) <= 1 ? maps[4 + 3*dy + dx] : null;
            };
            if (packed) {
                // Only gather codes. No full mip hash, disk IO or CPU reconstruction here.
                var buffer = codeBuffers.poll();
                if (buffer == null) buffer = new byte[MipBatch.BYTES];
                TileSampler.gatherCodes(key.col(),key.row(),source,buffer);
                codes = buffer;
                return;
            }
            hash = digest(key, maps, mode);
            mips = DISK.read(hash);
            hit = mips != null;
            if (!hit && !job.obsolete && !closed) {
                mips = sampler.build(key.n(),key.col(),key.row(),mode,source);
            }
            if (!job.obsolete && !closed) pixels = stage(mips);
        } catch (RuntimeException e) {
            LOG.warn("Could not rebuild map tile {}", key, e);
        } finally {
            if (!closed) ready.offer(new Ready(job,pixels,codes,hit));
        }
        // A slow disk must not gate visibility of an already computed tile.
        if (pixels != null && !hit && !job.obsolete && !closed) DISK.write(hash, mips);
    }

    private ByteBuffer[] stage(int[][] mips) {
        ByteBuffer[] buffers = staging.poll();
        if (buffers == null) buffers = new ByteBuffer[MipOptions.LEVELS];
        for (int i = 0; i < MipOptions.LEVELS; i++) {
            ByteBuffer dest = buffers[i];
            if (dest == null) buffers[i] = dest = ByteBuffer.allocateDirect(mips[i].length * 4);
            dest.clear();
            // Big-endian AARRGGBB -> RGBA bytes. Only the final GPU copy needs the render thread.
            for (int argb : mips[i]) dest.putInt(Integer.rotateLeft(argb, 8));
            dest.flip();
        }
        return buffers;
    }

    private String digest(ArtKey key, byte[][] maps, Mode mode) {
        // Absolute positions only matter through the N×N phase. The hash
        // includes missing-neighbour markers and all cross-boundary colours.
        try {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            // Shared-corner clamping differs from the old center-relative rule.
            md.update((byte)2);
            var signature = ByteBuffer.allocate((palette.length + 4) * 4);
            signature.putInt(mode.ordinal()).putInt(key.n())
                    .putInt(Math.floorMod((long) key.col() * TileSampler.MAP, key.n()))
                    .putInt(Math.floorMod((long) key.row() * TileSampler.MAP, key.n()));
            signature.asIntBuffer().put(palette);
            md.update(signature.array());
            int band = Math.min(128, TileSampler.GUTTER + key.n() - 1);
            for (int i = 0; i < maps.length; i++) {
                byte[] data = maps[i];
                md.update((byte) (data == null ? 0 : 1));
                if (data == null) continue;
                // Only the inward strips and corners of adjacent maps can contribute.
                int dx = i % 3 - 1, dy = i / 3 - 1;
                int y0 = dy < 0 ? 128 - band : 0, y1 = dy > 0 ? band : 128;
                if (dx == 0) md.update(data, y0 * 128, (y1 - y0) * 128);
                else for (int y = y0; y < y1; y++)
                    md.update(data, y * 128 + (dx < 0 ? 128 - band : 0), band);
            }
            return HexFormat.of().formatHex(md.digest());
        } catch (NoSuchAlgorithmException impossible) {
            throw new IllegalStateException(impossible);
        }
    }

    public void tick() {
        if (closed) return;
        tick++;
        while (!retry.isEmpty() && retry.firstEntry().getValue() <= tick)
            waiting.add(retry.pollFirstEntry().getKey());
        dispatch();
    }

    private void commit(Cell cell) {
        cell.tile.dirty.remove(cell);
        if (!cell.initialized) {
            cell.initialized = true;
            cell.page.missing--;
        }
        uploads++;
    }

    private void finish(Ready item) {
        var job = item.job;
        var tile = job.tile;
        pending--;
        tile.job = null;
        if (item.mips != null) staging.offer(item.mips);
        if (item.codes != null) codeBuffers.offer(item.codes);
        if (item.hit && !job.obsolete) hits++;
        if (!tile.dirty.isEmpty()) {
            if (job.obsolete || item.codes != null) schedule(tile);
            else retry.putLast(tile,tick+20);
        }
    }

    private void cpuFallback(Throwable error) {
        LOG.warn("Wall mip generation unavailable on this device, reverting to CPU mip chains",error);
        if (gpu == null) return;
        var old = gpu;
        gpu = null;
        gpuBytes -= old.bytes;
        old.close();
    }

    private void generate(Page page) {
        int count = 0;
        while (count < gpu.capacity) {
            var item = ready.peek();
            if (item == null || item.codes == null || item.job.obsolete) break;
            var tile = item.job.tile;
            if (tile.dirty.isEmpty() || tile.dirty.getFirst().page != page) break;
            batch[count] = ready.remove();
            int slot = tile.dirty.getFirst().index;
            gpu.put(count++,page.texture,slot,page.region(slot),tile.key,item.codes);
        }
        try {
            gpu.generate(page.texture,count);
            batches++;
        } catch (RuntimeException | LinkageError | AssertionError error) {
            // An aborted batch may already have written a subset of the mip views.
            // Keep the affected page off the wall path until all levels are replaced.
            cpuFallback(error);
        }
        for (int i=0; i<count; ++i) {
            var item = batch[i];
            batch[i] = null;
            var tile = item.job.tile;
            var cell = tile.dirty.getFirst();
            if (gpu != null) commit(cell);
            else if (cell.initialized) {
                cell.initialized = false;
                page.missing++;
            }
            if (gpu != null && !tile.dirty.isEmpty()) ready.offer(item);
            else finish(item);
        }
    }

    public void uploadReady() {
        if (closed || (ready.isEmpty() && waiting.isEmpty())) return;
        long start = System.nanoTime();
        do {
            Ready item = ready.peek();
            if (item == null) break;
            Job job = item.job;
            Tile tile = job.tile;
            if (!job.obsolete && !tile.dirty.isEmpty() && item.codes != null && gpu != null) {
                generate(tile.dirty.getFirst().page);
                continue;
            }
            if (!job.obsolete && item.mips != null && !tile.dirty.isEmpty()) {
                Cell cell = tile.dirty.getFirst();
                try {
                    if (crop == null) crop = ByteBuffer.allocateDirect(TileSampler.SIZE * TileSampler.SIZE * 4);
                    cell.page.texture.write(cell.page.region(cell.index), item.mips, crop);
                } catch (RuntimeException | LinkageError error) {
                    fail(error);
                    return;
                }
                commit(cell);
                // Keep the same staging buffers until every copy has been sent.
                if (!tile.dirty.isEmpty()) continue;
            }
            finish(ready.remove());
        } while (System.nanoTime() - start < UPLOAD_BUDGET_NS);
        dispatch();
    }

    private void fail(Throwable error) {
        failed = true;
        LOG.warn("Wall texture upload unavailable, using original frames", error);
        close();
    }

    public String stats() {
        int shared = 0;
        for (var page : pages) if (page.texture.layout.shared()) shared++;
        return "pages=" + pages.size() + " sharedPages=" + shared + " tiles=" + tiles.size() + " MiB=" + (gpuBytes >> 20)
                + " pending=" + pending + " queued=" + waiting.size() + " retry=" + retry.size()
                + " ready=" + ready.size() + " uploads=" + uploads + " diskHits=" + hits
                + " mips=" + (!initialized ? "idle" : gpu != null ? "GPU" : "CPU")
                + " levels=" + MipOptions.LEVELS + " gpuBatches=" + batches
                + (failed ? " vanilla" : closed ? " closed" : "");
    }

    @Override public void close() {
        if (closed) return;
        closed = true;
        // Queued work observes closed immediately. Let an in-progress file write
        // finish so changing dimensions cannot truncate the shared disk cache.
        executor.shutdown();
        while (!pages.isEmpty()) pages.getFirst().close();
        if (gpu != null) { gpu.close(); gpu = null; }
        pending = 0;
        ready.clear();
        staging.clear();
        crop = null;
        codeBuffers.clear();
        waiting.clear();
        retry.clear();
        tiles.clear();
    }

    /** Fixed-length, CRC-checked entries. Disk failures leave CPU sampling usable.
     * Only workers access the directory, which is bounded to 2048 chains (384 MiB). */
    private static final class Disk {
        static final int BYTES = bytes(0);
        private static final int LIMIT = 2048;
        private final Path root = Minecraft.getInstance().gameDirectory.toPath().resolve(".mwview/mips-v1");
        private final LinkedHashSet<String> lru = new LinkedHashSet<>();
        private final HashSet<String> writing = new HashSet<>();
        private static final Pattern FILE_NAME = Pattern.compile("[a-f0-9]{64}\\.mip");
        private boolean scanned, disabled;

        private static int bytes(int start) {
            int bytes = 0;
            for (int i = start; i < TileSampler.LEVELS; i++) {
                int w = TileSampler.SIZE >> i;
                bytes += w * w * 4;
            }
            return bytes;
        }

        private synchronized boolean lookup(String name) throws IOException {
            if (disabled) return false;
            if (!scanned) prepare();
            return lru.contains(name);
        }

        private void prepare() throws IOException {
            record Cached(String name, long modified) {}
            Files.createDirectories(root);
            var entries = new ArrayList<Cached>();
            // Capture timestamps once during directory traversal, never inside the sort.
            try (var paths = Files.find(root,1,(path,attrs) -> {
                String name = path.getFileName().toString();
                if (attrs.isRegularFile() && FILE_NAME.matcher(name).matches())
                    entries.add(new Cached(name,attrs.lastModifiedTime().toMillis()));
                return false;
            })) {
                paths.count();
            } catch (java.io.UncheckedIOException e) { throw e.getCause(); }
            entries.sort(Comparator.comparingLong(Cached::modified));
            for (var entry : entries) lru.add(entry.name());
            scanned = true;
        }

        int[][] read(String hash) {
            String name = hash + ".mip";
            try {
                if (!lookup(name)) return null;
                Path path = root.resolve(name);
                byte[] bytes = new byte[BYTES + 4];
                var raw = ByteBuffer.wrap(bytes);
                try (var input = Files.newByteChannel(path, StandardOpenOption.READ, LinkOption.NOFOLLOW_LINKS)) {
                    if (input.size() != bytes.length) return null;
                    while (raw.hasRemaining()) if (input.read(raw)<0) return null;
                }
                raw.flip();
                CRC32C check = new CRC32C();
                check.update(bytes, 0, BYTES);
                if (raw.getInt(BYTES) != (int) check.getValue()) return null;
                var words = raw.asIntBuffer();
                int[][] mips = new int[TileSampler.LEVELS][];
                for (int i = 0; i < mips.length; i++) {
                    int w = TileSampler.SIZE >> i;
                    words.get(mips[i] = new int[w * w]);
                }
                synchronized (this) { if (lru.contains(name)) lru.addLast(name); }
                return mips;
            } catch (NoSuchFileException removed) {
                synchronized (this) { lru.remove(name); }
            } catch (IOException e) {
                disable(e);
            }
            return null;
        }

        void write(String hash, int[][] mips) {
            String name = hash + ".mip";
            synchronized (this) {
                if (disabled || !writing.add(name)) return;
                lru.remove(name);
            }
            try {
                var raw = ByteBuffer.allocate(BYTES + 4);
                var words = raw.asIntBuffer();
                for (int[] mip : mips) words.put(mip);
                CRC32C check = new CRC32C();
                check.update(raw.array(), 0, BYTES);
                raw.putInt(BYTES, (int) check.getValue());
                Files.write(root.resolve(name), raw.array(), StandardOpenOption.WRITE,
                        StandardOpenOption.CREATE, StandardOpenOption.TRUNCATE_EXISTING, LinkOption.NOFOLLOW_LINKS);
                synchronized (this) {
                    lru.add(name);
                    while (lru.size()>LIMIT) Files.deleteIfExists(root.resolve(lru.removeFirst()));
                }
            } catch (IOException e) {
                disable(e);
            } finally {
                synchronized (this) { writing.remove(name); }
            }
        }

        private synchronized void disable(IOException e) {
            if (disabled) return;
            disabled = true;
            LOG.warn("MWView mip disk cache unavailable", e);
        }
    }
}
