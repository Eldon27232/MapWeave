#version 330
flat out int testLevel;
void main() {
    testLevel=gl_VertexID/3-1;
    int v=gl_VertexID%3;
    vec2 q=vec2((v<<1)&2,v&2);
    gl_Position=vec4(2.0*q-1.0,0.0,1.0);
}
