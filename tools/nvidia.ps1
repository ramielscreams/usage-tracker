# Checks the NVIDIA part against the running debug build: a stand-in on this PC answers in NVIDIA's place,
# also refusing, failing and asking to wait. Then the views are used by mouse and keyboard. Own data folder,
# invented account; Claude and ChatGPT are switched off. Under a minute.
param([string]$Exe = "$PSScriptRoot\..\target\debug\usage-widget.exe")
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class N {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c,string t); [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h,StringBuilder s,int n); [DllImport("user32.dll")] public static extern int GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out RECT r); [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] public static extern IntPtr SetProcessDpiAwarenessContext(IntPtr c); [DllImport("kernel32.dll")] public static extern bool GetProcessIoCounters(IntPtr h,out IO c);
 public struct RECT { public int L,T,R,B; } public struct IO { public ulong RO,WO,OO,RB,WB,OB; }
 public static string Title(IntPtr h){ var s=new StringBuilder(400); GetWindowTextW(h,s,400); return s.ToString(); } }
'@
[void][N]::SetProcessDpiAwarenessContext([IntPtr](-4)); $Exe = (Resolve-Path $Exe).Path; $script:bad = 0
if ([N]::FindWindowW('UsageWidgetWindow', [NullString]::Value) -ne 0) { 'Quit the running widget first.'; exit 2 }
function Check($name, $ok, $info = '') { if (-not $ok) { $script:bad++ }; "{0}  {1} {2}" -f $(if ($ok) {'pass'} else {'FAIL'}), $name, $info }
function Launch { $script:p = Start-Process $Exe -PassThru; [void]$p.Handle; $t = [Diagnostics.Stopwatch]::StartNew(); do { Start-Sleep -Milliseconds 15; $script:h = [N]::FindWindowW('UsageWidgetWindow', [NullString]::Value) } until (($h -ne 0 -and [N]::IsWindowVisible($h)) -or $t.ElapsedMilliseconds -gt 5000) }
function Stop-It { [void][N]::PostMessageW($h, 0x10, [IntPtr]0, [IntPtr]0); $p.WaitForExit(4000) }
# Time until the window title, which changes together with the picture, matches. -1: never.
function Wait-For($text, $ms = 3000) { $t = [Diagnostics.Stopwatch]::StartNew(); while ([N]::Title($h) -notmatch $text) { if ($t.ElapsedMilliseconds -gt $ms) { return -1 }; Start-Sleep -Milliseconds 5 }; $t.ElapsedMilliseconds }
$root = Join-Path $env:TEMP "usage-widget-nvidia-$PID"; [void](New-Item -ItemType Directory -Force "$root\data"); $file = "$root\data\settings.json"; $fix = "$PSScriptRoot\..\tests\fixtures"
Add-Type -Path "$PSScriptRoot\standin.cs"; $nv = New-Object StandIn ([IO.File]::ReadAllText("$fix\nvidia-models.json")), ([IO.File]::ReadAllText("$fix\nvidia-functions.json"))
$env:USAGE_WIDGET_DATA = "$root\data"; $env:USAGE_WIDGET_NVIDIA = "http://127.0.0.1:$($nv.Port)"; $env:PATH = "$env:SystemRoot\System32"; $env:CODEX_HOME = "$root\codex"; $env:CLAUDE_CONFIG_DIR = "$root\claude"; $key = 'nvapi-sample-key-for-the-stand-in'
function Settings($extra = '') { [IO.File]::WriteAllText($file, "{`"claude`":false,`"codex`":false$extra}") }
function Refresh { [void][N]::PostMessageW($h, 0x111, [IntPtr]1, [IntPtr]0) }
function Asked { [Threading.Monitor]::Enter($nv.Log); try { @($nv.Log) } finally { [Threading.Monitor]::Exit($nv.Log) } }
function Caps { ((Get-Content $file -Raw | ConvertFrom-Json).last_nvidia.caps | ForEach-Object { "$($_.label) $($_.max)" }) -join ', ' }

$env:NVIDIA_API_KEY = ''; Settings; [IO.File]::WriteAllText("$root\data\nvidia-models.json", '{}'); Launch
Check 'without a key: says so' ((Wait-For 'NVIDIA: No API key') -ge 0); Check 'the old file made from other records is gone' (-not (Test-Path "$root\data\nvidia-models.json")); [void](Stop-It)
Check 'and only the public list was asked for' (-not (Asked | Where-Object { $_ -notlike '*integrate.api.nvidia.com/v1/models' })) "($((Asked).Count) request)"
$env:NVIDIA_API_KEY = $key; $nv.Log.Clear(); Launch; $t = Wait-For 'NVIDIA: use not reported'; Check 'with a key: account and limits are read' ($t -ge 0) "($t ms)"
Start-Sleep 1; $log = Asked; Check 'five requests' ($log.Count -eq 5); Check 'the key goes to the account and function services only' (@($log | Where-Object { $_ -like '*with key' -and $_ -notmatch ' /api\.(ngc|nvcf)\.nvidia\.com/' }).Count -eq 0 -and @($log -like '*with key').Count -eq 3)
Check 'nothing runs a model, no key in an address' (-not ($log -match 'completions|embeddings|pexec|invoke') -and -not ($log -match 'nvapi') -and @($log -like 'POST*').Count -eq 1)

Start-Sleep 2 # The widget settles its place 1.5 s after the start, which is not idling.
$io0 = New-Object N+IO; $io1 = New-Object N+IO; $p.Refresh(); $c0 = $p.TotalProcessorTime.TotalMilliseconds; [void][N]::GetProcessIoCounters($p.Handle, [ref]$io0)
Start-Sleep 10; $p.Refresh(); [void][N]::GetProcessIoCounters($p.Handle, [ref]$io1); $cpu = $p.TotalProcessorTime.TotalMilliseconds - $c0
Check 'idle: next to no processor time, nothing written or asked' ($cpu -le 50 -and $io1.WB -eq $io0.WB -and (Asked).Count -eq 5) ("({0:N0} ms in 10 s, {1} bytes)" -f $cpu, ($io1.WB - $io0.WB))

# Views, by the messages the mouse, keyboard and menu send.
function Click($x, $y) { $d = [N]::GetDpiForWindow($h) / 96.0; $l = [IntPtr]([int](($x + 12) * $d) + ([int](($y + 12) * $d) -shl 16)); [void][N]::PostMessageW($h, 0x201, [IntPtr]1, $l); [void][N]::PostMessageW($h, 0x202, [IntPtr]0, $l); Start-Sleep -Milliseconds 200 }
function Height { $r = New-Object N+RECT; [void][N]::GetWindowRect($h, [ref]$r); [math]::Round(($r.B - $r.T) / ([N]::GetDpiForWindow($h) / 96.0)) - 24 }
function Key($k) { [void][N]::PostMessageW($h, 0x100, [IntPtr]$k, [IntPtr]0); Start-Sleep -Milliseconds 120 }
function Enter-Text($text) { foreach ($c in $text.ToCharArray()) { [void][N]::PostMessageW($h, 0x102, [IntPtr][int]$c, [IntPtr]0) }; Start-Sleep -Milliseconds 200 }
function Favourites { (Get-Content $file -Raw | ConvertFrom-Json).favourites }
$main = Height; $open = foreach ($y in 37, 86, 135) { Click 100 $y; Height; Click 100 $y; Height }
Check 'a click on Claude, ChatGPT or NVIDIA does the same' ($open[0] -gt $main -and $open[0] -eq $open[2] -and $open[0] -eq $open[4] -and -not ($open[1, 3, 5] -ne $main)) "($($open -join ', '))"
[void][N]::PostMessageW($h, 0x111, [IntPtr]3, [IntPtr]0); Start-Sleep -Milliseconds 300; Check 'the menu opens the model list' ((Height) -eq 416); Click 25 128; $one = @(Favourites); Check 'the star marks a favourite' ($one.Count -eq 1) "($one)"
Click 100 56; Enter-Text 'STARCODER'; Click 25 128; $two = @(Favourites); Check 'search finds a model, whatever the case' ($two[1] -like '*starcoder*') "($($two[1]))"
Key 0x1B; Click 200 268; foreach ($k in 0x28, 0x22, 0x23, 0x24, 0x21, 0x26) { Key $k }; foreach ($d in -120, 40, 32000, -32000) { [void][N]::PostMessageW($h, 0x20A, [IntPtr]($d -shl 16), [IntPtr]0) }; Start-Sleep -Milliseconds 200
Check 'scrolling by keys and wheel' (-not $p.HasExited -and (Height) -eq 416); Key 0x1B; Check 'Escape returns' ((Height) -eq $main) "($(Height))"
Check 'exits when asked' (Stop-It); Check 'the published limits are kept' ((Caps) -eq 'Daily 10000, Minute 40') "($(Caps))"
$text = (Get-ChildItem "$root\data" -File | Get-Content -Raw) -join ''; Check 'no key, name or address on disk' ($text -notmatch 'nvapi|sample-key|example\.com|"sample"')

# Trouble, and the way back. A failed read may be repeated at once, a successful one after ten seconds.
$nv.Mode = 'refused'; Launch; Check 'a refused key is reported' ((Wait-For 'NVIDIA: Key refused') -ge 0); [void](Stop-It); Check 'and the last limits stay' ((Caps) -eq 'Daily 10000, Minute 40'); Launch; [void](Wait-For 'Key refused')
foreach ($m in 'error', 'broken', 'offline', 'redirect', 'nolimits') { $nv.Mode = $m; Refresh; Check "$m`: reported" ((Wait-For 'NVIDIA: Unavailable' 6000) -ge 0); $nv.Mode = 'refused'; Refresh; [void](Wait-For 'Key refused') }
Check 'a redirect is not followed' (-not ((Asked) -match 'elsewhere'))
$nv.Limits = [StandIn]::Copy('Up to 60 rpm', '12,500 requests per day'); $nv.Mode = 'ok'; Refresh; $t = Wait-For 'NVIDIA: use not reported'; Check 'recovers' ($t -ge 0) "($t ms)"; [void](Stop-It); Check 'and takes over changed limits' ((Caps) -eq 'Daily 12500, Minute 60') "($(Caps))"
$nv.Mode = 'wait'; Launch; Check 'asked to wait: reported' ((Wait-For 'NVIDIA: Asked to wait') -ge 0); $nv.Log.Clear(); $nv.Mode = 'ok'; Refresh; Refresh; Start-Sleep 2; Check 'and obeyed, even when refreshed by hand' ((Asked).Count -eq 0); [void](Stop-It)
Settings ',"nvidia":false'; Launch; Check 'switched off' ((Wait-For 'NVIDIA: Off') -ge 0); Start-Sleep 1; Check 'and asks nothing' ((Asked).Count -eq 0); [void](Stop-It)
$nv.Stop(); Remove-Item -LiteralPath $root -Recurse -Force; "$(if ($bad) { "$bad failed" } else { 'all passed' })"; exit $bad
