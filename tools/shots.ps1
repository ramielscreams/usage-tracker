# Screenshots of the running widget over a plain painted backdrop, so nothing else on screen is
# captured. Uses its own data folder; the user's widget settings are not touched.
# All figures are invented: stand-ins for the claude and codex commands answer instead of the real ones,
# the session logs are samples, and so is the NVIDIA account, so a published picture never shows anyone's.
# Only the list of models is real: it is public.
param([string]$Exe = "$PSScriptRoot\..\target\debug\usage-widget.exe", [string]$Out = "$PSScriptRoot\..\docs\screenshots",
      [string[]]$Sizes = @('Small','Medium','Large'), [string[]]$Themes = @('Light','Dark'), [ValidateSet('Main','Details','Models')][string]$Page = 'Main', [int]$FirstWait = 4500,
      [string]$Search = '', [switch]$Open, [ValidateSet('Normal','Refused','NoKey')][string]$Case = 'Normal',
      [string]$Data = "$env:TEMP\usage-widget-shots")
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class U {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c,string t);
 [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int t,uint f);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out RECT r); [DllImport("user32.dll")] public static extern int GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] public static extern IntPtr SetProcessDpiAwarenessContext(IntPtr c);
 public struct RECT { public int L,T,R,B; } }
'@
[void][U]::SetProcessDpiAwarenessContext([IntPtr](-4))
$out = (New-Item -ItemType Directory -Force $Out).FullName; Remove-Item $Data -Recurse -Force -ErrorAction SilentlyContinue; [void](New-Item -ItemType Directory -Force $Data); $env:USAGE_WIDGET_DATA = $Data

$bin = "$Data\bin"; $now = [DateTimeOffset]::UtcNow; $day = Get-Date; $logs = "$Data\codex\sessions\$($day.ToString('yyyy\\MM\\dd'))"
[void](New-Item -ItemType Directory -Force $bin, "$Data\claude\projects\sample", "$Data\claude\sessions", $logs)
$five = $now.AddMinutes(134); $week = $now.AddHours(77); $five2 = $now.AddMinutes(221); $week2 = $now.AddHours(101)
$claude = '{"subscription_type":"pro","rate_limits_available":true,"rate_limits":{"extra_usage":{"is_enabled":false},"limits":[{"kind":"session","percent":38,"resets_at":"' + $five.ToString('o') + '"},{"kind":"weekly_all","percent":57,"resets_at":"' + $week.ToString('o') + '"}],"seven_day_breakdown":{"rows":[{"key":"claude_code","display_name":"Claude Code","percent_of_limit":41},{"key":"chat","display_name":"Chats","percent_of_limit":12},{"key":"cowork","display_name":"Cowork","percent_of_limit":4}]}}}'
$codex = '{"rateLimits":{"limitId":"codex","primary":{"usedPercent":24,"windowDurationMins":300,"resetsAt":' + $five2.ToUnixTimeSeconds() + '},"secondary":{"usedPercent":82,"windowDurationMins":10080,"resetsAt":' + $week2.ToUnixTimeSeconds() + '},"credits":{"hasCredits":false,"unlimited":false,"balance":"0"},"planType":"plus"}}'
$usage = '{"dailyUsageBuckets":[{"startDate":"' + $day.AddDays(-1).ToString('yyyy-MM-dd') + '","tokens":3200000}]}'
$quote = { param($t) '"' + $t.Replace('\', '\\').Replace('"', '\"') + '"' }
Add-Type -OutputAssembly "$bin\claude.exe" -OutputType ConsoleApplication -TypeDefinition (@'
using System; class Sample { static void Main() { string l; while ((l = Console.ReadLine()) != null) {
 if (l.Contains("get_usage")) Console.WriteLine("{\"response\":{\"request_id\":\"usage\",\"subtype\":\"success\",\"response\":" + CLAUDE + "}}");
 else if (l.Contains("control_request")) Console.WriteLine("{\"response\":{\"request_id\":\"init\",\"subtype\":\"success\",\"response\":{}}}");
 else if (l.Contains("rateLimits/read")) Console.WriteLine("{\"id\":2,\"result\":" + CODEX + "}");
 else if (l.Contains("usage/read")) Console.WriteLine("{\"id\":3,\"result\":" + USAGE + "}");
 else if (l.Contains("account/read")) Console.WriteLine("{\"id\":1,\"result\":{\"account\":{\"type\":\"chatgpt\",\"planType\":\"plus\"}}}");
 else if (l.Contains("\"initialize\"")) Console.WriteLine("{\"id\":0,\"result\":{}}"); } } }
'@.Replace('CLAUDE', (& $quote $claude)).Replace('CODEX', (& $quote $codex)).Replace('USAGE', (& $quote $usage)))
Copy-Item "$bin\claude.exe" "$bin\codex.exe"; $at = $now.AddMinutes(-2).ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
[IO.File]::WriteAllText("$Data\claude\projects\sample\sample.jsonl", '{"type":"assistant","isSidechain":false,"timestamp":"' + $at + '","sessionId":"sample","message":{"id":"m1","model":"claude-opus-5-6","usage":{"input_tokens":120000,"output_tokens":45000,"cache_read_input_tokens":2400000,"cache_creation_input_tokens":0}}}' + "`n" + '{"type":"assistant","isSidechain":false,"timestamp":"' + $at + '","sessionId":"sample","message":{"id":"m2","model":"claude-opus-5-6","usage":{"input_tokens":2000,"output_tokens":900,"cache_read_input_tokens":84000,"cache_creation_input_tokens":0}}}' + "`n")
[IO.File]::WriteAllText("$logs\rollout-sample.jsonl", '{"timestamp":"' + $at + '","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":640000,"cached_input_tokens":520000,"output_tokens":18000},"last_token_usage":{"input_tokens":64000,"cached_input_tokens":0,"output_tokens":2000},"model_context_window":258400}}}' + "`n")
# NVIDIA: a stand-in answers with its real public lists and an invented account. Needs the debug build.
Add-Type -Path "$PSScriptRoot\standin.cs"; $fix = "$PSScriptRoot\..\tests\fixtures"
$nv = New-Object StandIn ([IO.File]::ReadAllText("$fix\nvidia-models.json")), ([IO.File]::ReadAllText("$fix\nvidia-functions.json")); if ($Case -eq 'Refused') { $nv.Mode = 'refused' }
$env:USAGE_WIDGET_NVIDIA = "http://127.0.0.1:$($nv.Port)"; $env:NVIDIA_API_KEY = if ($Case -eq 'NoKey') { '' } else { 'nvapi-sample-key-for-the-stand-in' }
# The widget looks for the commands in the user's profile first, then in APPDATA and on the path.
$env:USERPROFILE = $Data; $env:APPDATA = $Data; $env:CLAUDE_CONFIG_DIR = "$Data\claude"; $env:CODEX_HOME = "$Data\codex"; $env:PATH = "$bin;$env:SystemRoot\System32"

$form = New-Object Windows.Forms.Form -Property @{ FormBorderStyle='None'; StartPosition='Manual'; ShowInTaskbar=$false; TopMost=$true; BackgroundImageLayout='Stretch'; AutoScaleMode='None' }
$wa = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $form.Bounds = $wa
$bg = New-Object Drawing.Bitmap $form.Width, $form.Height; $g = [Drawing.Graphics]::FromImage($bg); $g.SmoothingMode = 'AntiAlias'
$g.FillRectangle((New-Object Drawing.Drawing2D.LinearGradientBrush $form.ClientRectangle, ([Drawing.Color]::FromArgb(38,86,160)), ([Drawing.Color]::FromArgb(236,150,120)), 40), 0, 0, $bg.Width, $bg.Height)
foreach ($e in @(@(250,60,260,120,190,220),@(40,200,220,250,200,120),@(330,280,240,150,90,190))) { $g.FillEllipse((New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb($e[3],$e[4],$e[5]))), $e[0], $e[1], $e[2], $e[2]) }
$g.Dispose(); $bg.Save("$Data\backdrop.png"); $env:USAGE_WIDGET_WALLPAPER = "$Data\backdrop.png"
# Only the corner used for captures is covered, so the rest of the screen stays usable.
$form.BackgroundImageLayout = 'None'; $form.BackgroundImage = $bg; $form.Size = New-Object Drawing.Size 640, 700; $form.Show()
$pad = 28; $first = $true
foreach ($s in $Sizes) { foreach ($t in $Themes) {
  $f = "$Data\settings.json"; $j = if (Test-Path $f) { Get-Content $f -Raw | ConvertFrom-Json } else { [pscustomobject]@{} }
  foreach ($kv in @{size=$s;appearance=$t;topmost=$true;notifications=$false;position=@(($wa.X+60),($wa.Y+60))}.GetEnumerator()) { $j | Add-Member -Force $kv.Key $kv.Value }
  [IO.File]::WriteAllText($f, ($j | ConvertTo-Json -Depth 12))
  $p = Start-Process $Exe -PassThru; $end = (Get-Date).AddSeconds(5); do { Start-Sleep -Milliseconds 50; $h = [U]::FindWindowW('UsageWidgetWindow',[NullString]::Value) } while ($h -eq 0 -and (Get-Date) -lt $end)
  if ($h -eq 0) { "no window ($s $t), exited=$($p.HasExited) code=$($p.ExitCode)"; continue }
  $wait = if ($first) { $FirstWait } else { 3500 }; $first = $false
  $end = (Get-Date).AddMilliseconds($wait); while ((Get-Date) -lt $end) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 30 }
  [void][U]::SetWindowPos($h,[IntPtr](-1),0,0,0,0,0x13); Start-Sleep -Milliseconds 150
  # Places in the card, whose shadow is 12 wide.
  $r = New-Object U+RECT; [void][U]::GetWindowRect($h,[ref]$r); $dpi = [U]::GetDpiForWindow($h) / 96.0
  function Click($x, $y) { $l = [IntPtr]([int](($x + 12) * $dpi) + ([int](($y + 12) * $dpi) -shl 16)); [void][U]::PostMessageW($h,0x201,[IntPtr]1,$l); [void][U]::PostMessageW($h,0x202,[IntPtr]0,$l); Start-Sleep -Milliseconds 400 }
  if ($Page -eq 'Details') { Click 0 0 }
  if ($Page -eq 'Models') { [void][U]::PostMessageW($h,0x111,[IntPtr]3,[IntPtr]0); Start-Sleep -Milliseconds 400; foreach ($c in $Search.ToCharArray()) { if ($c -eq $Search[0]) { Click 100 56 }; [void][U]::PostMessageW($h,0x102,[IntPtr][int]$c,[IntPtr]0) }; if ($Open) { Click 200 130 }; Start-Sleep -Milliseconds 200 }
  $r = New-Object U+RECT; [void][U]::GetWindowRect($h,[ref]$r); $b = New-Object Drawing.Bitmap ($r.R-$r.L+2*$pad), ($r.B-$r.T+2*$pad)
  $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($r.L-$pad, $r.T-$pad, 0, 0, $b.Size); $name = "$($s.ToLower())-$($t.ToLower())$(if($Page -ne 'Main'){"-$($Page.ToLower())"}).png"
  $b.Save("$out\$name"); $g.Dispose(); $b.Dispose(); "$name $($r.R-$r.L)x$($r.B-$r.T)"
  [void][U]::PostMessageW($h,0x10,[IntPtr]0,[IntPtr]0); if (-not $p.WaitForExit(4000)) { "did not exit, stopping"; Stop-Process $p }
} }
$form.Close(); Remove-Item $Data -Recurse -Force -ErrorAction SilentlyContinue
