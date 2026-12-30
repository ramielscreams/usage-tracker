# Checks desktop behaviour against the running program, with its own data folder.
# -ShowDesktop needs Show Desktop to be off and at least one window open when it starts.
# The drag test moves the mouse pointer for under a second and puts it back.
param([string]$Exe = "$PSScriptRoot\..\target\release\usage-widget.exe", [switch]$ShowDesktop)
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class B {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c,string t);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern uint RegisterWindowMessageW(string s);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out RECT r);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h,uint c);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h); [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll",EntryPoint="GetWindowLongPtrW")] public static extern IntPtr GetWindowLongPtr(IntPtr h,int i);
 [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p); [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
 [DllImport("user32.dll")] public static extern IntPtr SetProcessDpiAwarenessContext(IntPtr c);
 public struct RECT { public int L,T,R,B; } public struct POINT { public int X,Y; }
 public static string Class(IntPtr h){ var s=new StringBuilder(64); GetClassNameW(h,s,64); return s.ToString(); }
 public static string Title(IntPtr h){ var s=new StringBuilder(400); GetWindowTextW(h,s,400); return s.ToString(); } }
'@
Add-Type -AssemblyName System.Windows.Forms
[void][B]::SetProcessDpiAwarenessContext([IntPtr](-4)); $script:bad = 0
function Check($name, $ok, $info = '') { if (-not $ok) { $script:bad++ }; "{0}  {1} {2}" -f $(if ($ok) {'pass'} else {'FAIL'}), $name, $info }
function Rect { $r = New-Object B+RECT; [void][B]::GetWindowRect($h, [ref]$r); $r }
function Msg($m, $w = 0, $l = 0) { [void][B]::PostMessageW($h, $m, [IntPtr]$w, [IntPtr]$l); Start-Sleep -Milliseconds 250 }
function Start-Widget { $script:p = Start-Process $Exe -PassThru; $t = [Diagnostics.Stopwatch]::StartNew(); do { Start-Sleep -Milliseconds 20; $script:h = [B]::FindWindowW('UsageWidgetWindow', [NullString]::Value) } until (($h -ne 0 -and [B]::IsWindowVisible($h)) -or $t.ElapsedMilliseconds -gt 5000) }
$data = Join-Path $env:TEMP "usage-widget-behaviour"; Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue; $env:USAGE_WIDGET_DATA = $data
if ([B]::FindWindowW('UsageWidgetWindow', [NullString]::Value) -ne 0) { 'Quit the running widget first.'; exit 2 }

$fg = [B]::GetForegroundWindow(); Start-Widget; Start-Sleep -Milliseconds 400
Check 'starts without taking focus' ([B]::GetForegroundWindow() -eq $fg)
$ex = [int64][B]::GetWindowLongPtr($h, -20)
Check 'hidden from Alt+Tab and taskbar' (($ex -band 0x80) -and -not ($ex -band 0x40000))
# WacOS covers Explorer's desktop with its own, SequoiaMesa. A desktop above the widget hides it completely.
$desktops = 'Progman','WorkerW','SequoiaMesa'
function Near($dir) { $n = $h; while (($n = [B]::GetWindow($n, $dir)) -ne 0) { if ([B]::IsWindowVisible($n)) { [B]::Class($n) } } }
function On-Desktop { @(Near 2)[0] -in $desktops -and -not (@(Near 3) | Where-Object { $_ -in $desktops }) }
Check 'sits directly above the desktop, with none over it' (On-Desktop) "(below: $(@(Near 2)[0]))"
$a = Rect; Check 'medium by default' (($a.R-$a.L) -gt 1.9*($a.B-$a.T))
Msg 0x201 1; Msg 0x202; $b = Rect; Check 'click expands' (($b.B-$b.T) -gt ($a.B-$a.T))
Check 'click does not take focus or raise' ([B]::GetForegroundWindow() -eq $fg)
Msg 0x201 1; Msg 0x202; $b = Rect; Check 'click again collapses' (($b.B-$b.T) -eq ($a.B-$a.T))

$old = New-Object B+POINT; [void][B]::GetCursorPos([ref]$old); $wa = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
[void][B]::SetCursorPos($a.L + 60, $a.T + 60); Msg 0x201 1; [void][B]::SetCursorPos($wa.X + 60 + 9, $a.T + 60 + 140); Msg 0x200 1; $d = Rect; $at = New-Object B+POINT; [void][B]::GetCursorPos([ref]$at); $moved = $at.X -ne $wa.X + 69 -or $at.Y -ne $a.T + 200; Msg 0x202; [void][B]::SetCursorPos($old.X, $old.Y)
Check 'drag moves and snaps to the edge' ($d.L -eq $wa.X -and $d.T -ne $a.T) "(x=$($d.L) y=$($d.T)$(if ($moved) { ', the mouse was moved by someone else' }))"
$again = Start-Process $Exe -PassThru; Check 'second copy exits' ($again.WaitForExit(3000)); Check 'first copy keeps running' (-not $p.HasExited)

# A session's figure counts when it is for the window the account is in, and is ignored for any other.
$cache = "$(if ($env:CLAUDE_CONFIG_DIR) { $env:CLAUDE_CONFIG_DIR } else { $env:USERPROFILE })\.claude.json"
$reset = try { [DateTimeOffset]::Parse((Get-Content $cache -Raw -Encoding UTF8 | ConvertFrom-Json).cachedUsageUtilization.utilization.five_hour.resets_at).ToUnixTimeSeconds() } catch { [DateTimeOffset]::Now.ToUnixTimeSeconds() + 9000 }
function Send-Session($at) { '{"session_id":"behaviour","model":{"display_name":"Test"},"rate_limits":{"five_hour":{"used_percentage":99.5,"resets_at":' + $at + '}}}' | & cmd /c "`"$Exe`" --statusline" }
function Wait-Title($ms) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ([B]::Title($h) -notmatch 'session <1%' -and $sw.ElapsedMilliseconds -lt $ms) { Start-Sleep -Milliseconds 10 }; $sw.ElapsedMilliseconds }
Start-Sleep 3; Send-Session ($reset + 90000); Check 'status line value for another window is ignored' ((Wait-Title 1000) -ge 1000)
$all = [Diagnostics.Stopwatch]::StartNew(); Send-Session $reset; [void](Wait-Title 3000)
Check 'status line value shown within a second' ($all.ElapsedMilliseconds -lt 1000) "($($all.ElapsedMilliseconds) ms)"
foreach ($junk in '', '{', '[1,2]', '{"rate_limits":7}') { $junk | & cmd /c "`"$Exe`" --statusline" }
Check 'survives malformed status line input' (-not $p.HasExited)
[void][B]::PostMessageW($h, [B]::RegisterWindowMessageW('TaskbarCreated'), [IntPtr]0, [IntPtr]0); Start-Sleep -Milliseconds 300
Check 'survives Explorer restart message' (-not $p.HasExited -and [B]::IsWindowVisible($h))
foreach ($m in 0x7E, 0x1A, 0x31A) { Msg $m }; Msg 0x218 0x12; Check 'survives display, setting and wake messages' (-not $p.HasExited)
if ($ShowDesktop) {
  # Twice: the first time a program usually has the focus, the second time the desktop does.
  $sh = New-Object -ComObject Shell.Application; $q = New-Object B+POINT; $r = Rect; $q.X = ($r.L+$r.R)/2; $q.Y = ($r.T+$r.B)/2
  # The sibling widget stays in front of this one, so look where it is not.
  $s = New-Object B+RECT; $o = [B]::FindWindowW('SystemMonitorWindow', [NullString]::Value)
  if ($o -ne 0 -and [B]::GetWindowRect($o, [ref]$s)) { foreach ($x in ($r.L+30), $q.X, ($r.R-30)) { foreach ($y in ($r.T+30), $q.Y, ($r.B-30)) {
    if ($x -lt $s.L -or $x -ge $s.R -or $y -lt $s.T -or $y -ge $s.B) { $q.X = $x; $q.Y = $y } } } }
  # Programs are above the desktop, unless it is being shown.
  function Desktop-Up { $n = [B]::GetWindow($h, 0); while ($n -ne 0) { $c = [B]::Class($n); if ($c -in $desktops) { return $true }
      if ([B]::IsWindowVisible($n) -and -not [B]::IsIconic($n) -and $c -match '^(Chrome_WidgetWin_1|CabinetWClass|CASCADIA_HOSTING_WINDOW_CLASS)$') { return $false }; $n = [B]::GetWindow($n, 2) }; $false }
  # A toggle does the opposite when the desktop is already showing: some window must be open and not minimised.
  $open = @(Get-Process | Where-Object { $_.MainWindowHandle -ne 0 -and -not [B]::IsIconic($_.MainWindowHandle) -and [B]::IsWindowVisible($_.MainWindowHandle) }); "      open windows before: $(($open.ProcessName | Select-Object -Unique) -join ', ')"
  foreach ($n in 1, 2) {
    $sh.ToggleDesktop(); Start-Sleep -Milliseconds 900; if (-not (Desktop-Up)) { $sh.ToggleDesktop(); Start-Sleep -Milliseconds 900 }
    if (-not (Desktop-Up)) { "skip  Show Desktop ($n): Windows did not show the desktop"; continue }
    $c = [B]::WindowFromPoint($q); Check "visible during Show Desktop ($n)" ($c -eq $h) "(top: $([B]::Class($c)))"
    $sh.ToggleDesktop(); Start-Sleep -Milliseconds 900; Check "back directly above the desktop ($n)" (On-Desktop) "(below: $(@(Near 2)[0]))"
  }
}
# Always on top through a real settings file, and a saved place on a screen that is gone.
Msg 0x10; Check 'exits cleanly' ($p.WaitForExit(3000)); Start-Widget; Start-Sleep -Milliseconds 300; $e = Rect
Check 'position survives a restart' ($e.L -eq $d.L -and $e.T -eq $d.T); Msg 0x10; [void]$p.WaitForExit(3000)
'{"topmost":true,"click_through":true,"position":[9000,-4000]}' | Out-File "$data\settings.json" -Encoding ascii; Start-Widget; Start-Sleep -Milliseconds 400; $e = Rect; $ex = [int64][B]::GetWindowLongPtr($h, -20)
$vs = [Windows.Forms.SystemInformation]::VirtualScreen; Check 'a place off every screen is pulled into view' ($e.L -ge $vs.Left -and $e.R -le $vs.Right -and $e.T -ge $vs.Top -and $e.B -le $vs.Bottom) "(x=$($e.L) y=$($e.T))"
Check 'always on top and click-through apply' (($ex -band 0x28) -eq 0x28); Msg 0x10; [void]$p.WaitForExit(3000)
Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue; "$script:bad failed"; exit $script:bad
