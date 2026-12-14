package moyufu.wallmaps;
import com.mojang.blaze3d.vertex.PoseStack;
import mwview.net.Frame;
import net.minecraft.core.*;
import org.joml.Matrix4f;
import org.joml.Vector3f;
import org.joml.Vector4f;
public class GeometryProbe {
  static void eq(float a,double b,String tag){if(!(Math.abs(a-b)<.0001+Math.abs(b)*1e-5))throw new AssertionError(tag+" got="+a+" expected="+b);}
  static Vector3f quad(PoseStack stack,float x,float y){return stack.last().pose().transformPosition(x,y,-.01f,new Vector3f());}
  public static void main(String[] args){
    int checks=0;
    for(Direction dir:Direction.values()) for(int rot=0;rot<8;rot++) for(boolean inv:new boolean[]{false,true}){
      var frame=new Frame(0,BlockPos.ZERO,dir,rot,1,"MW9:g:1-1",false,inv);
      var ps=new PoseStack();
      WallPose.orient(ps,frame.facing());
      WallPose.map(ps,0,0,frame.rotation() & 3,WallPose.plane(frame.invisible()));
      double depth=(inv?.5:.4375)-1.01/128;
      Vector3f center=quad(ps,64,64);
      eq(center.x,-dir.getStepX()*depth,"cx "+dir);
      eq(center.y,-dir.getStepY()*depth,"cy "+dir);
      eq(center.z,-dir.getStepZ()*depth,"cz "+dir);
      Vector3f x=quad(ps,128,0).sub(quad(ps,0,0)), y=quad(ps,0,128).sub(quad(ps,0,0));
      eq(x.length(),1,"unit x");eq(y.length(),1,"unit y");eq(x.dot(y),0,"orthogonal");
      Vector3f normal = y.cross(x);
      eq(normal.x,dir.getStepX(),"nx");eq(normal.y,dir.getStepY(),"ny");eq(normal.z,dir.getStepZ(),"nz");
      checks++;
    }
    var vp=new Matrix4f().perspective((float)(Math.PI/2),2,0.05f,500f);
    eq(projectedPixels(vp,0,0,-30,Direction.Axis.Z),16,"front");
    eq(projectedPixels(vp,0,0,1,Direction.Axis.Z),0,"back");
    eq(projectedPixels(vp,30,0,-30,Direction.Axis.X),16,"xnormal");
    eq(projectedPixels(vp,60,0,-30,Direction.Axis.X),32,"side");
    eq(projectedPixels(vp,30,60,-30,Direction.Axis.Y),Math.sqrt(3+Math.sqrt(5))*16,"offdiag");
    System.out.println("verified frame poses="+checks+", projection tests=5");
  }
  // Independent projection oracle for the largest singular value used by
  // the wall shader. Width/height = 1920/960, derivatives evaluated at (x,y,z).
  static float projectedPixels(Matrix4f vp,float x,float y,float z,Direction.Axis axis){
    var p=vp.transform(new Vector4f(x,y,z,1));
    if(p.w<=0)return 0;
    var a=vp.transform(axis==Direction.Axis.X ? new Vector4f(0,0,1,0) : new Vector4f(1,0,0,0));
    var b=vp.transform(axis==Direction.Axis.Y ? new Vector4f(0,0,1,0) : new Vector4f(0,1,0,0));
    float u=960*(a.x-a.w*p.x/p.w)/p.w, v=480*(a.y-a.w*p.y/p.w)/p.w;
    float s=960*(b.x-b.w*p.x/p.w)/p.w, t=480*(b.y-b.w*p.y/p.w)/p.w;
    double xx=u*u+s*s, yy=v*v+t*t, xy=u*v+s*t;
    return (float)Math.sqrt((xx+yy+Math.hypot(xx-yy,2*xy))*.5);
  }
}
