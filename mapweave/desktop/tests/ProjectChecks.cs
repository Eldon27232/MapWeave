// SPDX-License-Identifier: GPL-3.0-only
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Web.Script.Serialization;

internal static class ProjectChecks
{
    static void Check(bool ok,string label) {if(!ok) throw new Exception(label);}
    static void Rejected(Action action,string label) {
        try {action();}
        catch(IOException) {return;}
        catch(InvalidDataException) {return;}
        throw new Exception(label);
    }

    static int Main(string[] argv)
    {
        string dir=Path.GetFullPath(argv[0]);
        string source=Path.Combine(dir,"夜景 复件 α.原图.jpg");
        string target=Path.Combine(dir,"画廊.mwproject");
        var config=new Dictionary<string,object>{
            {"mode","1:9"},{"quality","ultra"},{"height",128},
            {"frame",new Dictionary<string,object>{{"x",-0.5},{"w",1456}}}
        };
        var session=new Dictionary<string,object>{
            {"supplies",new Dictionary<string,int>{{"white_wool",738}}},
            {"completed",new[]{"1-1","4-5"}}
        };
        var json=new JavaScriptSerializer();
        var rng=new Random(71924);
        foreach (int length in new[]{1,81919,81920,163845,1050003}) {
            var img=new byte[length];
            rng.NextBytes(img);
            File.WriteAllBytes(source,img);
            Project.Save(source,target,config,session,File.Exists(target));
            var project=Project.Open(target,Path.Combine(dir,"test"+length));
            Check(Path.GetFileName(project.Image)==Path.GetFileName(source),"image name changed");
            Check(File.ReadAllBytes(project.Image).SequenceEqual(img),"source bytes changed");
            Check(json.Serialize(project.State)==json.Serialize(new{config,session}),"state changed");
            Console.WriteLine("Round-trip: "+length);
        }
        var old=File.ReadAllBytes(target);
        Rejected(()=>Project.Save(source,target,config,session,false),"replaced existing target");
        Check(old.SequenceEqual(File.ReadAllBytes(target)),"failed save changed old project");
        var corrupt=Path.Combine(dir,"damaged.mwproject");
        int idx=0;
        foreach(int pos in new[]{0,8,15,150000,old.Length-1}) {
            var copy=(byte[])old.Clone();
            copy[pos]^=127;
            File.WriteAllBytes(corrupt,copy);
            Rejected(()=>Project.Open(corrupt,Path.Combine(dir,"bad"+idx++)),"accepted corrupt bytes");
        }
        File.WriteAllBytes(corrupt,old.Take(old.Length-1).ToArray());
        Rejected(()=>Project.Open(corrupt,Path.Combine(dir,"short")),"accepted incomplete project");
        var moved=Path.Combine(dir,"副本.mwproject");
        File.Copy(target,moved);
        File.Delete(source);
        var b=Project.Open(moved,Path.Combine(dir,"moved"));
        Check(File.ReadAllBytes(b.Image).Length==1050003,"requires original image");
        Check(!Directory.EnumerateFiles(dir,".mwproject-*").Any(),"abandoned draft");
        Console.WriteLine("Portable project: round-trips, move without source, corruption and conflict cases passed.");
        return 0;
    }
}
