# Checks the model and effort controls of the running debug build against the installed Claude Code and
# Codex. Both get fresh settings folders without a sign-in, so nothing real is read or changed and no
# request can use an allowance. Input is posted to the windows; the mouse is not moved. About a minute.
param([string]$Exe = "$PSScriptRoot\..\target\debug\usage-widget.exe")
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class M {
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c,string t); [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h,StringBuilder s,int n); [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l); [DllImport("user32.dll")] public static extern IntPtr SetProcessDpiAwarenessContext(IntPtr c);
 [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LII i); struct LII { public uint S,T; } public static uint Input(){ var i=new LII{S=8}; GetLastInputInfo(ref i); return i.T; }
 public static string Title(IntPtr h){ var s=new StringBuilder(900); GetWindowTextW(h,s,900); return s.ToString(); }
}
'@
[void][M]::SetProcessDpiAwarenessContext([IntPtr](-4)); $Exe = (Resolve-Path $Exe).Path; $script:bad = 0; $none = [NullString]::Value
if ([M]::FindWindowW('UsageWidgetWindow', $none) -ne 0) { 'Quit the running widget first.'; exit 2 }
function Check($name, $ok, $info = '') { if (-not $ok) { $script:bad++ }; "{0}  {1} {2}" -f $(if ($ok) {'pass'} else {'FAIL'}), $name, $(if (-not $ok -and [M]::Input() -ne $script:input0) { "$info - keyboard or mouse were used during the test, which an open list receives" } else { $info }) }
$script:input0 = [M]::Input()
function Until($ms, $what) { $t = [Diagnostics.Stopwatch]::StartNew(); while (-not (& $what)) { if ($t.ElapsedMilliseconds -gt $ms) { return $false }; Start-Sleep -Milliseconds 25 }; $true }
function Says($text, $ms = 7000) { Until $ms { [M]::Title($script:h) -match $text } }
function Launch { $script:p = Start-Process $Exe -PassThru; [void]$p.Handle; [void](Until 9000 { $script:h = [M]::FindWindowW('UsageWidgetWindow', $none); $h -ne 0 -and [M]::IsWindowVisible($h) }) }
function Stop-It { [void][M]::PostMessageW($h, 0x10, [IntPtr]0, [IntPtr]0); [void]$p.WaitForExit(9000) }
function Open-List($id) { [void][M]::PostMessageW($h, 0x111, [IntPtr]$id, [IntPtr]0); $r = Until 4000 { ($script:l = [M]::FindWindowW('UsageWidgetList', $none)) -ne 0 }; Start-Sleep -Milliseconds 80; $r }
function Key($vk) { [void][M]::PostMessageW($l, 0x100, [IntPtr]$vk, [IntPtr]0); Start-Sleep -Milliseconds 40 }
function Type-It($s) { foreach ($c in $s.ToCharArray()) { [void][M]::PostMessageW($l, 0x102, [IntPtr][int]$c, [IntPtr]0) }; Start-Sleep -Milliseconds 80 }
function Pick($id, $text) { if (Open-List $id) { Type-It $text; Key 13; if (-not (Until 600 { [M]::FindWindowW('UsageWidgetList', $none) -eq 0 })) { Key 27 } } }
# A click at a position on the card, which is 380 wide. The Claude section comes first: levels at 80, Undo at 106.
function Click-At($x, $y) { $at = [IntPtr]((($y + 12) -shl 16) + $x + 12); [void][M]::PostMessageW($h, 0x201, [IntPtr]1, $at); [void][M]::PostMessageW($h, 0x202, [IntPtr]0, $at); Start-Sleep -Milliseconds 60 }
$root = Join-Path $env:TEMP "usage-widget-models-$PID"; $cs = "$root\claude\settings.json"; $ct = "$root\codex\config.toml"; $bak = "$root\data\claude-model-backup.json"
[void](New-Item -ItemType Directory -Force "$root\data", "$root\claude", "$root\codex")
$json = "{`n  `"permissions`": {`n    `"allow`": [`n      `"Bash(git *)`",`n      `"not a rule (((`"`n    ]`n  },`n  `"statusLine`": {`n    `"type`": `"command`",`n    `"command`": `"mine`"`n  },`n  `"modelSettings`": {`n    `"claude-opus-5-6`": {`n      `"autoCompactWindow`": 500000`n    }`n  }`n}`n"
$toml = "# mine`napproval_policy = `"on-request`" # keep`n`n[mcp_servers.x]`ncommand = `"y`"   # odd   spacing`nenabled = false`n`n[projects.'c:\a']`ntrust_level = `"trusted`"`n"
[IO.File]::WriteAllText($cs, $json); [IO.File]::WriteAllText($ct, $toml); [IO.File]::WriteAllText("$root\data\settings.json", '{"size":"Medium","appearance":"Dark","notifications":false,"position":[200,60]}')
$env:USAGE_WIDGET_DPI = 96; $env:USAGE_WIDGET_DATA = "$root\data"; $env:CLAUDE_CONFIG_DIR = "$root\claude"; $env:CODEX_HOME = "$root\codex"
function CModel { (Get-Content $cs -Raw | ConvertFrom-Json).model }; function CEffort($m) { (Get-Content $cs -Raw | ConvertFrom-Json).modelSettings.$m.effortLevel }
function Toml { [IO.File]::ReadAllText($ct) }

Launch; [void][M]::PostMessageW($h, 0x201, [IntPtr]0, [IntPtr]0); [void][M]::PostMessageW($h, 0x202, [IntPtr]0, [IntPtr]0)
Check 'reads both without a choice being made' ((Says 'Claude Code model Default') -and (Says 'Codex model GPT')) "($([M]::Title($h) -replace '^.*?(Claude Code model)', '$1'))"

# Claude Code
$before = [M]::GetForegroundWindow(); Check 'list opens on the current model' ((Open-List 60) -and [M]::Title($l) -match '^Default.*, selected, 1 of') "($([M]::Title($l)))"
Key 40; Check 'arrow key moves' ([M]::Title($l) -match ', 2 of'); Key 35; $n = [M]::Title($l); Check 'End goes to the last, Escape closes without a change' (($n -match ', (\d+) of \1$') -and $(Key 27; (Until 1000 { [M]::FindWindowW('UsageWidgetList', $none) -eq 0 })) -and -not (CModel)) "($n)"
Pick 60 'fable'; Check 'model chosen by search is saved' ((Says 'Claude Code model Fable.*Saved for new terminal') -and (CModel) -eq 'fable') "($(CModel))"
Pick 61 'extra'; Check 'effort saved under its model' ((Says 'Claude Code model Fable, reasoning Extra High') -and (CEffort 'claude-fable-5-2') -eq 'xhigh')
Pick 60 'opus'; [void](Says 'model Opus'); Pick 61 'low'; [void](Says 'model Opus, reasoning Low'); Pick 60 'fable'
Check 'each model gets its own effort back' ((Says 'model Fable, reasoning Extra High') -and (CEffort 'claude-opus-5-6') -eq 'low')
[void](Open-List 61); Type-It 'max'; Key 13; Start-Sleep -Milliseconds 300; Check 'a level for sessions only cannot be saved' ((CEffort 'claude-fable-5-2') -eq 'xhigh' -and [M]::FindWindowW('UsageWidgetList', $none) -ne 0); Key 27
$c = Get-Content $cs -Raw; Check 'rules, status line and other fields untouched' ($c.Contains('not a rule (((') -and $c.Contains('"command": "mine"') -and $c.Contains('"autoCompactWindow": 500000'))
Check 'backup holds the models only' ((Test-Path $bak) -and (Get-Content $bak -Raw) -notmatch 'permissions|statusLine')
Start-Sleep 3; Check 'Claude Code itself agrees' ([M]::Title($h) -match 'Fable, reasoning Extra High\. Saved') "($([M]::Title($h) -replace '^.*?(Claude Code model)', '$1'))"
[IO.File]::WriteAllText($cs, $c.Replace('"model": "fable"', '"model": "sonnet"')); Check 'change made elsewhere appears' (Says 'Claude Code model Sonnet') "($(CModel))"
$c = Get-Content $cs -Raw; [IO.File]::WriteAllText($cs, '{ broken'); Check 'broken settings: controls withdrawn' (Until 4000 { [M]::Title($h) -notmatch 'Claude Code model' }); $r = Open-List 60; Check 'and the file left alone' (-not $r -and (Get-Content $cs -Raw) -eq '{ broken')
[IO.File]::WriteAllText($cs, $c); Check 'repaired settings are read again' (Says 'Claude Code model Sonnet')

# By mouse. Levels are 68 wide: Low, Medium, High, Extra High, Max.
$c = [IO.File]::ReadAllText($cs); Click-At 190 80; Check 'click on a level saves it' ((Says 'model Sonnet, reasoning High\. Saved') -and (CEffort 'claude-sonnet-5-6') -eq 'high')
Click-At 346 106; Check 'Undo puts back exactly what was there' ((Until 5000 { [IO.File]::ReadAllText($cs).Trim() -eq $c.Trim() }) -and [M]::Title($h) -match 'model Sonnet')
Click-At 326 80; Start-Sleep -Milliseconds 300; Check 'click on a level for sessions only does nothing' ([IO.File]::ReadAllText($cs).Trim() -eq $c.Trim())
Click-At 54 80; [void](Says 'reasoning Low\. Saved'); Click-At 122 80; [void](Says 'reasoning Medium\. Saved'); Click-At 346 106; Check 'Undo goes back one change' (Says 'model Sonnet, reasoning Low\. Saved')
Click-At 200 50; Check 'click on the field opens the list' (Until 2000 { [M]::FindWindowW('UsageWidgetList', $none) -ne 0 }); Click-At 200 300; Check 'a click beside it only closes it' ((Until 2000 { [M]::FindWindowW('UsageWidgetList', $none) -eq 0 }) -and [M]::Title($h) -match 'Claude Code model')
Click-At 20 300; Check 'the next one closes the details' (Until 2000 { [M]::Title($h) -notmatch 'Claude Code model' }); Click-At 20 100; [void](Says 'Claude Code model'); Click-At 320 106
Check 'Restore defaults' ((Says 'Claude Code model Default') -and -not (CModel) -and [IO.File]::ReadAllText($cs).Contains('not a rule (((')) "($([M]::Title($h) -replace '^.*?(Claude Code model)', '$1'))"

# Codex
$names = @(if (Open-List 62) { Key 36; 1..30 | ForEach-Object { [M]::Title($l) -replace ',.*'; Key 40 } | Select-Object -Unique }); Key 27
if ($names.Count -lt 3) { Check 'Codex lists its models' $false "($names)"; Stop-It; exit 1 }
Check 'Codex lists its models' ($names.Count -ge 3) "($($names -join ', '))"
$a, $b = $names[1], $names[2]; Pick 62 $a; Check 'Codex model saved' ((Says ([regex]::Escape("Codex model $a") + '.*Saved for new Codex')) -and (Toml) -match "(?m)^model = `"$([regex]::Escape($a.ToLower().Replace(' ', '-')))`"") "($(@((Toml) -split "`n" -match '^model')))"
Pick 63 'high'; Check 'Codex effort saved' ((Says 'Codex model .*reasoning High\. Saved') -and (Toml) -match '(?m)^model_reasoning_effort = "high"')
Pick 62 $b; [void](Says ([regex]::Escape("Codex model $b") + '.*Saved')); Check 'the other model starts at its default' ((Toml) -notmatch 'model_reasoning_effort'); Pick 62 $a
Check 'and the first gets its effort back' ((Says ([regex]::Escape("Codex model $a") + ', reasoning High\. Saved')) -and (Toml) -match 'model_reasoning_effort = "high"')
foreach ($e in 'low', 'medium', 'high', 'low', 'medium') { Pick 63 $e }; $w = [Diagnostics.Stopwatch]::StartNew(); Check 'of quick choices the last one counts' ((Says 'Codex model .*reasoning Medium\. Saved' 15000) -and (Toml) -match '_effort = "medium"') "($($w.ElapsedMilliseconds) ms)"
$t = Toml; Check 'comments, servers and projects kept' ($t.Contains('approval_policy = "on-request" # keep') -and $t.Contains('command = "y"   # odd   spacing') -and $t.Contains('# mine') -and $t.Contains("trust_level = `"trusted`""))
[IO.File]::WriteAllText($ct, $t.Replace('_effort = "medium"', '_effort = "low"')); Check 'change made elsewhere appears' (Says 'Codex model .*reasoning Low\. For new') "($([M]::Title($h) -replace '^.*?(Codex model)', '$1'))"
[IO.File]::WriteAllText($ct, "model = [broken`n"); Check 'broken config.toml is reported and left alone' ((Until 9000 { [M]::Title($h) -match 'cannot read its config.toml' }) -and (Toml) -eq "model = [broken`n") "($([M]::Title($h) -replace '^.*?(Codex model)', '$1'))"
[IO.File]::WriteAllText($ct, $t); Check 'repaired config.toml is read again' (Says 'Codex model .*reasoning Medium\. For new')
[void](Open-List 60); Stop-It; Check 'exits while a list is open' $p.HasExited; $s = Get-Content "$root\data\settings.json" -Raw | ConvertFrom-Json; Check 'effort of every Codex model remembered' (@($s.codex_efforts.PSObject.Properties).Count -ge 1) "($($s.codex_efforts | ConvertTo-Json -Compress))"
Check 'nothing left running' (-not (Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)")); Check 'no sessions were created' (-not (Get-ChildItem "$root\claude\projects", "$root\codex\sessions" -Recurse -Filter *.jsonl -ErrorAction SilentlyContinue))
Start-Sleep -Milliseconds 300; Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue; "$(if ($bad) { "$bad failed" } else { 'all passed' })"; exit $bad
