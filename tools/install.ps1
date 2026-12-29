# Installs Usage Widget for the current user. No administrator rights needed.
# To remove it: Settings > Apps > Installed apps > Usage Widget, or run this with -Uninstall.
param([switch]$Uninstall, [switch]$Startup, [switch]$NoLaunch)
$ErrorActionPreference = 'Stop'
$dir = "$env:LOCALAPPDATA\Programs\UsageWidget"; $exe = "$dir\usage-widget.exe"
$link = "$([Environment]::GetFolderPath('Programs'))\Usage Widget.lnk"
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\UsageWidget'
Add-Type 'using System; using System.Runtime.InteropServices; public static class Wnd { [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c,string t); [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l); }'
function Stop-Widget {
  # Asks the widget to close so that it saves its settings and removes its tray icon.
  $h = [Wnd]::FindWindowW('UsageWidgetWindow', [NullString]::Value)
  if ($h -ne 0) { [void][Wnd]::PostMessageW($h, 0x10, [IntPtr]0, [IntPtr]0) }
  Get-Process usage-widget -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | ForEach-Object { if (-not $_.WaitForExit(5000)) { Stop-Process $_ } }
}
if ($Uninstall) {
  Stop-Widget
  if (Test-Path $exe) {
    $p = Start-Process $exe '--remove-integration' -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Claude Code's status line could not be restored, so nothing was removed. Check statusLine in Claude Code's settings.json, then run this again." }
  }
  Remove-Item $link, "$dir\usage-widget.exe", "$dir\install.ps1", "$dir\LICENSES.txt" -Force -ErrorAction SilentlyContinue
  Remove-Item $dir -ErrorAction SilentlyContinue; Remove-Item $key -ErrorAction SilentlyContinue
  Remove-Item "$env:LOCALAPPDATA\UsageWidget\settings.json", "$env:LOCALAPPDATA\UsageWidget\nvidia-models.json" -ErrorAction SilentlyContinue; Remove-Item "$env:LOCALAPPDATA\UsageWidget" -ErrorAction SilentlyContinue
  'Usage Widget was removed.'; return
}
$source = "$PSScriptRoot\usage-widget.exe"; if (-not (Test-Path $source)) { throw 'usage-widget.exe must be next to this script.' }
Stop-Widget; [void](New-Item -ItemType Directory -Force $dir)
if ($PSScriptRoot -ne $dir) { Copy-Item $source, "$PSScriptRoot\install.ps1", "$PSScriptRoot\LICENSES.txt" $dir -Force }
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($link); $s.TargetPath = $exe; $s.Description = 'Claude, ChatGPT and NVIDIA usage on the desktop'; $s.Save()
$v = (Get-Item $exe).VersionInfo.ProductVersion; [void](New-Item $key -Force)
@{ DisplayName='Usage Widget'; DisplayVersion=$v; DisplayIcon=$exe; Publisher='Usage Widget'; InstallLocation=$dir; UninstallString="powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$dir\install.ps1`" -Uninstall" }.GetEnumerator() | ForEach-Object { Set-ItemProperty $key $_.Key $_.Value }
Set-ItemProperty $key NoModify 1 -Type DWord; Set-ItemProperty $key NoRepair 1 -Type DWord; Set-ItemProperty $key EstimatedSize ([int]((Get-Item $exe).Length/1KB)) -Type DWord
if ($Startup) { Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' UsageWidget "`"$exe`"" }
if (-not $NoLaunch) { Start-Process $exe }
"Usage Widget $v was installed in $dir."
