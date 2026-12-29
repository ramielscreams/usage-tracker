# Screenshots of the running widget over a plain painted backdrop, so nothing else on screen is
# captured. Uses its own data folder; the user's widget settings are not touched.
# All figures are invented: stand-ins for the claude and codex commands answer instead of the real ones,
# and the session logs are samples, so a published picture never shows anyone's account.
param([string]$Exe = "$PSScriptRoot\..\target\release\usage-widget.exe", [string]$Out = "$PSScriptRoot\..\docs\screenshots",
      [string[]]$Sizes = @('Small','Medium','Large'), [string[]]$Themes = @('Light','Dark'), [switch]$Details, [int]$List, [int]$FirstWait = 4500,
      [string]$Data = "$env:TEMP\usage-widget-shots")
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class U {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c,string t);
 [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr a,int x,int y,int w,int t,uint f);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out RECT r);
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
$cmodels = '[' + ((@(@('default','claude-opus-5-6','Default (recommended)','Opus 5.6 for complex work and everyday tasks'), @('opus','claude-opus-5-6','Opus 5.6','For complex work and everyday tasks'), @('sonnet','claude-sonnet-5-6','Sonnet 5.6','Most efficient for simpler tasks'), @('fable','claude-fable-5-2','Fable 5.2','For your toughest challenges'), @('haiku','claude-haiku-5-5','Haiku 5.5','Fastest for quick answers'), @('claude-opus-5-5','claude-opus-5-5','Opus 5.5','For complex work and everyday tasks'), @('claude-sonnet-5-5','claude-sonnet-5-5','Sonnet 5.5','Most efficient for simpler tasks'), @('claude-fable-5-1','claude-fable-5-1','Fable 5.1','For your toughest challenges'), @('claude-sonnet-5','claude-sonnet-5','Sonnet 5','Most efficient for simpler tasks'), @('claude-opus-5','claude-opus-5','Opus 5','For complex work and everyday tasks'), @('claude-fable-5','claude-fable-5','Fable 5','For your toughest challenges'), @('claude-opus-4-8','claude-opus-4-8','Opus 4.8','For complex work and everyday tasks'), @('claude-opus-4-7','claude-opus-4-7','Opus 4.7','For complex work and everyday tasks')) | ForEach-Object { '{"value":"' + $_[0] + '","resolvedModel":"' + $_[1] + '","displayName":"' + $_[2] + '","description":"' + $_[3] + '","supportedEffortLevels":["low","medium","high","xhigh","max"]}' }) -join ',') + ']'
$xmodels = '[' + ((@(@('gpt-6.3-astra','GPT-6.3-Astra','true',',{"reasoningEffort":"ultra","description":"Maximum reasoning with automatic task delegation"},{"reasoningEffort":"persistent","description":"Keep working on long-running tasks"}'), @('gpt-6.2-sol','GPT-6.2-Sol','false',''), @('gpt-6-luna','GPT-6-Luna','false','')) | ForEach-Object { '{"model":"' + $_[0] + '","displayName":"' + $_[1] + '","isDefault":' + $_[2] + ',"hidden":false,"description":"Sample description","defaultReasoningEffort":"low","supportedReasoningEfforts":[{"reasoningEffort":"low","description":"Fast responses with lighter reasoning"},{"reasoningEffort":"medium","description":"Balances speed and reasoning depth"},{"reasoningEffort":"high","description":"Greater reasoning depth for complex problems"},{"reasoningEffort":"xhigh","description":"Extra high reasoning depth"},{"reasoningEffort":"max","description":"Maximum reasoning depth"}' + $_[3] + ']}' }) -join ',') + ']'
$xconfig = '{"config":{"model":"gpt-6.3-astra","model_reasoning_effort":"medium"},"origins":{},"layers":[{"name":{"type":"user","profile":null},"version":"v","config":{"model":"gpt-6.3-astra","model_reasoning_effort":"medium"}}]}'
$quote = { param($t) '"' + $t.Replace('\', '\\').Replace('"', '\"') + '"' }
Add-Type -OutputAssembly "$bin\claude.exe" -OutputType ConsoleApplication -TypeDefinition (@'
using System; class Sample { static void Main() { string l; while ((l = Console.ReadLine()) != null) {
 if (l.Contains("get_usage")) Console.WriteLine("{\"response\":{\"request_id\":\"usage\",\"subtype\":\"success\",\"response\":" + CLAUDE + "}}");
 else if (l.Contains("get_settings")) Console.WriteLine("{\"response\":{\"request_id\":\"settings\",\"subtype\":\"success\",\"response\":{\"applied\":{\"model\":\"claude-opus-5-6\",\"effort\":\"high\"},\"sources\":[]}}}");
 else if (l.Contains("control_request")) Console.WriteLine("{\"response\":{\"request_id\":\"init\",\"subtype\":\"success\",\"response\":{\"models\":" + CMODELS + "}}}");
 else if (l.Contains("rateLimits/read")) Console.WriteLine("{\"id\":2,\"result\":" + CODEX + "}");
 else if (l.Contains("usage/read")) Console.WriteLine("{\"id\":3,\"result\":" + USAGE + "}");
 else if (l.Contains("model/list")) Console.WriteLine("{\"id\":4,\"result\":{\"data\":" + XMODELS + "}}");
 else if (l.Contains("config/read") && l.Contains("\"id\":5")) Console.WriteLine("{\"id\":5,\"result\":" + XCONFIG + "}");
 else if (l.Contains("config/read")) Console.WriteLine("{\"id\":2,\"result\":" + XCONFIG + "}");
 else if (l.Contains("account/read")) Console.WriteLine("{\"id\":1,\"result\":{\"account\":{\"type\":\"chatgpt\",\"planType\":\"plus\"}}}");
 else if (l.Contains("\"initialize\"")) Console.WriteLine("{\"id\":0,\"result\":{}}"); } } }
'@.Replace('CLAUDE', (& $quote $claude)).Replace('CODEX', (& $quote $codex)).Replace('CMODELS', (& $quote $cmodels)).Replace('XMODELS', (& $quote $xmodels)).Replace('XCONFIG', (& $quote $xconfig)).Replace('USAGE', (& $quote $usage)))
Copy-Item "$bin\claude.exe" "$bin\codex.exe"; $at = $now.AddMinutes(-2).ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
[IO.File]::WriteAllText("$Data\claude\projects\sample\sample.jsonl", '{"type":"assistant","isSidechain":false,"timestamp":"' + $at + '","sessionId":"sample","message":{"id":"m1","model":"claude-opus-5-6","usage":{"input_tokens":120000,"output_tokens":45000,"cache_read_input_tokens":2400000,"cache_creation_input_tokens":0}}}' + "`n" + '{"type":"assistant","isSidechain":false,"timestamp":"' + $at + '","sessionId":"sample","message":{"id":"m2","model":"claude-opus-5-6","usage":{"input_tokens":2000,"output_tokens":900,"cache_read_input_tokens":84000,"cache_creation_input_tokens":0}}}' + "`n")
[IO.File]::WriteAllText("$logs\rollout-sample.jsonl", '{"timestamp":"' + $at + '","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":640000,"cached_input_tokens":520000,"output_tokens":18000},"last_token_usage":{"input_tokens":64000,"cached_input_tokens":0,"output_tokens":2000},"model_context_window":258400}}}' + "`n")
# The widget looks for the commands in the user's profile first, then in APPDATA and on the path.
$env:USERPROFILE = $Data; $env:APPDATA = $Data; $env:CLAUDE_CONFIG_DIR = "$Data\claude"; $env:CODEX_HOME = "$Data\codex"; $env:PATH = "$bin;$env:SystemRoot\System32"

$form = New-Object Windows.Forms.Form -Property @{ FormBorderStyle='None'; StartPosition='Manual'; ShowInTaskbar=$false; TopMost=$true; BackgroundImageLayout='Stretch'; AutoScaleMode='None' }
$wa = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $form.Bounds = $wa
$bg = New-Object Drawing.Bitmap $form.Width, $form.Height; $g = [Drawing.Graphics]::FromImage($bg); $g.SmoothingMode = 'AntiAlias'
$g.FillRectangle((New-Object Drawing.Drawing2D.LinearGradientBrush $form.ClientRectangle, ([Drawing.Color]::FromArgb(38,86,160)), ([Drawing.Color]::FromArgb(236,150,120)), 40), 0, 0, $bg.Width, $bg.Height)
foreach ($e in @(@(250,60,260,120,190,220),@(40,200,220,250,200,120),@(330,280,240,150,90,190))) { $g.FillEllipse((New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb($e[3],$e[4],$e[5]))), $e[0], $e[1], $e[2], $e[2]) }
$g.Dispose(); $bg.Save("$Data\backdrop.png"); $env:USAGE_WIDGET_WALLPAPER = "$Data\backdrop.png"
# Only the corner used for captures is covered, so the rest of the screen stays usable.
$form.BackgroundImageLayout = 'None'; $form.BackgroundImage = $bg; $form.Size = New-Object Drawing.Size 760, 1080; $form.Show()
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
  if ($Details) { [void][U]::PostMessageW($h,0x201,[IntPtr]1,[IntPtr]0); [void][U]::PostMessageW($h,0x202,[IntPtr]0,[IntPtr]0); Start-Sleep -Milliseconds 500 }
  # A menu entry of the debug build: 60 to 63 open the lists of models and efforts, and the details.
  if ($List) { [void][U]::PostMessageW($h,0x111,[IntPtr]$List,[IntPtr]0); Start-Sleep -Milliseconds 900 }
  $r = New-Object U+RECT; [void][U]::GetWindowRect($h,[ref]$r); $b = New-Object Drawing.Bitmap ($r.R-$r.L+2*$pad), ($r.B-$r.T+2*$pad)
  $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($r.L-$pad, $r.T-$pad, 0, 0, $b.Size); $name = "$($s.ToLower())-$($t.ToLower())$(if($Details){'-details'})$(if($List){"-list$List"}).png"
  # Something else came to the front, such as the window switcher: never keep a picture of that.
  $clean = $true; foreach ($c in @(2,2),@(($b.Width-3),2),@(2,($b.Height-3)),@(($b.Width-3),($b.Height-3))) { $q = $b.GetPixel($c[0],$c[1]); $z = $bg.GetPixel($r.L-$pad-$wa.X+$c[0], $r.T-$pad-$wa.Y+$c[1]); if ([math]::Abs($q.R-$z.R)+[math]::Abs($q.G-$z.G)+[math]::Abs($q.B-$z.B) -gt 12) { $clean = $false } }
  if ($clean) { $b.Save("$out\$name") } else { $name = "NOT SAVED, covered by something else: $name" }; $g.Dispose(); $b.Dispose(); "$name $($r.R-$r.L)x$($r.B-$r.T)"
  [void][U]::PostMessageW($h,0x10,[IntPtr]0,[IntPtr]0); if (-not $p.WaitForExit(4000)) { "did not exit, stopping"; Stop-Process $p }
} }
$form.Close(); Remove-Item $Data -Recurse -Force -ErrorAction SilentlyContinue
