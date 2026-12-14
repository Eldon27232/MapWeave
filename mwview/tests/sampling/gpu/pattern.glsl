out vec4 fragColor;
flat in int testLevel;
void main() {
    ivec2 ij=ivec2(gl_FragCoord.xy);
    if (testLevel>=0) {
        float scale=testLevel==0 ? 0.375 : exp2(float(testLevel));
        vec2 origin=mod(floor(gl_FragCoord.xy*0.5)*(2.0*scale),128.0);
        vec2 uv=32.0+origin+(vec2(ij%2)+0.5)*scale;
        fragColor=sampleWall(uv,ivec2(0),vec2(scale,0.0),vec2(0.0,scale));
        return;
    }
    int x=ij.x/2, row=ij.y/2;
    float rho=exp2(float(x)/32.0 - 2.0);
    vec2 p=vec2(62.5,62.5);
    if (row==1) {
        rho=0.25;
        p=vec2((x%2==0) ? 62.99 : 63.01,62.5);
    }
    bool second=(row==3 || row==5 || row==11);
    ivec2 origin=ivec2(second ? MW_PITCH : 0,0);
    if (row>=2 && row<=5) p=vec2(second ? float(MW_PITCH)+32.0 : 160.0,125.25);
    vec2 dx=vec2(rho,0.0),dy=vec2(0.0,rho);
    if (row==4||row==5||row==6) {
        dx=vec2(0.8,0.6)*rho;
        dy=vec2(-0.06,0.08)*rho;
    }
    if (row==7) { dx=vec2(0.0,-rho); dy=vec2(rho,0.0); }
    if (row==8) {
        p=vec2(62.5+(float(x)/256.0)*6.0,62.5);
        dx=vec2(2.5,0.0);dy=vec2(0.0,2.5);
    }
    if (row==9) {
        // Sweep across 16:1 (32 by 2 source pixels) at x=128.
        p=vec2(96.0,107.0);
        dx=vec2(16.0+float(x)*0.125,0.0);dy=vec2(0.0,2.0);
    }
    if (row==10 || row==11) {
        p=vec2(second ? float(MW_PITCH)+32.0 : 160.0,125.25);
        dx=vec2(0.8,0.6)*rho;
        dy=vec2(-0.03,0.04)*rho;
    }
    p += float(ij.x%2)*dx + float(ij.y%2)*dy;
    fragColor=sampleWall(p,origin,dx,dy);
}
