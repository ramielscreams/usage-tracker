# Checks the NVIDIA part against the running program: a stand-in for OpenCode writes to its own database
# while the widget reads it, then the pages are used by mouse and keyboard. Own data folders, invented
# figures; Claude and ChatGPT are switched off. About a minute.
param([string]$Exe = "$PSScriptRoot\..\target\release\usage-widget.exe")
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class N {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c,string t); [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h,StringBuilder s,int n); [DllImport("user32.dll")] public static extern int GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out RECT r); [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] public static extern IntPtr SetProcessDpiAwarenessContext(IntPtr c); [DllImport("kernel32.dll")] public static extern bool GetProcessIoCounters(IntPtr h,out IO c);
 [DllImport("winsqlite3.dll",CharSet=CharSet.Ansi)] static extern int sqlite3_open(string f,out IntPtr db); [DllImport("winsqlite3.dll")] public static extern int sqlite3_close(IntPtr db);
 [DllImport("winsqlite3.dll",CharSet=CharSet.Ansi)] static extern int sqlite3_exec(IntPtr db,string q,IntPtr a,IntPtr b,IntPtr c);
 public struct RECT { public int L,T,R,B; } public struct IO { public ulong RO,WO,OO,RB,WB,OB; }
 public static string Title(IntPtr h){ var s=new StringBuilder(400); GetWindowTextW(h,s,400); return s.ToString(); }
 public static IntPtr Open(string f){ IntPtr d; sqlite3_open(f,out d); return d; } public static int Sql(IntPtr d,string q){ return sqlite3_exec(d,q,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero); } }
'@
[void][N]::SetProcessDpiAwarenessContext([IntPtr](-4)); $Exe = (Resolve-Path $Exe).Path; $script:bad = 0
if ([N]::FindWindowW('UsageWidgetWindow', [NullString]::Value) -ne 0) { 'Quit the running widget first.'; exit 2 }
function Check($name, $ok, $info = '') { if (-not $ok) { $script:bad++ }; "{0}  {1} {2}" -f $(if ($ok) {'pass'} else {'FAIL'}), $name, $info }
function Launch { $script:p = Start-Process $Exe -PassThru; [void]$p.Handle; $t = [Diagnostics.Stopwatch]::StartNew(); do { Start-Sleep -Milliseconds 15; $script:h = [N]::FindWindowW('UsageWidgetWindow', [NullString]::Value) } until (($h -ne 0 -and [N]::IsWindowVisible($h)) -or $t.ElapsedMilliseconds -gt 5000) }
function Stop-It { [void][N]::PostMessageW($h, 0x10, [IntPtr]0, [IntPtr]0); $p.WaitForExit(4000) }
# Time until the window title, which changes together with the picture, matches. -1: never.
function Wait-For($text, $ms = 3000) { $t = [Diagnostics.Stopwatch]::StartNew(); while ([N]::Title($h) -notmatch $text) { if ($t.ElapsedMilliseconds -gt $ms) { return -1 }; Start-Sleep -Milliseconds 5 }; $t.ElapsedMilliseconds }
function Now { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
function Put($id, $in, $model = 'nvidia/nemotron-3-ultra-550b-a55b', $rest = '', $prov = 'nvidia') { $at = Now; $end = if ($rest) { $rest } else { '"completed":' + $at + '},"tokens":{"input":' + $in + ',"output":0,"reasoning":0,"cache":{"read":0,"write":0}}' }
  [N]::Sql($db, "INSERT OR REPLACE INTO session_message VALUES('$id','s','assistant',0,$at,$at,'{`"model`":{`"providerID`":`"$prov`",`"id`":`"$model`"},`"time`":{`"created`":$at,$end}')") }
$root = Join-Path $env:TEMP "usage-widget-nvidia-$PID"; $oc = "$root\share\opencode"; $file = "$oc\opencode.db"
[void](New-Item -ItemType Directory -Force $oc, "$root\cache\opencode", "$root\data"); Copy-Item "$PSScriptRoot\..\tests\fixtures\opencode-models.json" "$root\cache\opencode\models.json"
$env:USAGE_WIDGET_DATA = "$root\data"; $env:XDG_DATA_HOME = "$root\share"; $env:XDG_CACHE_HOME = "$root\cache"; $env:CODEX_HOME = "$root\codex"; $env:CLAUDE_CONFIG_DIR = "$root\claude"
function Settings($extra = '') { [IO.File]::WriteAllText("$root\data\settings.json", "{`"claude`":false,`"codex`":false$extra}") }
$schema = 'PRAGMA journal_mode=WAL; CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INT, time_created INT, time_updated INT, data TEXT); CREATE INDEX t ON session_message(time_created); CREATE TABLE session_v2(id TEXT PRIMARY KEY, time_busy INT, time_idle INT);'

Settings; Launch; Check 'without OpenCode: says so' ((Wait-For 'NVIDIA: No OpenCode data') -ge 0)
$db = [N]::Open($file); [void][N]::Sql($db, $schema); [void](Put a 111000)
Check 'OpenCode used for the first time' ((Wait-For 'NVIDIA: 111K') -ge 0) "($([N]::Title($h) -replace '.*NVIDIA', 'NVIDIA'))"
$lat = foreach ($i in 1..5) { [void](Put "l$i" 100000); $t = Wait-For ("NVIDIA: {0}K" -f (111 + 100 * $i)); $t; Start-Sleep -Milliseconds 700 }
Check 'a request is shown within two seconds, database kept open' (-not ($lat -lt 0) -and ($lat | Measure-Object -Maximum).Maximum -lt 2000) "($($lat -join ', ') ms)"
[void](Put open 0 'nvidia/nemotron-3-ultra-550b-a55b' '"x":1}'); Start-Sleep 1; [void](Put open 39000); Check 'a running request is completed, not doubled' ((Wait-For 'NVIDIA: 650K') -ge 0)
[void](Put free 500000 'nemotron-3-ultra-free' '' 'opencode'); [void](Put ol 500000 'nemotron' '' 'ollama'); [void](Put new 50000 'someone/never-seen-9b')
Check 'an unknown model counts, other hosts do not' ((Wait-For 'NVIDIA: 700K') -ge 0); Start-Sleep 1; Check 'and stays right' ([N]::Title($h) -match 'NVIDIA: 700K')
[void][N]::Sql($db, 'PRAGMA wal_checkpoint(RESTART)'); [void](Put cp 100000); Check 'after a checkpoint' ((Wait-For 'NVIDIA: 800K') -ge 0)
[void][N]::Sql($db, 'BEGIN EXCLUSIVE'); [void](Put tx 100000); Start-Sleep -Milliseconds 1500; Check 'an open transaction is not read' ([N]::Title($h) -match 'NVIDIA: 800K')
[void][N]::Sql($db, 'COMMIT'); Check 'and is read when it ends' ((Wait-For 'NVIDIA: 900K') -ge 0)
$w = [Diagnostics.Stopwatch]::StartNew(); $rc = [N]::Sql($db, 'BEGIN IMMEDIATE; COMMIT; PRAGMA wal_checkpoint(TRUNCATE)'); Check 'OpenCode is not held up by the reader' ($rc -eq 0 -and $w.ElapsedMilliseconds -lt 100) "($($w.ElapsedMilliseconds) ms)"

# Idle with the database open.
Start-Sleep 1; $io0 = New-Object N+IO; $io1 = New-Object N+IO; $p.Refresh(); $c0 = $p.TotalProcessorTime.TotalMilliseconds; [void][N]::GetProcessIoCounters($p.Handle, [ref]$io0)
Start-Sleep 10; $p.Refresh(); [void][N]::GetProcessIoCounters($p.Handle, [ref]$io1); $cpu = $p.TotalProcessorTime.TotalMilliseconds - $c0
Check 'idle: next to no processor time, nothing written' ($cpu -le 50 -and $io1.WB -eq $io0.WB) ("({0:N0} ms in 10 s, {1} bytes)" -f $cpu, ($io1.WB - $io0.WB))

# Pages, by the messages the mouse and keyboard send.
function Click($x, $y) { $d = [N]::GetDpiForWindow($h) / 96.0; $l = [IntPtr]([int](($x + 12) * $d) + ([int](($y + 12) * $d) -shl 16)); [void][N]::PostMessageW($h, 0x201, [IntPtr]1, $l); [void][N]::PostMessageW($h, 0x202, [IntPtr]0, $l); Start-Sleep -Milliseconds 200 }
function Height { $r = New-Object N+RECT; [void][N]::GetWindowRect($h, [ref]$r); [math]::Round(($r.B - $r.T) / ([N]::GetDpiForWindow($h) / 96.0)) - 24 }
function Key($k) { [void][N]::PostMessageW($h, 0x100, [IntPtr]$k, [IntPtr]0); Start-Sleep -Milliseconds 120 }
function Favourites { (Get-Content "$root\data\settings.json" -Raw | ConvertFrom-Json).favourites }
Start-Sleep 2; $main = Height; Click 100 140; $usage = Height; Check 'a click on NVIDIA opens its page' ($usage -gt $main) "($main to $usage)"
Click 300 56; Check 'the model list opens' ((Height) -eq 448); Click 25 160; $one = @(Favourites); Check 'the star marks a favourite' ($one.Count -eq 1) "($one)"
Click 100 88; foreach ($c in 'STARCODER'.ToCharArray()) { [void][N]::PostMessageW($h, 0x102, [IntPtr][int]$c, [IntPtr]0) }; Start-Sleep -Milliseconds 200; Click 25 160; $two = @(Favourites); Check 'search finds a model, whatever the case' ($two[1] -like '*starcoder*') "($($two[1]))"
Key 0x1B; Click 200 300; foreach ($k in 0x28, 0x22, 0x23, 0x24, 0x21, 0x26) { Key $k }; foreach ($d in -120, 40, 32000, -32000) { [void][N]::PostMessageW($h, 0x20A, [IntPtr]($d -shl 16), [IntPtr]0) }; Start-Sleep -Milliseconds 200
Check 'scrolling by keys and wheel' (-not $p.HasExited -and (Height) -eq 448); Key 0x1B; Check 'Escape returns' ((Height) -eq $main) "($(Height))"
Click 0 0; Check 'a click elsewhere opens the details' ((Height) -gt $main); Click 0 0; Check 'and closes them' ((Height) -eq $main)

# OpenCode closes, starts again, and its database is replaced.
[void](Put z 50000); [void](Wait-For 'NVIDIA: 950K'); [void][N]::sqlite3_close($db); Start-Sleep 1
Check 'OpenCode closed: figures stay, no files of ours in its folder' ([N]::Title($h) -match 'NVIDIA: 950K' -and @(Get-ChildItem $oc).Count -eq 1) "($((Get-ChildItem $oc).Name -join ', '))"
Check 'exits when asked' (Stop-It); Launch; Check 'figures are back after a restart' ((Wait-For 'NVIDIA: 950K') -ge 0); Check 'favourites too' (@(Favourites).Count -eq 2)
Check 'still no files of ours in its folder' (@(Get-ChildItem $oc).Count -eq 1); $db = [N]::Open($file); [void](Put y 40000); Check 'OpenCode started again' ((Wait-For 'NVIDIA: 990K') -ge 0)
$b = Get-Date; [void][N]::Sql($db, 'ALTER TABLE session_message RENAME COLUMN time_created TO made'); Check 'an unknown layout is reported, not shown as zero' ((Wait-For 'NVIDIA: Unreadable') -ge 0)
[void][N]::Sql($db, 'ALTER TABLE session_message RENAME COLUMN made TO time_created'); [void](Put x 1000); Check 'and recovers' ((Wait-For 'NVIDIA: 991K') -ge 0)
[void](Stop-It); [void][N]::sqlite3_close($db); Settings ',"nvidia":false'; Launch; Check 'switched off' ((Wait-For 'NVIDIA: Off') -ge 0); [void](Stop-It)
Remove-Item -LiteralPath $root -Recurse -Force; "$(if ($bad) { "$bad failed" } else { 'all passed' })"; exit $bad
