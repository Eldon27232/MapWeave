#version 330

uniform sampler2D Sampler0;
flat out ivec4 region;
flat out ivec4 config;

ivec4 header(int x, int y) {
    return ivec4(texelFetch(Sampler0, ivec2(x,y), 0) * 255.0 + 0.5);
}

void main() {
    // Draw only dirty slots. The starting vertex encodes the target level.
    int item = gl_VertexID / 6;
    int level = item / 32;
    int row = 6 + (item % 32) * 197;
    ivec4 slot = header(0,row);
    ivec4 grid = header(1,row);
    config = header(2,row);
    int pitch = header(3,row).w;
    ivec4 rect = header(4,row) >> level;
    ivec2 origin = (slot.xz * 256 + slot.yw) * (pitch >> level);
    ivec2 extent = (grid.xz * 256 + grid.yw) * (pitch >> level)
                 + ivec2(192 - pitch, 192 - pitch + 64) / (1 << level);
    region = ivec4(origin,row + 1,level);
    int i = gl_VertexID % 6;
    ivec2 corner = ivec2(i == 1 || i == 2 || i == 4, i == 2 || i == 4 || i == 5);
    vec2 uv = vec2(origin + rect.xy + corner * (rect.zw - rect.xy)) / vec2(extent);
    gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}
