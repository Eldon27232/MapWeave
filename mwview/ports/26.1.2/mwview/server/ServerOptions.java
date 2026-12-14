package mwview.server;

import java.nio.file.Files;
import java.nio.file.StandardOpenOption;
import java.util.Properties;
import net.fabricmc.loader.api.FabricLoader;
import org.slf4j.LoggerFactory;

/** No game types here. The plugin reads settings before Minecraft loads the target classes. */
final class ServerOptions {
    static final org.slf4j.Logger LOG = LoggerFactory.getLogger("MWView/Server");
    static boolean tick, support, tracking, sync, markers, events, positions;
    private static boolean failed;
    private static final String DEFAULTS = """
            # MWView 26.1.2 - server-side only. Restart after editing.
            # Reuse unchanged frame metadata during MW-only verification
            tick=true
            # Cache immutable support geometry, never the survival result
            support=true
            # Empty passenger traversal in the entity tracker
            tracking=true
            # Stable MWView subscriptions and vanilla frame marker keys
            sync=true
            """;

    private static boolean read(Properties properties, String key) {
        var value = properties.getProperty(key,"true").trim();
        if (value.equalsIgnoreCase("true")) return true;
        if (!value.equalsIgnoreCase("false")) LOG.warn("Invalid {} setting, disabling this feature",key);
        return false;
    }

    static void load() {
        try {
            var loader = FabricLoader.getInstance();
            var file = loader.getConfigDir().resolve("mwview-server.properties");
            var properties = new Properties();
            if (Files.exists(file)) try (var reader = Files.newBufferedReader(file)) { properties.load(reader); }
            tick = read(properties,"tick");
            support = read(properties,"support");
            tracking = read(properties,"tracking");
            sync = markers = read(properties,"sync");
            if (loader.isModLoaded("lithium")) {
                tracking = markers = false;
                LOG.info("Lithium present, leaving passenger traversal and framed map updates to Lithium");
            }
        } catch (Exception | LinkageError ex) { stop(ex); }
    }

    static boolean enabled() { return !failed && (tick || tracking || support || sync); }

    static boolean start() {
        try {
            var path = FabricLoader.getInstance().getConfigDir().resolve("mwview-server.properties");
            if (Files.notExists(path)) Files.writeString(path,DEFAULTS,StandardOpenOption.CREATE_NEW);
        } catch (Exception ex) { LOG.warn("Cannot create server defaults",ex); }
        if (!enabled()) { LOG.info("Server optimizations disabled"); return false; }
        if (!events || !positions) {
            LOG.warn("Missing frame hooks (data={}, position={}), keeping original server paths",events,positions);
            return false;
        }
        if (tracking && !ServerPlugin.passengerQueriesUnmodified()) tracking = false;
        LOG.info("[MWView] Connected groups enabled. tick={} support={} tracking={} sync={} markerKeys={}",
                tick,support,tracking,sync,markers);
        return true;
    }

    static void stop(Throwable cause) {
        failed = true;
        tick = support = tracking = sync = markers = false;
        LOG.warn("Disabling optional frame optimizations, retaining original logic",cause);
    }
}
