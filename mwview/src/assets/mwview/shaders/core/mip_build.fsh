#version 330

uniform sampler2D Sampler0;
flat in ivec4 region;
flat in ivec4 config;
out vec4 fragColor;

// Input is immutable for the entire batch. Every mip is derived from the
// original codes, never from a quantized level or from an adjacent atlas slot.
vec4 palette(int index) {
    return texelFetch(Sampler0,ivec2(index % 49,index / 49),0);
}
vec4 codes(ivec2 p) {
    return texelFetch(Sampler0,ivec2(p.x >> 2,region.z + p.y),0);
}
vec4 rawColor(ivec2 p) {
    return palette(int(codes(p)[p.x & 3]*255.0+0.5));
}
vec4 linearColor(vec4 c) {
    vec3 rgb = mix(pow((c.rgb+0.055)/1.055,vec3(2.4)),c.rgb/12.92,
                   lessThanEqual(c.rgb,vec3(0.04045)));
    return vec4(rgb*c.a,c.a);
}
vec4 encode(vec3 rgb, float alpha) {
    vec3 srgb = mix(1.055*pow(max(rgb,vec3(0.0)),vec3(1.0/2.4))-0.055,12.92*rgb,
                    lessThanEqual(rgb,vec3(0.0031308)));
    return floor(clamp(vec4(srgb,alpha),0.0,1.0)*255.0+0.5)/255.0;
}

void main() {
    int scale = 1 << region.w;
    int n = config.z;
    ivec2 pos = (ivec2(gl_FragCoord.xy) - region.xy)*scale;
    // The packed raster starts two texels before the gutter.
    ivec2 lo = pos + 2;
    ivec2 hi = lo + scale;
    if (scale == 1 && config.w == 0) {
        fragColor = rawColor(lo);
        return;
    }

    vec4 total = vec4(0.0);
    if (n == 1 || (n == 2 && scale >= 2)) {
        // Every 2x2 MW4 group is entirely inside this footprint. Its total
        // premultiplied energy is invariant under reconstruction.
        for (int y = lo.y; y < hi.y; ++y) {
            vec4 line = vec4(0.0);
            for (int x = lo.x; x < hi.x; ) {
                ivec4 ids = ivec4(codes(ivec2(x,y))*255.0+0.5);
                int first = x & 3;
                int last = min(4,first+hi.x-x);
                for (int j=first; j<last; ++j) line += linearColor(palette(ids[j]));
                x += last-first;
            }
            total += line;
        }
    } else {
        // MW9 straddles both mip footprints and 128x128 map boundaries.
        // Resolve each intersecting global group once, then weight it by
        // the covered opaque samples, including partially transparent edges.
        ivec2 start = lo - ((pos + config.xy) % n);
        for (int x=start.x; x<hi.x; x+=n) {
            for (int y=start.y; y<hi.y; y+=n) {
                vec4 group = vec4(0.0);
                float covered = 0.0;
                for (int dx=0; dx<n; ++dx) for (int dy=0; dy<n; ++dy) {
                    ivec2 p = ivec2(x+dx,y+dy);
                    vec4 c = linearColor(rawColor(p));
                    group += c;
                    if (all(greaterThanEqual(p,lo)) && all(lessThan(p,hi))) covered += c.a;
                }
                if (group.a > 0.0) total += vec4(group.rgb * (covered/group.a),covered);
            }
        }
    }
    fragColor = total.a > 0.0 ? encode(total.rgb/total.a,total.a/float(scale*scale)) : vec4(0.0);
}
