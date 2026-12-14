package mwview.net;

import java.io.IOException;
import java.nio.file.*;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.LinkedHashSet;
import java.util.UUID;
import java.util.concurrent.*;
import java.util.function.Consumer;
import java.util.regex.Pattern;
import org.slf4j.LoggerFactory;

/** A disposable 64 MiB content cache. Only the single worker touches the filesystem. */
final class RawCache {
    private static final int LIMIT = 4096;
    private final Path root;
    private final ThreadPoolExecutor worker = new ThreadPoolExecutor(1, 1, 0, TimeUnit.SECONDS,
            new ArrayBlockingQueue<>(LIMIT), Thread.ofPlatform().name("MWView map cache").daemon().factory());
    private static final Pattern FILE_NAME = Pattern.compile("[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}\\.map");
    private final LinkedHashSet<Path> fifo = new LinkedHashSet<>();
    private boolean ready, disabled;

    RawCache(Path root) { this.root = root; }

    private void prepare() throws IOException {
        record Entry(Path path, long time) {}
        Files.createDirectories(root);
        var entries = new ArrayList<Entry>();
        // Obtain each timestamp once from the traversal. Calling lastModified
        // from a sort comparator makes thousands of redundant OS queries.
        try (var paths = Files.find(root, 1, (p, attrs) -> {
            if (attrs.isRegularFile() && FILE_NAME.matcher(p.getFileName().toString()).matches())
                entries.add(new Entry(p, attrs.lastModifiedTime().toMillis()));
            return false;
        })) {
            paths.count();
        } catch (java.io.UncheckedIOException e) { throw e.getCause(); }
        entries.sort(Comparator.comparingLong(Entry::time));
        for (var entry : entries) fifo.add(entry.path());
        ready = true;
    }

    void read(UUID hash, Consumer<byte[]> result) {
        try {
            worker.execute(() -> {
                byte[] bytes = null;
                if (!disabled) {
                    var file = root.resolve(hash + ".map");
                    try {
                        if (Files.isRegularFile(file, LinkOption.NOFOLLOW_LINKS) && Files.size(file) == TileBytes.SIZE) {
                            var raw = Files.readAllBytes(file);
                            if (raw.length == TileBytes.SIZE && hash.equals(TileBytes.hash(raw))) bytes = raw;
                        }
                    } catch (IOException e) { disable(e); }
                }
                result.accept(bytes);
            });
        } catch (RejectedExecutionException busy) { result.accept(null); }
    }

    void store(UUID hash, byte[] bytes) {
        try {
            worker.execute(() -> {
                if (disabled) return;
                try {
                    if (!ready) prepare();
                    var file = root.resolve(hash + ".map");
                    fifo.remove(file);
                    while (fifo.size() >= LIMIT) Files.deleteIfExists(fifo.removeFirst());
                    Files.write(file, bytes, StandardOpenOption.WRITE, StandardOpenOption.CREATE,
                            StandardOpenOption.TRUNCATE_EXISTING, LinkOption.NOFOLLOW_LINKS);
                    fifo.addLast(file);
                } catch (IOException e) { disable(e); }
            });
        } catch (RejectedExecutionException busy) {
            // The immutable tile stays in memory. Never stall client networking on disk I/O.
        }
    }

    private void disable(IOException error) {
        disabled = true;
        LoggerFactory.getLogger("MWView").warn("Map cache unavailable; using memory only", error);
    }
}
