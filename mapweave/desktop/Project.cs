// SPDX-License-Identifier: GPL-3.0-only
// Portable .mwproject v1: self-contained and offline. The decoder never
// follows a file name or URL to fetch an image. The original encoded bytes
// retain EXIF, alpha and colour profile, not a round-tripped canvas preview.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Web.Script.Serialization;

internal sealed class Project
{
    const int MaxJson = 2 * 1024 * 1024;
    const long MaxImage = 512L * 1024 * 1024;
    const int DigestSize = 32;
    static readonly byte[] Magic = Encoding.ASCII.GetBytes("MWPROJ\0\x01");
    static readonly Encoding Text = new UTF8Encoding(false, true);

    public string Image { get; private set; }
    public object State { get; private set; }

    static JavaScriptSerializer Serializer() => new JavaScriptSerializer { MaxJsonLength = MaxJson, RecursionLimit = 32 };

    static void ValidateName(string name)
    {
        if (string.IsNullOrWhiteSpace(name) || name.Length>255 ||
            name.IndexOfAny(Path.GetInvalidFileNameChars())>=0 || Path.GetFileName(name)!=name ||
            !new[]{".jpg",".jpeg",".png",".bmp",".webp"}.Contains(Path.GetExtension(name).ToLowerInvariant()))
            throw new InvalidDataException("工程中的图片名无效。");
        var basename = name.Split('.')[0].Trim().ToUpperInvariant();
        if (new[]{"CON","PRN","AUX","NUL"}.Contains(basename) ||
            (basename.Length==4 && (basename.StartsWith("LPT") || basename.StartsWith("COM")) &&
                "0123456789¹²³".Contains(basename[3])))
            throw new InvalidDataException("工程中的图片名为系统保留名称。");
    }

    static void ValidateLengths(int meta,long image)
    {
        if (meta<=0 || meta>MaxJson || image<=0 || image>MaxImage)
            throw new InvalidDataException("工程的设置最多 2 MiB，原图最多 512 MiB。");
    }

    public static void Save(string source,string target,object config,object session, bool replace)
    {
        if (!string.Equals(Path.GetExtension(target),".mwproject",StringComparison.OrdinalIgnoreCase))
            throw new IOException("请使用 .mwproject 扩展名。");
        string name=Path.GetFileName(source);
        ValidateName(name);
        if (!(config is Dictionary<string,object>) || !(session is Dictionary<string,object>))
            throw new InvalidDataException("缺少工程设置。");
        byte[] meta=Text.GetBytes(Serializer().Serialize(new {name,config,session}));
        var folder=Path.GetDirectoryName(Path.GetFullPath(target));
        var draft=Path.Combine(folder,".mwproject-"+Guid.NewGuid().ToString("N"));
        using (var input=new FileStream(source,FileMode.Open,FileAccess.Read,FileShare.Read))
        {
            ValidateLengths(meta.Length,input.Length);
            var stream=new FileStream(draft,FileMode.CreateNew,FileAccess.ReadWrite,FileShare.None);
            try
            {
                using (stream)
                using (var sha=SHA256.Create())
                using (var writer=new BinaryWriter(stream,Text,true))
                {
                    writer.Write(Magic);
                    writer.Write(meta.Length);
                    writer.Write(input.Length);
                    writer.Write(meta);
                    input.CopyTo(stream);
                    writer.Flush();
                    stream.Position=0;
                    var digest=sha.ComputeHash(stream);
                    writer.Write(digest);
                    writer.Flush();
                    stream.Flush(true);
                }
                if (replace) File.Replace(draft,target,null);
                else File.Move(draft,target);
            }
            finally
            {
                if (File.Exists(draft)) File.Delete(draft);
            }
        }
    }

    // The extraction directory is a fresh scratch location owned by the caller.
    public static Project Open(string file,string folder)
    {
        using (var src=new FileStream(file,FileMode.Open,FileAccess.Read,FileShare.Read))
        using (var reader=new BinaryReader(src,Text,true))
        using (var sha=SHA256.Create())
        {
            if (!reader.ReadBytes(Magic.Length).SequenceEqual(Magic))
                throw new InvalidDataException("不是受支持的 MapWeave 工程（版本 1）。");
            int metaSize=reader.ReadInt32();
            long imageSize=reader.ReadInt64();
            ValidateLengths(metaSize,imageSize);
            if (src.Length!=src.Position+metaSize+imageSize+DigestSize)
                throw new InvalidDataException("工程文件不完整。");
            var meta=Serializer().Deserialize<Dictionary<string,object>>(Text.GetString(reader.ReadBytes(metaSize)));
            if (meta==null || !meta.ContainsKey("name") || !meta.ContainsKey("config") ||
                !(meta["config"] is Dictionary<string,object>) || !meta.ContainsKey("session") ||
                !(meta["session"] is Dictionary<string,object>))
                throw new InvalidDataException("工程中没有可用配置。");
            string name=meta["name"] as string;
            ValidateName(name);
            string path=Path.Combine(folder,name);
            if (Directory.Exists(folder)) throw new IOException("工程缓存目录已存在。");
            Directory.CreateDirectory(folder);
            try
            {
                src.Position=0;
                long remaining=src.Length-DigestSize;
                long start=remaining-imageSize;
                byte[] buffer=new byte[81920];
                using (var image=new FileStream(path,FileMode.CreateNew,FileAccess.Write,FileShare.None))
                {
                    while (remaining>0)
                    {
                        int n=src.Read(buffer,0,(int)Math.Min(buffer.Length,remaining));
                        if (n<=0) throw new EndOfStreamException();
                        sha.TransformBlock(buffer,0,n,buffer,0);
                        int skip=(int)Math.Min(n,Math.Max(0,start-(src.Position-n)));
                        image.Write(buffer,skip,n-skip);
                        remaining-=n;
                    }
                }
                sha.TransformFinalBlock(new byte[0],0,0);
                if (!reader.ReadBytes(DigestSize).SequenceEqual(sha.Hash))
                    throw new InvalidDataException("工程校验失败，原图或配置可能已损坏。");
            }
            catch
            {
                if (File.Exists(path)) File.Delete(path);
                throw;
            }
            return new Project { Image=path, State=new{config=meta["config"],session=meta["session"]} };
        }
    }
}
