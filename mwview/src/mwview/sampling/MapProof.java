package mwview.sampling;

import java.io.BufferedInputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;

/**
 * Streaming, read-only comparison of an MWTemplate v1 with one held
 * map or immutable, named wall pixels. No NBT, world writes or packet
 * requests. Unknown & transparent samples never certify an exact match.
 */
public final class MapProof {
    private MapProof() {}
    private static final int SIDE = 128, SIZE = SIDE * SIDE, HEADER = 76, TILE = 16 + SIZE + SIZE/8;
    private static final long LIMIT = 512L << 20;

    @FunctionalInterface public interface Lookup {
        byte[] read(int scale, int row, int col); // zero-based
    }

    public record Mismatch(int row, int col, int x, int z, int expected, int actual) {}

    public record Result(int scale, int tiles, int ignored, int exact, int different, int unknown,
                         long comparedPixels, long mismatches, int matchRow, int matchCol, Mismatch first) {
        public String locate(String id) {
            if (exact > 1) return "有效区同时吻合 " + exact + " 张分图，无法唯一定位。";
            // A short edge tile can match completely while a second,
            // equally plausible full-size tile is still being explored.
            if (unknown > 0) return "还有 " + unknown + " 张候选分图无法排除，请走遍手持地图后重试。";
            if (exact == 0) return "未找到完全吻合的分图。确认地图为 0 级，走遍画面后再试。";
            String loc = matchRow + "-" + matchCol;
            String suffix = scale == 1 ? "（单格图不需要 MWView）" :
                    " · 建议命名 MW" + scale*scale + ":" + id + ":" + loc;
            return "第 " + matchRow + " 行，第 " + matchCol + " 列" + suffix;
        }
        public String summary() {
            String text = "按图名核对 " + tiles + " 张：一致 " + exact + "，有差异 " + different
                    + "，未确认 " + unknown + "，空掩码 " + ignored + "。核对 " + comparedPixels
                    + " 格，差异 " + mismatches + " 格。";
            if (first != null) text += "\n首处差异 " + first.row + "-" + first.col + " · 投影 X="
                    + first.x + " Z=" + first.z + " · 模板色号 " + first.expected + " / 实际 " + first.actual;
            return text;
        }
    }

    public static Result read(Path file, Lookup lookup) throws IOException {
        try (var in = new BufferedInputStream(Files.newInputStream(file))) {
            return scan(in, Files.size(file), lookup);
        }
    }

    static Result scan(InputStream in, long length, Lookup lookup) throws IOException {
        require(length >= HEADER && length <= LIMIT);
        byte[] bytes = in.readNBytes(HEADER);
        require(bytes.length == HEADER && Arrays.equals(bytes, 0, 8,
                new byte[]{'M','W','T','M','P','L',0,0}, 0, 8));
        var h = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN);
        require(h.getShort(8)==1 && h.getShort(10)==SIDE);
        int n=h.getShort(12), width=h.getInt(40), depth=h.getInt(44);
        int cols=h.getInt(48), rows=h.getInt(52), title=h.getInt(72);
        require(n>=1 && n<=3 && h.getShort(14)==n*n && width>0 && depth>0
                && (long) h.getInt(32)*n==width && (long) h.getInt(36)*n==depth);
        require(cols==Math.ceilDiv(width,SIDE) && rows==Math.ceilDiv(depth,SIDE));
        require(h.getInt(56)==0 && h.getInt(60)==0 && h.getInt(64)==1);
        require(title>=0 && title<=65536 && (long) cols*rows<=LIMIT/TILE
                && HEADER + title + (long) cols*rows*TILE==length);
        in.skipNBytes(title); // neither display nor open paths supplied by the file
        byte[] block = new byte[TILE];
        var tile = ByteBuffer.wrap(block).order(ByteOrder.LITTLE_ENDIAN);
        int bad=0, exact=0, ignored=0, unknown=0, matchRow=0, matchCol=0;
        long samples=0, errors=0;
        Mismatch first=null;
        for(int row=0; row<rows; row++) for(int col=0; col<cols; col++) {
            if(in.readNBytes(block,0,block.length)!=TILE) throw new EOFException();
            int x0=col*SIDE, z0=row*SIDE+1;
            require(tile.getInt(0)==row+1 && tile.getInt(4)==col+1
                    && tile.getInt(8)==x0 && tile.getInt(12)==z0);
            byte[] current=lookup.read(n,row,col);
            boolean missing=current==null || current.length!=SIZE;
            int valid=0, mismatched=0;
            for(int group=0; group<SIZE/8; group++) {
                int mask=block[16+SIZE+group]&255;
                while(mask!=0) {
                    int i=group*8+Integer.numberOfTrailingZeros(mask);
                    mask &= mask-1;
                    int x=x0+(i&127), z=z0+(i>>>7), expected=block[16+i]&255;
                    require(x<width && z<=depth && expected>=4 && expected<248 && (expected&3)!=3);
                    valid++;
                    if(current==null || current.length!=SIZE) continue;
                    int actual=current[i]&255;
                    if(actual<4 || actual>=248) {missing=true; continue;}
                    samples++;
                    if(actual!=expected) {
                        mismatched++;
                        if (first==null) first=new Mismatch(row+1,col+1,x,z,expected,actual);
                    }
                }
            }
            errors+=mismatched;
            if(valid==0) ignored++;
            else if(mismatched!=0) bad++;
            else if(missing) unknown++;
            else {exact++; matchRow=row+1; matchCol=col+1;}
        }
        require(in.read()==-1);
        return new Result(n,rows*cols,ignored,exact,bad,unknown,samples,errors,matchRow,matchCol,first);
    }
    private static void require(boolean valid) throws IOException {
        if (!valid) throw new IOException("模板格式、尺寸或有效色号无效");
    }
}
