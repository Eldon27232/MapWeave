// SPDX-License-Identifier: GPL-3.0-only
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

internal sealed class Studio : Form
{
    const string Origin = "https://ui.mapweave.local/";
    const string Page = Origin + "index.html";
    const string Images = "*.png;*.jpg;*.jpeg;*.bmp;*.webp";
    static readonly UTF8Encoding Utf8 = new UTF8Encoding(false);
    static readonly JavaScriptSerializer Json = new JavaScriptSerializer { MaxJsonLength = 3 * 1024 * 1024 };
    readonly string root, ui;
    readonly string scratch = Path.Combine(Path.GetTempPath(), "MapWeave-" + Guid.NewGuid().ToString("N"));
    readonly WebView2 view = new WebView2 { Dock = DockStyle.Fill };
    CoreWebView2 Web => view.CoreWebView2;
    string source, sourceRoute, result, resultRoute, resultTitle, savedFolder;
    string previous, previousRoute, projectCache;
    Process process;
    bool cancelling, saving, dirty;
    int sequence;

    [DllImport("user32.dll")] internal static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr h, int key, ref int val, int size);

    [STAThread]
    static void Main(string[] args)
    {
        SetProcessDpiAwarenessContext((IntPtr)(-4));
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        using (var studio = new Studio(AppDomain.CurrentDomain.BaseDirectory, args.FirstOrDefault()))
            Application.Run(studio);
    }

    internal Studio(string directory, string initial)
    {
        root = directory;
        ui = Path.Combine(root, "ui");
        Text = "MapWeave";
        Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        BackColor = Color.FromArgb(22, 25, 29);
        StartPosition = FormStartPosition.CenterScreen;
        var screen = Screen.FromPoint(Cursor.Position).WorkingArea;
        float scale;
        using (var g = Graphics.FromHwnd(IntPtr.Zero)) scale = g.DpiX / 96f;
        MinimumSize = new Size(Math.Min(screen.Width, (int)(1080*scale)), Math.Min(screen.Height, (int)(720*scale)));
        Size = new Size(Math.Min(screen.Width - 24, (int)(1440*scale)), Math.Min(screen.Height - 24, (int)(920*scale)));
        view.DefaultBackgroundColor = BackColor;
        Controls.Add(view);
        Shown += async (_, __) =>
        {
            int dark = 1;
            DwmSetWindowAttribute(Handle, 20, ref dark, sizeof(int));
            try
            {
                if (!File.Exists(Path.Combine(ui,"index.html")) || !File.Exists(Path.Combine(root,"mapweave.exe")))
                    throw new FileNotFoundException("请先完整解压 MapWeave 文件夹，保留 ui 和 mapweave.exe。");
                var profile = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "MapWeave", "WebView2");
                await view.EnsureCoreWebView2Async(await CoreWebView2Environment.CreateAsync(null, profile));
                if (IsDisposed) return;
                Configure();
                Web.NavigationCompleted += async (_, e) =>
                {
                    if (!e.IsSuccess || initial == null) return;
                    try { await Open(initial); }
                    catch (Exception ex) { Error(ex.Message); }
                    initial = null;
                };
                Web.Navigate(Page);
            }
            catch (Exception ex)
            {
                if (IsDisposed) return;
                string detail = ex is WebView2RuntimeNotFoundException ? "需要安装 Microsoft Edge WebView2 Runtime。" : ex.Message;
                MessageBox.Show(this, detail, Text, MessageBoxButtons.OK, MessageBoxIcon.Error);
                Close();
            }
        };
    }

    void Configure()
    {
        view.AllowExternalDrop = true;
        var s = Web.Settings;
        s.AreDevToolsEnabled = s.AreDefaultContextMenusEnabled = s.AreHostObjectsAllowed = false;
        s.IsStatusBarEnabled = s.IsZoomControlEnabled = s.AreBrowserAcceleratorKeysEnabled = false;
        s.IsGeneralAutofillEnabled = s.IsPasswordAutosaveEnabled = s.IsSwipeNavigationEnabled = false;
        Web.NavigationStarting += (_,e) => e.Cancel = e.Uri != Page;
        Web.NewWindowRequested += (_,e) => e.Handled = true;
        Web.DownloadStarting += (_,e) => e.Cancel = true;
        Web.PermissionRequested += (_,e) => e.State = CoreWebView2PermissionState.Deny;
        Web.AddWebResourceRequestedFilter("*", CoreWebView2WebResourceContext.All, CoreWebView2WebResourceRequestSourceKinds.All);
        Web.WebResourceRequested += Resource;
        Web.WebMessageReceived += (_, e) =>
        {
            if (e.Source != Page) return;
            var message = e.WebMessageAsJson;
            var dropped = e.AdditionalObjects?.OfType<CoreWebView2File>().FirstOrDefault()?.Path;
            // Native dialogs are modal. Open them outside WebView2's callback.
            BeginInvoke(new Action(() => Dispatch(message, dropped)));
        };
    }

    static string Mime(string file)
    {
        switch (Path.GetExtension(file).ToLowerInvariant())
        {
            case ".jpg": case ".jpeg": return "image/jpeg";
            case ".bmp": return "image/bmp";
            case ".webp": return "image/webp";
            case ".png": return "image/png";
            case ".svg": return "image/svg+xml";
            case ".html": return "text/html; charset=utf-8";
            case ".css": return "text/css; charset=utf-8";
            case ".mjs": case ".js": return "text/javascript; charset=utf-8";
            case ".json": return "application/json";
            case ".csv": return "text/csv; charset=utf-8";
            case ".woff2": return "font/woff2";
            default: return "application/octet-stream";
        }
    }

    // The last two results remain addressable for direct A/B comparison.
    string Resolve(string uri)
    {
        if (!uri.StartsWith(Origin,StringComparison.Ordinal)) return null;
        var path = Uri.UnescapeDataString(new Uri(uri).AbsolutePath.Substring(1));
        if (path == sourceRoute) return source;
        var folder = ui;
        if (resultRoute != null && path.StartsWith(resultRoute, StringComparison.Ordinal))
        {
            path = path.Substring(resultRoute.Length);
            folder = result;
        }
        else if (previousRoute != null && path.StartsWith(previousRoute, StringComparison.Ordinal))
        {
            path = path.Substring(previousRoute.Length);
            folder = previous;
        }
        if (path.Contains("\\") || path.Contains(":") || path.Split('/').Any(x=>x==".."||x=="."||x=="")) return null;
        string full = Path.GetFullPath(Path.Combine(folder, path));
        return full.StartsWith(folder + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase) ? full : null;
    }

    // Return only the requested native-resolution tile. Each 64 KiB page
    // owns its bytes, so WebView never keeps a large job file open.
    internal static Stream DetailPage(string path, string query)
    {
        const int size = 128 * 128 * 4;
        const string prefix = "?chunk=";
        int index;
        if (!query.StartsWith(prefix, StringComparison.Ordinal) ||
            !int.TryParse(query.Substring(prefix.Length), System.Globalization.NumberStyles.None,
                System.Globalization.CultureInfo.InvariantCulture, out index)) return null;
        using (var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read | FileShare.Delete))
        {
            if (index < 0 || index >= file.Length / size || file.Length % size != 0) return null;
            file.Position = (long)index * size;
            var data = new byte[size];
            int n = 0;
            while (n < size)
            {
                var read = file.Read(data,n,size-n);
                if (read == 0) throw new EndOfStreamException();
                n += read;
            }
            return new MemoryStream(data, false);
        }
    }

    void Resource(object sender, CoreWebView2WebResourceRequestedEventArgs e)
    {
        try
        {
            var path = Resolve(e.Request.Uri);
            if (e.Request.Method=="GET" && path!=null && File.Exists(path))
            {
                string headers = "Content-Type: " + Mime(path) + "\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n"+
                    "Content-Security-Policy: default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; object-src 'none'; frame-src 'none'; base-uri 'none'";
                Stream stream = string.Equals(Path.GetFileName(path),"detail.bin",StringComparison.OrdinalIgnoreCase)
                    ? DetailPage(path,new Uri(e.Request.Uri).Query)
                    : new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
                if (stream != null)
                {
                    e.Response = Web.Environment.CreateWebResourceResponse(stream, 200, "OK", headers);
                    return;
                }
            }
        }
        catch (Exception ex) when (ex is IOException || ex is ArgumentException || ex is UnauthorizedAccessException || ex is UriFormatException) {}
        e.Response = Web.Environment.CreateWebResourceResponse(null,404,"Not Found","Content-Length: 0");
    }

    void Send(object payload)
    {
        if (!IsDisposed && !Disposing && Web != null) Web.PostWebMessageAsJson(Json.Serialize(payload));
    }
    void Error(string message) => Send(new {type="error", message});
    async Task Open(string file)
    {
        if (!string.Equals(Path.GetExtension(file),".mwproject",StringComparison.OrdinalIgnoreCase)) {
            SelectImage(file,null,null);
            return;
        }
        var cache=Path.Combine(scratch,"project-"+(++sequence).ToString());
        saving=true;
        try
        {
            var project=await Task.Run(()=>Project.Open(file,cache));
            SelectImage(project.Image,project.State,cache);
        }
        finally
        {
            saving=false;
            if (cache!=projectCache) RemoveJob(cache);
        }
    }

    void SelectImage(string file,object state,string cache)
    {
        file = Path.GetFullPath(file);
        var ext = Path.GetExtension(file).ToLowerInvariant();
        if (!Images.Split(';').Contains("*"+ext) || !File.Exists(file))
            throw new IOException("请选择 PNG、JPEG、BMP 或 WebP 图片。");
        var oldCache=projectCache;
        source = file;
        projectCache=cache;
        sourceRoute = "source/" + ++sequence + "/image" + ext;
        Send(new {type="input",name=Path.GetFileName(file),url=Origin+sourceRoute,project=state});
        if (oldCache!=null && oldCache!=cache) RemoveJob(oldCache);
    }

    async Task SaveProject(string input,object config,object session)
    {
        if (!File.Exists(input)) throw new IOException("请先选择图片。");
        using (var dialog=new SaveFileDialog {
            Title="保存工程 · 包含原始图片和编辑记录",
            FileName=Path.GetFileNameWithoutExtension(input)+".mwproject",
            Filter="MapWeave 工程|*.mwproject",DefaultExt="mwproject",AddExtension=true,
            CheckPathExists=true,OverwritePrompt=true,RestoreDirectory=true
        })
        {
            if (dialog.ShowDialog(this)!=DialogResult.OK) { Send(new {type="dismissed"}); return; }
            var target=dialog.FileName;
            bool replace=File.Exists(target);
            saving=true;
            try
            {
                await Task.Run(()=>Project.Save(input,target,config,session,replace));
                Send(new {type="projectSaved",name=Path.GetFileName(target)});
            }
            finally {saving=false;}
        }
    }
    async void Dispatch(string raw, string dropped)
    {
        try
        {
            var m = Json.Deserialize<Dictionary<string,object>>(raw);
            var kind = (string)m["type"];
            if (kind=="projectDirty") {dirty=true.Equals(m["dirty"]); return;}
            bool demo = m.ContainsKey("demo") && true.Equals(m["demo"]);
            if (kind=="cancel") { Cancel(); return; }
            if (process!=null || saving) return;
            switch(kind)
            {
                case "openProject":
                case "open":
                    using (var dialog = new OpenFileDialog {
                        Title=kind=="openProject"?"打开工程":"打开图片或工程",
                        Filter=kind=="openProject"?"MapWeave 工程|*.mwproject":"图片与工程|"+Images+";*.mwproject|图片|"+Images+"|MapWeave 工程|*.mwproject",
                        RestoreDirectory=true})
                    {
                        if (dialog.ShowDialog(this)==DialogResult.OK) await Open(dialog.FileName);
                        else Send(new {type="dismissed"});
                    }
                    break;
                case "drop":
                    if (dropped==null) throw new IOException("未取得图片文件，请使用打开图片按钮。");
                    await Open(dropped);
                    break;
                case "saveProject":
                    await SaveProject(demo ? Path.Combine(ui,"demo","original.png") : source,
                        m["config"], m.ContainsKey("session")?m["session"]:new Dictionary<string,object>());
                    break;
                case "importMaterials":
                    using (var dialog = new OpenFileDialog {Title="导入材料配置", Filter="材料配置 (*.json)|*.json", RestoreDirectory=true})
                    {
                        if (dialog.ShowDialog(this)!=DialogResult.OK) break;
                        if (new FileInfo(dialog.FileName).Length > 1024*1024)
                            throw new IOException("材料配置文件不能超过 1 MB。");
                        Send(new {type="materialsImported", text=File.ReadAllText(dialog.FileName, Utf8)});
                    }
                    break;
                case "exportMaterials":
                    using (var dialog = new SaveFileDialog {Title="导出材料配置", Filter="材料配置 (*.json)|*.json",
                        FileName="MapWeave-materials.json", DefaultExt="json", RestoreDirectory=true})
                    {
                        if (dialog.ShowDialog(this)!=DialogResult.OK) break;
                        File.WriteAllText(dialog.FileName, (string)m["text"], Utf8);
                        Send(new {type="materialsSaved", name=Path.GetFileName(dialog.FileName)});
                    }
                    break;
                case "run":
                    var input = demo ? Path.Combine(ui,"demo","original.png") : source;
                    if (!File.Exists(input)) throw new IOException("未找到原图，请重新选择。");
                    await Generate(input, Json.Serialize(m["config"]), demo ? "MapWeave" : Path.GetFileNameWithoutExtension(input));
                    break;
                case "export":
                    await Export(demo, (string)m["kind"], (string)m["mode"]);
                    break;
                case "folder":
                    if (Directory.Exists(savedFolder)) Process.Start("explorer.exe","\"" + savedFolder + "\"");
                    else Error("请先导出结果，或检查已保存的文件夹。");
                    break;
            }
        }
        catch(Exception ex) { Error(ex.Message); }
    }

    async Task Generate(string input,string config,string title)
    {
        string id = (++sequence).ToString();
        string job = Path.Combine(scratch,id);
        var configFile = Path.Combine(job,"config.json");
        var output = Path.Combine(job,"output");
        Directory.CreateDirectory(job);
        File.WriteAllText(configFile,config,Utf8);
        var start = new ProcessStartInfo
        {
            FileName=Path.Combine(root,"mapweave.exe"),
            Arguments="\"" + input + "\" --studio --config \"" + configFile + "\" --out \"" + output + "\"",
            CreateNoWindow=true, UseShellExecute=false, WorkingDirectory=job,
            RedirectStandardError=true, StandardErrorEncoding=Utf8
        };
        string line, failure = null;
        cancelling=false;
        using (var p = new Process { StartInfo=start })
        {
            try
            {
                if (!p.Start()) throw new IOException("无法启动 mapweave.exe。");
                process=p;
                using (var errors=p.StandardError)
                {
                    while ((line = await errors.ReadLineAsync()) != null)
                    {
                        if (cancelling) continue;
                        Send(new {type="progress",stage=line});
                        if (line.StartsWith("MapWeave  ",StringComparison.Ordinal))
                            failure=line.Substring(10);
                    }
                }
                await Task.Run(() => p.WaitForExit());
                if (cancelling) { Send(new {type="cancelled"}); return; }
                if (p.ExitCode!=0 || !File.Exists(Path.Combine(output,"index.html")))
                    throw new IOException(failure ?? "地图画生成失败，程序退出码 "+p.ExitCode+"。");
                var old=previous;
                previous=result;
                previousRoute=resultRoute;
                result=output;
                resultTitle=title;
                resultRoute="result/"+id+"/";
                Send(new {type="done",url=Origin+resultRoute});
                if (old!=null) RemoveJob(Path.GetDirectoryName(old));
            }
            finally
            {
                process=null;
                if (output!=result) RemoveJob(job);
            }
        }
    }

    void Cancel()
    {
        if (process==null) return;
        cancelling=true;
        try { if (!process.HasExited) process.Kill(); }
        catch (InvalidOperationException) { /* The process finished during cancellation. */ }
    }
    void RemoveJob(string path)
    {
        string full=Path.GetFullPath(path);
        if (full!=scratch && !full.StartsWith(scratch+Path.DirectorySeparatorChar,StringComparison.OrdinalIgnoreCase)) return;
        try { if (Directory.Exists(full)) Directory.Delete(full,true); }
        catch(IOException) { /* Closing the window retries the session directory. */ }
        catch(UnauthorizedAccessException) { /* Do not escalate for disposable preview files. */ }
    }

    async Task Export(bool demo,string kind,string mode)
    {
        var folder=demo ? Path.Combine(ui,"demo") : result;
        if (!Directory.Exists(folder)) throw new IOException("请先生成地图画。");
        bool all=kind=="all";
        var title=demo ? "MapWeave" : resultTitle;
        var sub=mode=="1:1"?"1x1":mode=="1:9"?"1x9":"1x4";
        var single=Path.Combine(Directory.Exists(Path.Combine(folder,sub)) ? Path.Combine(folder,sub) : folder,"full.litematic");
        if (!all && !File.Exists(single)) throw new IOException("未找到所选投影。");
        using (var dialog=new SaveFileDialog
        {
            Title=all?"导出所有结果 · 输入新文件夹名称":"保存完整投影及同名识别模板",
            Filter=all?"新建文件夹|*.*":"投影文件|*.litematic",
            FileName=all ? (demo ? "MapWeave-Demo" : title+"-MapWeave") : title+"-"+sub+".litematic",
            AddExtension=!all,CheckPathExists=true,OverwritePrompt=false,RestoreDirectory=true
        })
        {
            if (dialog.ShowDialog(this)!=DialogResult.OK) { Send(new {type="dismissed"}); return; }
            var target=dialog.FileName;
            saving=true;
            try
            {
                await Task.Run(() => CopyResult(folder, all ? null : single, target));
                savedFolder=all ? target : Path.GetDirectoryName(target);
                Send(new {type="saved",path=target});
            }
            finally { saving=false; }
        }
    }

    internal static void CopyResult(string folder,string single,string target)
    {
        if (File.Exists(target)||Directory.Exists(target)) throw new IOException("目标已存在，请换一个名称。");
        if (target.StartsWith(folder+Path.DirectorySeparatorChar,StringComparison.OrdinalIgnoreCase))
            throw new IOException("请选择预览目录以外的位置。");
        if (single!=null)
        {
            if (!string.Equals(Path.GetExtension(target),".litematic",StringComparison.OrdinalIgnoreCase))
                throw new IOException("请使用 .litematic 文件名。");
            var template=Path.ChangeExtension(single,".mwtemplate");
            var companion=Path.ChangeExtension(target,".mwtemplate");
            if (!File.Exists(template)) throw new IOException("缺少地图识别模板，请重新生成。");
            if (File.Exists(companion)||Directory.Exists(companion))
                throw new IOException("同名识别模板已存在，请换一个名称。");
            File.Copy(template,companion,false);
            try { File.Copy(single,target,false); }
            catch { File.Delete(companion); throw; }
            return;
        }
        foreach (var full in Directory.EnumerateFiles(folder,"full.litematic",SearchOption.AllDirectories))
            if (!File.Exists(Path.ChangeExtension(full,".mwtemplate")))
                throw new IOException("缺少地图识别模板，请重新生成。");
        // Stage alongside the destination, then rename the complete folder.
        // An interrupted copy must not leave a seemingly finished export.
        var draft = Path.Combine(Path.GetDirectoryName(Path.GetFullPath(target)), ".mapweave-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(draft);
        try
        {
            foreach (var file in Directory.EnumerateFiles(folder,"*",SearchOption.AllDirectories))
            {
                var name = Path.GetFileName(file);
                if (name=="structure.bin" || name=="detail.bin") continue;
                var dest=Path.Combine(draft,file.Substring(folder.Length+1));
                Directory.CreateDirectory(Path.GetDirectoryName(dest));
                File.Copy(file,dest,false);
            }
            Directory.Move(draft, target);
        }
        catch
        {
            try { Directory.Delete(draft,true); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            throw;
        }
    }

    protected override void OnFormClosing(FormClosingEventArgs e)
    {
        if (saving) {e.Cancel=true;return;}
        if (dirty && e.CloseReason==CloseReason.UserClosing &&
            MessageBox.Show(this,"工程有未保存的更改。仍要关闭并放弃这些更改吗？\n\n已导出的投影不会受到影响。",
                "MapWeave Studio",MessageBoxButtons.YesNo,MessageBoxIcon.Warning,
                MessageBoxDefaultButton.Button2)!=DialogResult.Yes)
        {
            e.Cancel=true;
            return;
        }
        Cancel();
        if (process!=null) process.WaitForExit();
        base.OnFormClosing(e);
    }
    protected override void OnFormClosed(FormClosedEventArgs e)
    {
        view.Dispose();
        RemoveJob(scratch);
        base.OnFormClosed(e);
    }
}
