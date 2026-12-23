Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type 'using System; using System.Runtime.InteropServices; public static class D { [DllImport("user32.dll")] public static extern IntPtr SetProcessDpiAwarenessContext(IntPtr c); }'
[void][D]::SetProcessDpiAwarenessContext([IntPtr](-4))
$form = New-Object Windows.Forms.Form -Property @{ FormBorderStyle='None'; StartPosition='Manual'; ShowInTaskbar=$false; TopMost=$true; AutoScaleMode='None' }
$form.Bounds = New-Object Drawing.Rectangle 0,0,640,380; $bg = New-Object Drawing.Bitmap 640,380; $g = [Drawing.Graphics]::FromImage($bg)
$g.FillRectangle((New-Object Drawing.Drawing2D.LinearGradientBrush $form.ClientRectangle, ([Drawing.Color]::Orange), ([Drawing.Color]::RoyalBlue), 30), 0, 0, 640, 380)
for ($i=0;$i -lt 640;$i+=40) { $g.FillRectangle([Drawing.Brushes]::White, $i, 0, 8, 380) }; $form.BackgroundImage = $bg; $form.Show(); [Windows.Forms.Application]::DoEvents()
$exe = Get-ChildItem "$PSScriptRoot\target\debug\render-bench.exe"; $ps = 0..5 | ForEach-Object { Start-Process $exe -ArgumentList 'v',$_ -PassThru -RedirectStandardError "$env:TEMP\rv$_.txt" -WindowStyle Hidden }
$end=(Get-Date).AddSeconds(2.5); while((Get-Date) -lt $end){[Windows.Forms.Application]::DoEvents();Start-Sleep -Milliseconds 30}
$b=New-Object Drawing.Bitmap 640,380; $g=[Drawing.Graphics]::FromImage($b); $g.CopyFromScreen(0,0,0,0,$b.Size); $b.Save("$PSScriptRoot\variants.png"); $ps | Stop-Process; $form.Close(); 0..5 | ForEach-Object { Get-Content "$env:TEMP\rv$_.txt"; Remove-Item "$env:TEMP\rv$_.txt" }
