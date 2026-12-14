package mwview.client;

import com.mojang.brigadier.arguments.IntegerArgumentType;
import com.mojang.brigadier.arguments.StringArgumentType;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.util.*;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.regex.Pattern;
import mwview.ArtKey;
import mwview.Palette;
import mwview.sampling.MapProof;
import mwview.sampling.TileSampler;
import net.fabricmc.fabric.api.client.command.v2.FabricClientCommandSource;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.client.Minecraft;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.chat.Component;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.saveddata.maps.MapId;

import static net.fabricmc.fabric.api.client.command.v2.ClientCommands.argument;
import static net.fabricmc.fabric.api.client.command.v2.ClientCommands.literal;

/** All checks are explicit, read-only client commands. No template or
 * command contents are sent to the server. Nothing runs once per tick. */
final class ProofCommands {
    private ProofCommands() {}
    private static final Pattern FILE = Pattern.compile("[\\p{L}\\p{N}_-]{1,64}");
    private static final Pattern DEVICE = Pattern.compile("(?i)CON|PRN|NUL|AUX|(?:LPT|COM)[0-9¹²³]");
    private static final AtomicBoolean busy = new AtomicBoolean();
    private static final Path TEMPLATES = FabricLoader.getInstance().getConfigDir().resolve("mwview/templates");

    static void register(LiteralArgumentBuilder<FabricClientCommandSource> root) {
        for (String op : List.of("check","locate")) {
            root.then(literal(op).then(argument("art", StringArgumentType.greedyString()).executes(ctx ->
                    verify(ctx.getSource(), StringArgumentType.getString(ctx,"art").strip(), op.equals("locate")))));
        }
        root.then(literal("pixel")
                .then(argument("x",IntegerArgumentType.integer(0))
                .then(argument("z",IntegerArgumentType.integer(0))
                .then(argument("art",StringArgumentType.greedyString()).executes(ctx ->
                        pixel(ctx.getSource(),StringArgumentType.getString(ctx,"art").strip(),
                            IntegerArgumentType.getInteger(ctx,"x"),IntegerArgumentType.getInteger(ctx,"z")))))));
    }

    private static int say(FabricClientCommandSource source, String text) {
        source.sendFeedback(Component.literal("MWView · " + text));
        return 1;
    }

    private static String hex(int c) { return String.format(Locale.ROOT,"#%08X",c); }

    private static int pixel(FabricClientCommandSource source,String id,int x,int z) {
        var scene=WallRenderer.activeScene();
        if(scene==null || scene.hasChanges()) return say(source,"地图正在更新，请稍后重试。");
        var tiles=scene.proof(id);
        var scale=tiles.keySet().stream().mapToInt(ArtKey::n).distinct().toArray();
        if(scale.length!=1) return say(source,scale.length==0 ? "没有已同步的同名地图。" : "同一 ID 存在不同倍率，请为每幅画取不同的名称。");
        int n=scale[0];
        var probe=new TileSampler(Palette.argb()).probe(n,x,z,
                (col,row)->tiles.get(new ArtKey(id,n,row,col)));
        if(probe==null) return say(source,"该像素越界、空白或涉及尚未同步的分图。");
        var text=new StringBuilder("MW").append(n*n).append(" · 原画 (").append(x).append(", ").append(z)
                .append(") · ARGB → ").append(hex(probe.mixedARGB()));
        for(int i=0;i<probe.sourceARGB().length;i++)
            text.append(i%n==0 ? "\n" : "  ").append(hex(probe.sourceARGB()[i]));
        return say(source,text.toString());
    }

    private static int verify(FabricClientCommandSource source,String id,boolean locate) {
        if(!FILE.matcher(id).matches() || DEVICE.matcher(id).matches())
            return say(source,"模板 ID 仅限 1–64 个字母、数字、汉字、下划线或短横线。");
        var client=Minecraft.getInstance();
        var level=client.level;
        var player=client.player;
        if(level==null || player==null) return say(source,"请先进入世界。");
        Scene scene=WallRenderer.activeScene();
        if(!locate && (scene==null || scene.hasChanges())) return say(source,"地图正在更新，请稍后重试。");
        var stack=player.getMainHandItem();
        MapId mapID=stack.is(Items.FILLED_MAP) ? stack.get(DataComponents.MAP_ID) : null;
        var data=mapID==null ? null : level.getMapData(mapID);
        if(locate && (data==null || data.scale!=0))
            return say(source,"请用主手拿一张已同步的 0 级地图。");
        if(!busy.compareAndSet(false,true)) return say(source,"上一张模板还在读取中。");
        byte[] pixels=locate ? data.colors.clone() : null;
        Map<ArtKey,byte[]> snapshot=locate ? Map.of() : scene.proof(id);
        Path file=TEMPLATES.resolve(id+".mwtemplate");
        CompletableFuture.supplyAsync(()->{
            if(!Files.isRegularFile(file,LinkOption.NOFOLLOW_LINKS))
                return "请将模板复制为 config/mwview/templates/"+id+".mwtemplate 后重试。";
            try{
                var result=MapProof.read(file,(n,row,col)->locate? pixels : snapshot.get(new ArtKey(id,n,row,col)));
                if(locate) return result.locate(id);
                if(result.scale()==1) return "单格图不使用命名墙，主手持图后请用 /mwview locate。";
                return result.summary();
            }catch(IOException ex){
                return "无法读取模板，请检查版本、长度和访问权限。";
            }
        }).whenComplete((message,err)->client.execute(()->{
            busy.set(false);
            if(level!=client.level || player!=client.player) return;
            if(err!=null) {say(source,"模板核对失败。"); return;}
            if(locate) {
                var current=level.getMapData(mapID);
                if(current==null || !mapID.equals(player.getMainHandItem().get(DataComponents.MAP_ID))
                        || !Arrays.equals(pixels,current.colors)){
                    say(source,"手持地图已更换或更新，请重新定位。"); return;
                }
            } else if(scene!=WallRenderer.activeScene() || scene.hasChanges() || !scene.proof(id).equals(snapshot)) {
                say(source,"核对期间地图有更新，请重新核对。"); return;
            }
            say(source,message);
        }));
        return say(source,"正在本机核对 "+id+"…");
    }
}
