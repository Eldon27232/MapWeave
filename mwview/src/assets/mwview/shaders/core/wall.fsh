#version 330

#moj_import <minecraft:fog.glsl>
#moj_import <minecraft:dynamictransforms.glsl>
#moj_import <minecraft:sample_lightmap.glsl>

uniform sampler2D Sampler0;
uniform sampler2D Sampler2;
in vec3 wallPosition;
in vec4 vertexColor;
in vec2 texCoord0;
out vec4 fragColor;

const int MAX_AF = 16;
const int MAP_SIZE = MW_SIZE - 2 * MW_GUTTER;

#if MW_AUTO

// Atlas data is straight-alpha sRGB. Filter and interpolate in premultiplied linear light.
vec4 readLinear(ivec2 at, int level) {
    vec4 c = texelFetch(Sampler0, at, level);
    vec3 rgb = mix(pow((c.rgb + 0.055) / 1.055, vec3(2.4)), c.rgb / 12.92,
                   lessThanEqual(c.rgb, vec3(0.04045)));
    return vec4(rgb * c.a, c.a);
}

vec4 displayColor(vec4 c) {
    vec3 rgb = c.rgb / max(c.a, 1e-7);
    return vec4(mix(1.055 * pow(max(rgb, vec3(0.0)), vec3(1.0/2.4)) - 0.055, 12.92 * rgb,
                    lessThanEqual(rgb, vec3(0.0031308))), c.a);
}

// For a footprint at most two source texels wide, the projected box intersects
// at most three cells on either axis. Keep the point sample until coverage matters.
vec4 original(vec2 p, vec2 width, float major) {
    ivec2 cell = ivec2(floor(p));
    vec4 center = readLinear(cell, 0);
    vec2 w = max(width, vec2(1e-5));
    vec2 left = max(0.5 - fract(p) / w, vec2(0.0));
    vec2 right = max(0.5 - (1.0 - fract(p)) / w, vec2(0.0));
    vec2 mid = 1.0 - left - right;
    vec4 area = center * (mid.x * mid.y);
    for (int j = -1; j <= 1; ++j) {
        float y = j < 0 ? left.y : (j > 0 ? right.y : mid.y);
        if (y == 0.0) continue;
        if (left.x > 0.0) area += readLinear(cell + ivec2(-1,j),0) * (left.x*y);
        if (j != 0) area += readLinear(cell + ivec2(0,j),0) * (mid.x*y);
        if (right.x > 0.0) area += readLinear(cell + ivec2(1,j),0) * (right.x*y);
    }
    return mix(center, area, smoothstep(0.5, 1.0, major));
}

// At L1 and beyond TileSampler has already resolved complete, globally aligned
// N x N groups (including MW9 groups spanning up to four different maps).
vec4 filtered(vec2 p, int level, vec2 width, ivec2 lo, ivec2 hi) {
    vec2 st = p - 0.5;
    ivec2 base = ivec2(floor(st));
    ivec2 i = clamp(base,lo,hi);
    ivec2 j = clamp(base+1,lo,hi);
    vec2 f = clamp((fract(st)-0.5)/width + 0.5, 0.0, 1.0);
    vec4 a = mix(readLinear(i,level),readLinear(ivec2(j.x,i.y),level),f.x);
    vec4 b = mix(readLinear(ivec2(i.x,j.y),level),readLinear(j,level),f.x);
    return mix(a,b,f.y);
}

vec4 sampleLevel(vec2 p, ivec2 origin, int level, vec2 footprint, vec2 axis, float span, float pairs) {
    int scale = 1 << level;
    ivec2 lo = origin / scale;
    ivec2 hi = lo + (MW_SIZE / scale - 1);
    vec2 st = p / float(scale);
    // Reduce the interpolation band when a reconstructed cell is still magnified.
    vec2 width = level == 1 ? clamp(footprint*0.5, vec2(1e-4), vec2(1.0)) : vec2(1.0);
    float guard = float(MW_GUTTER) - 0.5*float(scale);
    if (span <= 0.0 || guard <= 0.0) return filtered(st, level, width, lo, hi);
    // Integrate symmetric intervals. A new outer pair starts at zero weight,
    // so a changing view angle never redistributes all taps at once.
    float spacing = min(0.5*span/pairs, guard/(pairs-0.5));
    vec4 sum = vec4(0.0);
    for (int i=0; i<MAX_AF/2; ++i) {
        float weight = min(pairs-float(i),1.0);
        if (weight <= 0.0) break;
        float offset = min((float(i)+0.5*weight)*spacing,guard);
        vec2 d = axis * (offset / float(scale));
        sum += weight * (filtered(st-d,level,width,lo,hi) + filtered(st+d,level,width,lo,hi));
    }
    return sum / (2.0*pairs);
}

vec4 sampleWall(vec2 p, ivec2 origin, vec2 dx, vec2 dy) {
    vec2 diag = dx*dx + dy*dy;
    float off = dx.x*dx.y + dy.x*dy.y;
    float delta = length(vec2(diag.x-diag.y, 2.0*off));
    float major2 = 0.5 * (diag.x + diag.y + delta);
    float major = sqrt(major2);
    if (major <= 0.5) return texelFetch(Sampler0, ivec2(p), 0);
    // Singular values of the screen-to-map Jacobian. Area alone would miss
    // compression along a single axis when looking along the wall.
    float minor = abs(dx.x*dy.y - dx.y*dy.x) / max(major,1e-6);
    float base = max(2.0,max(minor,major/float(MAX_AF)));
    float pairs = clamp(0.5*major/base,2.0,float(MAX_AF/2));
    float lod = clamp(log2(base),1.0,float(MW_LAST));
    int lower = int(floor(lod));
    vec2 axis = diag.x >= diag.y ? vec2(major2-diag.y,off) : vec2(off,major2-diag.x);
    axis /= max(length(axis),1e-8);
    float span = sqrt(max(major2 - base*base, 0.0)) * smoothstep(1.01,1.15,major/base);
    vec2 footprint = sqrt(diag);
    vec4 mixed = sampleLevel(p,origin,lower,footprint,axis,span,pairs);
    if (lower < MW_LAST && fract(lod) > 0.0)
        mixed = mix(mixed,sampleLevel(p,origin,lower+1,footprint,axis,span,pairs),fract(lod));
    if (major < 2.0) {
        float blend = smoothstep(-1.0,1.0,log2(major));
        mixed = mix(original(p,footprint,major),mixed,blend);
    }
    return displayColor(mixed);
}
#endif

// Inverse of the frame's clockwise rotation, applied about the map center
// for positions and about the origin for the screen-space Jacobian.
vec2 unrotate(vec2 v, int turns) {
    if (turns == 1) return vec2(v.y, -v.x);
    if (turns == 2) return -v;
    if (turns == 3) return vec2(-v.y, v.x);
    return v;
}

void main() {
    ivec2 extent = textureSize(Sampler0, 0);
    // Integer division drops the 64 extra metadata rows. Differentiate the
    // continuous wall coordinates before tile selection, rotation or discard.
    const int border = MW_SIZE - MW_PITCH;
    ivec2 grid = (extent - ivec2(border)) / MW_PITCH;
    vec2 wall = texCoord0 * vec2(grid * MAP_SIZE);
    vec2 dx = dFdx(wall), dy = dFdy(wall);
    ivec2 tile = clamp(ivec2(floor(wall / float(MAP_SIZE))), ivec2(0), grid - 1);
    int index = 2 * (tile.y * grid.x + tile.x);
    ivec2 address = ivec2(index % extent.x, grid.y * MW_PITCH + border + index / extent.x);
    // Width is even; the two metadata texels always share one row.
    ivec4 light = ivec4(texelFetch(Sampler0, address, 0) * 255.0 + 0.5);
    ivec4 state = ivec4(texelFetch(Sampler0, address + ivec2(1,0), 0) * 255.0 + 0.5);
    ivec2 uv2 = ivec2(light.r | (light.g << 8), light.b | (light.a << 8));
    vec4 illumination = sample_lightmap(Sampler2, uv2);
    if (state.y != 255) discard;

    vec2 center = vec2(0.5 * float(MAP_SIZE));
    vec2 local = wall - vec2(tile * MAP_SIZE);
    int rotation = state.x & 3;
    ivec2 slot = state.zw + 256 * ivec2((state.x >> 2) & 3, (state.x >> 4) & 3);
    ivec2 origin = slot * MW_PITCH;
    vec2 p = vec2(origin + MW_GUTTER) + center + unrotate(local - center, rotation);
    dx = unrotate(dx, rotation);
    dy = unrotate(dy, rotation);
#if MW_AUTO
    vec4 texel = sampleWall(p, origin, dx, dy);
#else
    vec2 texelSize = 1.0 / vec2(extent);
    vec4 texel = textureGrad(Sampler0, p * texelSize, dx * texelSize, dy * texelSize);
#endif
    vec4 color = texel * vertexColor * illumination * ColorModulator;
    if (color.a < 0.1) discard;
    fragColor = apply_fog(color, fog_spherical_distance(wallPosition), fog_cylindrical_distance(wallPosition),
                          FogEnvironmentalStart, FogEnvironmentalEnd, FogRenderDistanceStart,
                          FogRenderDistanceEnd, FogColor);
}
