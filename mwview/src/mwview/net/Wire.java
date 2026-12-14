package mwview.net;

import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.fabricmc.fabric.api.networking.v1.PayloadTypeRegistry;
import net.minecraft.core.Direction;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.protocol.common.custom.CustomPacketPayload;
import net.minecraft.resources.Identifier;

/** Protocol versions are part of all three negotiated Fabric channel identifiers. */
final class Wire {
    static final int BATCH = 128;
    static final int NAME_LIMIT = 256;

    static void register() {
        PayloadTypeRegistry.clientboundPlay().register(Manifest.TYPE,
                CustomPacketPayload.codec(Manifest::write, Manifest::read));
        PayloadTypeRegistry.serverboundPlay().register(Request.TYPE,
                CustomPacketPayload.codec(Request::write, Request::read));
        PayloadTypeRegistry.clientboundPlay().register(Pixels.TYPE,
                CustomPacketPayload.codec(Pixels::write, Pixels::read));
    }

    record Entry(Frame frame, UUID hash) {}

    record Manifest(Identifier dimension, List<Entry> entries, int[] removed) implements CustomPacketPayload {
        static final Type<Manifest> TYPE = new Type<>(Identifier.parse("mwview:manifest_v1"));
        @Override public Type<Manifest> type() { return TYPE; }

        static Manifest read(FriendlyByteBuf buf) {
            var dimension = buf.readIdentifier();
            var removed = buf.readVarIntArray(BATCH);
            int count = buf.readVarInt();
            if (count < 0 || count > BATCH) throw new IllegalArgumentException("Manifest size");
            var entries = new ArrayList<Entry>(count);
            for (int i = 0; i < count; i++) {
                var frame = new Frame(buf.readVarInt(), buf.readBlockPos(),
                        Direction.from3DDataValue(buf.readUnsignedByte()), buf.readUnsignedByte(),
                        buf.readVarInt(), buf.readUtf(NAME_LIMIT), buf.readBoolean(), buf.readBoolean());
                entries.add(new Entry(frame, buf.readUUID()));
            }
            return new Manifest(dimension, entries, removed);
        }

        void write(FriendlyByteBuf buf) {
            buf.writeIdentifier(dimension);
            buf.writeVarIntArray(removed);
            buf.writeVarInt(entries.size());
            for (var entry : entries) {
                var frame = entry.frame();
                buf.writeVarInt(frame.entityId());
                buf.writeBlockPos(frame.pos());
                buf.writeByte(frame.facing().get3DDataValue());
                buf.writeByte(frame.rotation());
                buf.writeVarInt(frame.mapId());
                buf.writeUtf(frame.name(), NAME_LIMIT);
                buf.writeBoolean(frame.glow());
                buf.writeBoolean(frame.invisible());
                buf.writeUUID(entry.hash());
            }
        }
    }

    record Request(int entityId, UUID hash, UUID base) implements CustomPacketPayload {
        static final Type<Request> TYPE = new Type<>(Identifier.parse("mwview:request_v1"));
        @Override public Type<Request> type() { return TYPE; }
        static Request read(FriendlyByteBuf buf) {
            return new Request(buf.readVarInt(), buf.readUUID(), buf.readUUID());
        }
        void write(FriendlyByteBuf buf) {
            buf.writeVarInt(entityId);
            buf.writeUUID(hash);
            buf.writeUUID(base);
        }
    }

    record Pixels(UUID hash, UUID base, byte[] data) implements CustomPacketPayload {
        static final Type<Pixels> TYPE = new Type<>(Identifier.parse("mwview:pixels_v1"));
        @Override public Type<Pixels> type() { return TYPE; }
        static Pixels read(FriendlyByteBuf buf) {
            return new Pixels(buf.readUUID(), buf.readUUID(), buf.readByteArray(TileBytes.SIZE));
        }
        void write(FriendlyByteBuf buf) {
            buf.writeUUID(hash);
            buf.writeUUID(base);
            buf.writeByteArray(data);
        }
    }
}
