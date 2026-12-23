param([string[]]$Modes = @('a','b','c','d','e'), [int]$Idle = 5)
$exe = Get-ChildItem "$PSScriptRoot\target" -Recurse -Filter render-bench.exe | Select-Object -First 1 -ExpandProperty FullName
foreach ($m in $Modes) {
  $sw = [Diagnostics.Stopwatch]::StartNew(); $p = Start-Process $exe -ArgumentList $m -PassThru
  while (-not $p.HasExited -and $sw.ElapsedMilliseconds -lt 5000) { try { if ($p.WaitForInputIdle(20)) { break } } catch { } }
  $start = $sw.ElapsedMilliseconds; Start-Sleep 2; $p.Refresh(); if ($p.HasExited) { "$m exited $($p.ExitCode)"; continue }
  $c0 = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep $Idle; $p.Refresh(); $c1 = $p.TotalProcessorTime.TotalMilliseconds
  $wp = (Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.Id)").WorkingSetPrivate
  [pscustomobject]@{Mode=$m; StartMs=$start; PrivWS_MB=[math]::Round($wp/1MB,1); Private_MB=[math]::Round($p.PrivateMemorySize64/1MB,1); WS_MB=[math]::Round($p.WorkingSet64/1MB,1); Threads=$p.Threads.Count; Handles=$p.HandleCount; StartCpuMs=[int]$c0; IdleCpuMs=[int]($c1-$c0)}
  Stop-Process $p; $p.WaitForExit()
}
