# Measures the release build. Uses its own data folder and leaves settings alone. About a minute.
param([switch]$AppendOnly, [string]$Exe = "$PSScriptRoot\..\target\release\usage-widget.exe", [int]$IdleSeconds = 30)
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class P {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c,string t);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("kernel32.dll")] public static extern bool GetProcessIoCounters(IntPtr h,out IO c);
 [DllImport("kernel32.dll")] public static extern bool QueryProcessCycleTime(IntPtr h,out ulong c);
 public struct IO { public ulong RO,WO,OO,RB,WB,OB; }
 public static string Title(IntPtr h){ var s=new StringBuilder(400); GetWindowTextW(h,s,400); return s.ToString(); } }
'@
$Exe = (Resolve-Path $Exe).Path
if ([P]::FindWindowW('UsageWidgetWindow', [NullString]::Value) -ne 0) { 'Quit the running widget first.'; exit 2 }
function Launch { $sw = [Diagnostics.Stopwatch]::StartNew(); $script:p = [Diagnostics.Process]::Start($Exe)
  do { [Threading.Thread]::Sleep(2); $script:h = [P]::FindWindowW('UsageWidgetWindow', [NullString]::Value) } until (($h -ne 0 -and [P]::IsWindowVisible($h)) -or $sw.ElapsedMilliseconds -gt 8000); $sw.ElapsedMilliseconds }
function Close-It { [void][P]::PostMessageW($h, 0x10, [IntPtr]0, [IntPtr]0); [void]$p.WaitForExit(4000) }
function Mem { $c = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.Id)"; $p.Refresh(); "private working set {0:N1} MB, private bytes {1:N1} MB, working set {2:N1} MB, {3} threads, {4} handles" -f ($c.WorkingSetPrivate/1MB), ($p.PrivateMemorySize64/1MB), ($p.WorkingSet64/1MB), $p.Threads.Count, $p.HandleCount }
$io0 = New-Object P+IO; $io1 = New-Object P+IO
$root = Join-Path $env:TEMP 'usage-widget-bench'; Remove-Item $root -Recurse -Force -ErrorAction SilentlyContinue; $env:USAGE_WIDGET_DATA = "$root\data"
"exe size             {0:N2} MB" -f ((Get-Item $Exe).Length/1MB)

if (-not $AppendOnly) {
# Start-up, real data, five launches
$t = 1..5 | ForEach-Object { Launch; Start-Sleep -Milliseconds 300; Close-It }
"start to visible     $($t -join ', ') ms"

# Idle, real accounts and real session folders. The provider commands it starts are measured too.
[void](Launch); $kids = @{}; $w = [Diagnostics.Stopwatch]::StartNew()
while ($w.ElapsedMilliseconds -lt 9000) {
  if ($w.ElapsedMilliseconds -lt 6000) { foreach ($k in Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)" -Property ProcessId) { if (-not $kids[$k.ProcessId]) { try { $q = [Diagnostics.Process]::GetProcessById($k.ProcessId); [void]$q.Handle; $kids[$k.ProcessId] = @{ P=$q; Name=$q.ProcessName; Peak=0L } } catch {} } } }
  foreach ($k in $kids.Values) { if (-not $k.P.HasExited) { try { $k.P.Refresh(); $k.Peak = [math]::Max($k.Peak, $k.P.PrivateMemorySize64) } catch {} } }; Start-Sleep -Milliseconds 40 }
foreach ($k in $kids.Values) { [void][P]::GetProcessIoCounters($k.P.Handle, [ref]$io0); "read via {0,-10}  {1:N0} ms CPU, {2:N1} s long, peak {3:N0} MB private, {4:N0} KB written" -f $k.Name, $k.P.TotalProcessorTime.TotalMilliseconds, ($k.P.ExitTime - $k.P.StartTime).TotalSeconds, ($k.Peak/1MB), ($io0.WB/1KB) }
"after first reads    $(Mem)"
$p.Refresh(); $c0 = $p.TotalProcessorTime.TotalMilliseconds; [void][P]::GetProcessIoCounters($p.Handle, [ref]$io0); $w = [Diagnostics.Stopwatch]::StartNew()
$gpu = @(); $end = $IdleSeconds * 1000; while ($w.ElapsedMilliseconds -lt $end) { Start-Sleep 5; $s = (Get-Counter '\GPU Engine(*)\Utilization Percentage' -ErrorAction SilentlyContinue).CounterSamples | Where-Object { $_.InstanceName -like "pid_$($p.Id)_*" }; $gpu += [double]($s | Measure-Object CookedValue -Sum).Sum }
$p.Refresh(); $c1 = $p.TotalProcessorTime.TotalMilliseconds; [void][P]::GetProcessIoCounters($p.Handle, [ref]$io1); $sec = $w.Elapsed.TotalSeconds
"with agents running  CPU {0:N3}% of one core, {1:N4}% of the PC, over {2:N0}s; GPU {3:N2}%; {4} bytes written" -f (($c1-$c0)/$sec/10), (($c1-$c0)/$sec/10/[Environment]::ProcessorCount), $sec, ($gpu | Measure-Object -Average).Average, ($io1.WB-$io0.WB)
"                     $(Mem)"; Close-It

}
# Quiet folders: nothing to read, so this is the true idle cost. Then append with the file held open.
$codex = "$root\codex"; $claude = "$root\claude"; $day = "$codex\sessions\2026\01\01"; [void](New-Item -ItemType Directory -Force $day, "$claude\projects\x", "$claude\sessions")
$env:CODEX_HOME = $codex; $env:CLAUDE_CONFIG_DIR = $claude; $env:XDG_DATA_HOME = $root; $env:XDG_CACHE_HOME = $root
# Without a codex command on the path the account cannot be read, so session records are the only source.
$path = $env:PATH; $appdata = $env:APPDATA; $env:PATH = "$env:SystemRoot\System32"; $env:APPDATA = $root
$file = [IO.File]::Open("$day\rollout.jsonl", 'Create', 'Write', 'ReadWrite'); [void](Launch); Start-Sleep 8; $p.Refresh(); $c0 = $p.TotalProcessorTime.TotalMilliseconds; [void][P]::GetProcessIoCounters($p.Handle, [ref]$io0)
Start-Sleep 12; $p.Refresh(); $c1 = $p.TotalProcessorTime.TotalMilliseconds; [void][P]::GetProcessIoCounters($p.Handle, [ref]$io1)
"quiet                CPU {0:N1} ms in 12 s, {1} bytes written, {2}" -f ($c1-$c0), ($io1.WB-$io0.WB), (Mem)
$lat = foreach ($u in 11, 23, 37, 52, 68) {
  $now = [DateTimeOffset]::UtcNow; $row = '{"timestamp":"' + $now.ToString('yyyy-MM-ddTHH:mm:ss.fffZ') + '","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"codex","primary":{"used_percent":' + $u + ',"window_minutes":300,"resets_at":' + ($now.ToUnixTimeSeconds() + 9000) + '}}}}' + "`n"
  $b = [Text.Encoding]::UTF8.GetBytes($row); $sw = [Diagnostics.Stopwatch]::StartNew(); $file.Write($b, 0, $b.Length); $file.Flush()
  while ([P]::Title($h) -notmatch "session $(100-$u)%" -and $sw.ElapsedMilliseconds -lt 6000) { [Threading.Thread]::Sleep(5) }; $sw.ElapsedMilliseconds; Start-Sleep -Milliseconds 500 }
"append to display    $($lat -join ', ') ms (file kept open by the writer)"
$file.Close(); Close-It; $env:PATH = $path; $env:APPDATA = $appdata; Remove-Item Env:CODEX_HOME, Env:CLAUDE_CONFIG_DIR, Env:XDG_DATA_HOME, Env:XDG_CACHE_HOME; Remove-Item $root -Recurse -Force -ErrorAction SilentlyContinue
