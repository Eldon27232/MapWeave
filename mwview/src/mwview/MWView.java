package mwview;

import mwview.net.WallServer;
import net.fabricmc.api.ModInitializer;

public final class MWView implements ModInitializer {
    @Override public void onInitialize() {
        WallServer.init();
    }
}
