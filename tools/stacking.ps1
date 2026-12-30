# Checks where the widget puts itself when the desktop changes: Explorer restarts, and shells such as WacOS
# that draw their own desktop. Runs on a private Windows desktop with stand-in windows, so nothing on screen moves.
param([string]$Exe = "$PSScriptRoot\..\target\release\usage-widget.exe")
$Exe = (Resolve-Path $Exe).Path
Add-Type @'
using System; using System.Collections.Generic; using System.Diagnostics; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public static class Stack {
 const uint POPUP=0x96000000, APP=0x14CF0000, TOOL=0x80, KEEP=0x13;
 delegate IntPtr Proc(IntPtr h,uint m,IntPtr w,IntPtr l);
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)] struct WC{public uint style;public Proc proc;public int a,b;public IntPtr inst,icon,cur,bg;public string menu,name;}
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)] struct SI{public int cb;public string r1,desktop,title;public int x,y,w,h,cx,cy,fill,flags;public short show,r2;public IntPtr r3,i,o,e;}
 [StructLayout(LayoutKind.Sequential)] struct PI{public IntPtr p,t;public int pid,tid;} [StructLayout(LayoutKind.Sequential)] struct MSG{public IntPtr h;public uint m;public IntPtr w,l;public uint t;public int x,y;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr CreateDesktopW(string n,IntPtr d,IntPtr m,uint f,uint a,IntPtr s);
 [DllImport("user32.dll",SetLastError=true)] static extern bool SetThreadDesktop(IntPtr d); [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr d);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern ushort RegisterClassW(ref WC c); [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr DefWindowProcW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr CreateWindowExW(uint ex,string c,string t,uint s,int x,int y,int w,int h,IntPtr p,IntPtr m,IntPtr i,IntPtr l);
 [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr h); [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int c,uint f); [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr h,int c);
 [DllImport("user32.dll")] static extern IntPtr GetTopWindow(IntPtr h); [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h,uint c); [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h,StringBuilder s,int n); [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr FindWindowW(string c,string t);
 [DllImport("user32.dll",EntryPoint="GetWindowLongPtrW")] static extern IntPtr GetLong(IntPtr h,int i); [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] static extern int GetSystemMetrics(int i); [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
 [DllImport("user32.dll")] static extern bool PeekMessageW(out MSG m,IntPtr h,uint a,uint b,uint r); [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(ref MSG m);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcessW(string a,string c,IntPtr p,IntPtr t,bool i,uint f,IntPtr e,string d,ref SI s,out PI o);
 static Proc proc=(h,m,w,l)=>DefWindowProcW(h,m,w,l); static HashSet<string> known=new HashSet<string>(); static List<string> log=new List<string>(); static int bad, W, H; static bool onTop; static string exe, data; static Process p;
 static IntPtr Make(string cls,uint style,uint ex,bool full){ if(known.Add(cls)){var c=new WC{proc=proc,name=cls};RegisterClassW(ref c);} return CreateWindowExW(ex,cls,"test",style,full?0:200,full?0:200,full?W:600,full?H:400,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero); }
 static void Pump(int ms){ var s=Stopwatch.StartNew(); MSG m; do{ while(PeekMessageW(out m,IntPtr.Zero,0,0,1))DispatchMessageW(ref m); Thread.Sleep(5);}while(s.ElapsedMilliseconds<ms); }
 static string Cls(IntPtr h){var s=new StringBuilder(64);GetClassNameW(h,s,64);return s.ToString();}
 static void Put(IntPtr h,int after){ SetWindowPos(h,(IntPtr)after,0,0,0,0,KEEP); }
 static IntPtr Widget(){ return FindWindowW("UsageWidgetWindow",null); }
 static void Start(){ var s=new SI{desktop="WinSta0\\UsageWidgetTest"}; s.cb=Marshal.SizeOf(typeof(SI)); PI o; if(!CreateProcessW(exe,null,IntPtr.Zero,IntPtr.Zero,false,0,IntPtr.Zero,null,ref s,out o)) throw new Exception("start: "+Marshal.GetLastWin32Error());
  p=Process.GetProcessById(o.pid); var t=Stopwatch.StartNew(); while((Widget()==IntPtr.Zero||!IsWindowVisible(Widget()))&&t.ElapsedMilliseconds<5000)Pump(20); Pump(500); }
 static void Stop(){ PostMessageW(Widget(),0x10,IntPtr.Zero,IntPtr.Zero); var t=Stopwatch.StartNew(); while(!p.HasExited&&t.ElapsedMilliseconds<4000)Pump(20); if(!p.HasExited){p.Kill();bad++;log.Add("FAIL  exits when asked");} }
 // The visible windows from top to bottom must be exactly these.
 static void Expect(string what,params string[] want){ string got="",w=string.Join(" > ",want); var t=Stopwatch.StartNew();
  do{ Pump(50); var l=new List<string>(); for(var h=GetTopWindow(IntPtr.Zero);h!=IntPtr.Zero;h=GetWindow(h,2)){ string c=Cls(h); if(IsWindowVisible(h)&&(known.Contains(c)||c=="UsageWidgetWindow")) l.Add(c=="UsageWidgetWindow"?"WIDGET":c); } got=string.Join(" > ",l.ToArray()); }while(got!=w&&t.ElapsedMilliseconds<1500);
  long ms=t.ElapsedMilliseconds; Pump(300); bool top=((long)GetLong(Widget(),-20)&8)!=0; bool ok=got==w&&top==onTop&&!p.HasExited; if(!ok)bad++; log.Add((ok?"pass  ":"FAIL  ")+what+"  ("+got+(top?", TOPMOST":"")+", "+ms+" ms)"); }
 static void Body(){
  SetThreadDpiAwarenessContext((IntPtr)(-4)); W=GetSystemMetrics(0); H=GetSystemMetrics(1); const string E="Progman",S="SequoiaMesa",A="TestApp";
  IntPtr pm=Make(E,POPUP,TOOL,true), app=Make(A,APP,0,false), mesa;
  Start(); Expect("Windows desktop: directly above it, under the app",A,"WIDGET",E);
  mesa=Make(S,POPUP,TOOL,true); Put(mesa,1); Put(pm,1); Expect("shell desktop appears after the widget",A,"WIDGET",S,E);
  Put(mesa,0); Expect("shell desktop comes over the app: widget follows",  "WIDGET",S,A,E);
  Put(mesa,1); Put(pm,1); Expect("shell desktop goes back: widget goes back under the app",A,"WIDGET",S,E);
  DestroyWindow(mesa); Expect("shell quits",A,"WIDGET",E);
  mesa=Make(S,POPUP,TOOL,true); Put(app,0); Expect("shell restarts",A,"WIDGET",S,E);
  DestroyWindow(pm); Expect("Explorer quits, shell stays",A,"WIDGET",S);
  pm=Make(E,POPUP,TOOL,true); Put(pm,1); Expect("Explorer comes back under the shell",A,"WIDGET",S,E);
  Stop(); Start(); Expect("widget starts after the shell",A,"WIDGET",S,E);
  DestroyWindow(mesa); mesa=Make("RenamedShellDesktop",POPUP,TOOL,true); Put(app,0); Expect("shell desktop under another class name",A,"WIDGET","RenamedShellDesktop",E);
  DestroyWindow(mesa); IntPtr game=Make("TestGame",0x94000000,0,true); Expect("a borderless full-screen game covers the widget","TestGame",A,"WIDGET",E); DestroyWindow(game);
  IntPtr veil=Make("TestOverlay",0x94000000,0x080800A0,true); Expect("a click-through overlay is not a desktop","TestOverlay",A,"WIDGET",E); DestroyWindow(veil);
  DestroyWindow(pm); Expect("Explorer quits, no shell: still shown",A,"WIDGET");
  pm=Make(E,POPUP,TOOL,true); Expect("Explorer comes back on top of everything","WIDGET",E,A); Put(pm,1); Expect("and settles",A,"WIDGET",E);
  Put(pm,0); Pump(300); DestroyWindow(pm); pm=Make(E,POPUP,TOOL,true); Expect("a desktop only created, never moved","WIDGET",E,A); mesa=Make(S,POPUP,TOOL,true); Expect("a second one on top of it","WIDGET",S,E,A); DestroyWindow(mesa); Put(pm,1); Expect("both gone back",A,"WIDGET",E);
  IntPtr bar=Make("TestTopmost",0x94000000,0x88,false); Put(pm,0); Expect("next to an always-on-top window: does not become one","TestTopmost","WIDGET",E,A); Put(pm,1); Expect("the desktop goes back under it","TestTopmost",A,"WIDGET",E); Put(pm,0); Expect("and comes up again","TestTopmost","WIDGET",E,A); DestroyWindow(bar); Put(pm,1); Expect("and back",A,"WIDGET",E);
  for(int i=0;i<30;i++){ Put(pm,i%2==0?0:1); Pump(15); } Expect("after a burst of moves",A,"WIDGET",E);
  ShowWindowAsync(Widget(),0); Expect("hidden by another program: comes back",A,"WIDGET",E);
  Stop(); DestroyWindow(pm); Start(); Expect("starts without any desktop: shown as an ordinary window","WIDGET",A); Stop();
  System.IO.File.WriteAllText(data+"\\settings.json","{\"topmost\":true,\"claude\":false,\"codex\":false}"); pm=Make(E,POPUP,TOOL,true); Put(pm,1); Start(); onTop=true; Expect("always on top: over the app","WIDGET",A,E);
  Pump(1800); IntPtr menu=Make("TestTopmost",0x94000000,0x08000088,false); Put(menu,-1); Put(app,1); Put(pm,1); Pump(400); Expect("always on top: another program's menu stays in front","TestTopmost","WIDGET",A,E); DestroyWindow(menu); Stop(); DestroyWindow(pm);
  DestroyWindow(app);
 }
 public static string[] Run(string path,string folder){ exe=path; data=folder; Exception err=null; var d=CreateDesktopW("UsageWidgetTest",IntPtr.Zero,IntPtr.Zero,0,0x10000000,IntPtr.Zero); if(d==IntPtr.Zero)return new[]{"FAIL  no test desktop"};
  var t=new Thread(()=>{ try{ if(!SetThreadDesktop(d))throw new Exception("SetThreadDesktop"); Body(); }catch(Exception e){err=e; if(p!=null&&!p.HasExited)p.Kill();} }); t.Start(); t.Join(); CloseDesktop(d); if(err!=null){bad++;log.Add("FAIL  "+err);} log.Add(bad+" failed"); return log.ToArray(); }
 public static int Bad{get{return bad;}}
}
'@
if (Get-Process usage-widget -ErrorAction SilentlyContinue) { 'Quit the running widget first.'; exit 2 }
# No provider is asked: this test is about windows only.
$data = Join-Path $env:TEMP "usage-widget-stacking"; [void](New-Item -ItemType Directory -Force $data); $env:USAGE_WIDGET_DATA = $data
'{"claude":false,"codex":false}' | Out-File "$data\settings.json" -Encoding ascii
[Stack]::Run($Exe, $data); Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue; exit [Stack]::Bad
