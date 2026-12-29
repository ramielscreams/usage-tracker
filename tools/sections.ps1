# Checks the ChatGPT and Codex sections against the running debug build: one source for both, separate
# visibility, plans without a shared allowance, and settings of older versions. A stand-in answers for
# codex.exe, with invented figures, and counts its starts. Own data folder. Under a minute.
param([string]$Exe = "$PSScriptRoot\..\target\debug\usage-widget.exe")
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class S {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c,string t); [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h,StringBuilder s,int n); [DllImport("user32.dll")] public static extern int GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out RECT r); [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l); [DllImport("user32.dll")] public static extern IntPtr SetProcessDpiAwarenessContext(IntPtr c);
 struct RECT { public int L,T,R,B; }
 public static string Title(IntPtr h){ var s=new StringBuilder(400); GetWindowTextW(h,s,400); return s.ToString(); }
 public static string Card(IntPtr h){ RECT r; GetWindowRect(h,out r); double d=GetDpiForWindow(h)/96.0; return Math.Round((r.R-r.L)/d-24)+"x"+Math.Round((r.B-r.T)/d-24); } }
'@
[void][S]::SetProcessDpiAwarenessContext([IntPtr](-4)); $Exe = (Resolve-Path $Exe).Path; $script:bad = 0
if ([S]::FindWindowW('UsageWidgetWindow', [NullString]::Value) -ne 0) { 'Quit the running widget first.'; exit 2 }
function Check($name, $ok, $info = '') { if (-not $ok) { $script:bad++ }; "{0}  {1} {2}" -f $(if ($ok) {'pass'} else {'FAIL'}), $name, $info }
function Launch { $script:p = Start-Process $Exe -PassThru; [void]$p.Handle; $t = [Diagnostics.Stopwatch]::StartNew(); do { Start-Sleep -Milliseconds 15; $script:h = [S]::FindWindowW('UsageWidgetWindow', [NullString]::Value) } until (($h -ne 0 -and [S]::IsWindowVisible($h)) -or $t.ElapsedMilliseconds -gt 9000) }
function Stop-It { [void][S]::PostMessageW($h, 0x10, [IntPtr]0, [IntPtr]0); [void]$p.WaitForExit(9000) }
function Choose($id) { [void][S]::PostMessageW($h, 0x111, [IntPtr]$id, [IntPtr]0); Start-Sleep -Milliseconds 500 }
function Wait-For($text, $ms = 15000) { $t = [Diagnostics.Stopwatch]::StartNew(); while ([S]::Title($h) -notmatch $text) { if ($t.ElapsedMilliseconds -gt $ms) { return $false }; Start-Sleep -Milliseconds 10 }; $true }
$root = Join-Path $env:TEMP "usage-widget-sections-$PID"; $now = [DateTimeOffset]::UtcNow; $logs = "$root\codex\sessions\$((Get-Date).ToString('yyyy\\MM\\dd'))"; $file = "$root\data\settings.json"
[void](New-Item -ItemType Directory -Force "$root\bin", "$root\data", $logs)
Add-Type -OutputAssembly "$root\bin\codex.exe" -OutputType ConsoleApplication -TypeDefinition @'
using System; using System.IO; class Codex { static void Main() { string d=AppDomain.CurrentDomain.BaseDirectory, l; File.AppendAllText(d+"starts","x"); while ((l = Console.ReadLine()) != null) {
 if (l.Contains("rateLimits/read")) Console.WriteLine("{\"id\":2,\"result\":"+File.ReadAllText(d+"limits")+"}"); else if (l.Contains("usage/read")) Console.WriteLine("{\"id\":3,\"result\":{\"dailyUsageBuckets\":[{\"startDate\":\"2026-01-01\",\"tokens\":5}]}}");
 else if (l.Contains("model/list")) Console.WriteLine("{\"id\":4,\"error\":{\"code\":-32600}}"); else if (l.Contains("config/read")) Console.WriteLine("{\"id\":5,\"error\":{\"code\":-32600}}");
 else if (l.Contains("account/read")) Console.WriteLine("{\"id\":1,\"result\":{\"account\":{\"type\":\"chatgpt\",\"planType\":\""+File.ReadAllText(d+"plan")+"\"}}}"); else if (l.Contains("\"initialize\"")) Console.WriteLine("{\"id\":0,\"result\":{}}"); } } }
'@
function Starts { if (Test-Path "$root\bin\starts") { (Get-Item "$root\bin\starts").Length } else { 0 } }
$r1 = $now.AddMinutes(200).ToUnixTimeSeconds(); $r2 = $now.AddDays(4).ToUnixTimeSeconds()
[IO.File]::WriteAllText("$root\bin\plan", 'plus'); [IO.File]::WriteAllText("$root\bin\limits", "{`"rateLimits`":{`"limitId`":`"codex`",`"primary`":{`"usedPercent`":24,`"windowDurationMins`":300,`"resetsAt`":$r1},`"secondary`":{`"usedPercent`":92,`"windowDurationMins`":10080,`"resetsAt`":$r2}}}")
$env:USAGE_WIDGET_DATA = "$root\data"; $env:USERPROFILE = $root; $env:APPDATA = $root; $env:CODEX_HOME = "$root\codex"; $env:CLAUDE_CONFIG_DIR = "$root\claude"; $env:PATH = "$root\bin;$env:SystemRoot\System32"

# As version 1.2.0 left them, NVIDIA fields included.
[IO.File]::WriteAllText($file, '{"size":"Medium","appearance":"Dark","topmost":false,"locked":true,"notifications":false,"claude":true,"codex":true,"nvidia":true,"favourites":["a/b"],"position":[300,200],"alerted":{},"last_openai":{"status":"Ok","unverified_since":null,"plan":"Plus","account":null,"limits":[],"caps":[],"extra":[],"split":[],"credits":null,"account_day":null,"synced_at":null},"last_nvidia":{"status":"NoKey","caps":[{"label":"Daily","max":1,"at":1}]}}')
Launch; Check 'both sections show the shared allowance' (Wait-For 'ChatGPT and Codex left: session 76%, weekly 8%') "($([S]::Title($h)))"
Check 'one query for both' ((Starts) -eq 1) "($(Starts))"; Check 'three columns' ([S]::Card($h) -eq '564x172') "($([S]::Card($h)))"
Check 'no connection, network or database library of its own' (-not (Get-NetTCPConnection -OwningProcess $p.Id -ErrorAction SilentlyContinue) -and -not ((Get-Process -Id $p.Id).Modules.ModuleName -match 'winhttp|wininet|sqlite'))
Choose 41; Check 'ChatGPT hidden: Codex keeps its figures' ([S]::Title($h) -match '\. Codex left: session 76%' -and [S]::Card($h) -eq '380x172') "($([S]::Card($h)))"
Choose 41; Choose 42; Check 'Codex hidden: ChatGPT keeps its figures' ([S]::Title($h) -match '\. ChatGPT left: session 76%' -and [S]::Card($h) -eq '380x172')
Check 'hiding one did not ask again' ((Starts) -eq 1) "($(Starts))"
Choose 41; Check 'both hidden: Claude alone' ([S]::Title($h) -notmatch 'ChatGPT|Codex' -and [S]::Card($h) -eq '196x172') "($([S]::Card($h)))"
Choose 40; Check 'everything off: three sections, marked off' ([S]::Card($h) -eq '564x172' -and [S]::Title($h) -match 'Claude: Off') "($([S]::Title($h)))"
Choose 40; Choose 41; Choose 42; Check 'shown again: asked once more' ((Wait-For 'ChatGPT and Codex left: session 76%') -and (Starts) -eq 2) "($(Starts))"
foreach ($c in @(10, '260x180', 'small'), @(12, '564x380', 'large'), @(11, '564x172', 'medium')) { Choose $c[0]; Check "size $($c[2])" ([S]::Card($h) -eq $c[1]) "($([S]::Card($h)))" }

# Two sessions at once: the newest answer from OpenAI counts for both sections.
$row = { param($used, $sec) '{"timestamp":"' + [DateTimeOffset]::UtcNow.AddSeconds($sec).ToString('yyyy-MM-ddTHH:mm:ss.fffZ') + '","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"codex","primary":{"used_percent":' + $used + ',"window_minutes":300,"resets_at":' + $r1 + '},"secondary":{"used_percent":93.0,"window_minutes":10080,"resets_at":' + $r2 + '}}}}' + "`n" }
[IO.File]::WriteAllText("$logs\rollout-a.jsonl", (& $row 31.0 1)); [IO.File]::WriteAllText("$logs\rollout-b.jsonl", (& $row 30.0 0))
Check 'work in two sessions updates both' (Wait-For 'ChatGPT and Codex left: session 69%, weekly 7%') "($([S]::Title($h)))"
Stop-It; $j = Get-Content $file -Raw; $s = $j | ConvertFrom-Json
Check 'older settings kept' ($s.appearance -eq 'Dark' -and $s.locked -and "$($s.position)" -eq '300 200'); Check 'no NVIDIA fields left' ($j -notmatch 'nvidia|favourites|caps')
Check 'one warning for the shared allowance' ("$($s.alerted.PSObject.Properties.Name)" -eq 'ChatGPT/Weekly' -and $s.alerted.'ChatGPT/Weekly'.level -eq 90) "($($s.alerted.PSObject.Properties.Name))"

[IO.File]::WriteAllText("$root\bin\plan", 'free'); Remove-Item $file, "$logs\*"; Launch
Check 'plan without a shared allowance: Codex only' (Wait-For '\. Codex left: session 76%, weekly 8%\. ChatGPT: Not reported') "($([S]::Title($h)))"; Stop-It
Check 'exits' $p.HasExited; Remove-Item -LiteralPath $root -Recurse -Force; "$(if ($bad) { "$bad failed" } else { 'all passed' })"; exit $bad
