# Adds the icon, version information and manifest to a built executable with the documented
# UpdateResource API. The Rust GNU toolchain ships no resource compiler.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.ComponentModel; using System.Runtime.InteropServices;
public static class Res {
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr BeginUpdateResourceW(string f,bool d);
 [DllImport("kernel32.dll",SetLastError=true)] static extern bool UpdateResourceW(IntPtr h,IntPtr t,IntPtr n,ushort l,byte[] d,uint c);
 [DllImport("kernel32.dll",SetLastError=true)] static extern bool EndUpdateResourceW(IntPtr h,bool discard);
 public static IntPtr Open(string f){ var h=BeginUpdateResourceW(f,false); if(h==IntPtr.Zero) throw new Win32Exception(); return h; }
 public static void Add(IntPtr h,int type,int name,byte[] d){ if(!UpdateResourceW(h,(IntPtr)type,(IntPtr)name,1033,d,(uint)d.Length)) throw new Win32Exception(); }
 public static void Save(IntPtr h){ if(!EndUpdateResourceW(h,false)) throw new Win32Exception(); } }
'@
function Icon-Png([int]$n) {
  $b = New-Object Drawing.Bitmap $n, $n; $g = [Drawing.Graphics]::FromImage($b); $g.SmoothingMode = 'AntiAlias'; $r = [single]($n * 0.45); $p = New-Object Drawing.Drawing2D.GraphicsPath
  $m = $n - 1; $p.AddArc(0,0,$r,$r,180,90); $p.AddArc($m-$r,0,$r,$r,270,90); $p.AddArc($m-$r,$m-$r,$r,$r,0,90); $p.AddArc(0,$m-$r,$r,$r,90,90); $p.CloseFigure()
  $rect = New-Object Drawing.Rectangle 0, 0, $n, $n; $fill = New-Object Drawing.Drawing2D.LinearGradientBrush $rect, ([Drawing.Color]::FromArgb(58,58,62)), ([Drawing.Color]::FromArgb(28,28,30)), 90; $g.FillPath($fill, $p)
  $i = [single]($n * 0.24); $d = [single]($n - 2 * $i); $w = [single]($n * 0.12); $g.DrawArc((New-Object Drawing.Pen ([Drawing.Color]::FromArgb(70,255,255,255)), $w), $i, $i, $d, $d, 0, 360)
  $pen = New-Object Drawing.Pen ([Drawing.Color]::FromArgb(48,209,88)), $w; $pen.StartCap = $pen.EndCap = 'Round'; $g.DrawArc($pen, $i, $i, $d, $d, -90, 265)
  $s = New-Object IO.MemoryStream; $b.Save($s, [Drawing.Imaging.ImageFormat]::Png); , $s.ToArray()
}
# VERSIONINFO blocks: length, value length, type, key, then value and children aligned to 32 bits.
function Block([string]$key, [byte[]]$value, [int]$valueLen, [int]$type, [byte[][]]$children) {
  $s = New-Object IO.MemoryStream; $w = New-Object IO.BinaryWriter $s; $pad = { while ($s.Length % 4) { $w.Write([byte]0) } }
  $w.Write([uint16]0); $w.Write([uint16]$valueLen); $w.Write([uint16]$type); $w.Write([Text.Encoding]::Unicode.GetBytes("$key`0")); & $pad
  if ($value) { $w.Write($value) }; foreach ($c in $children) { & $pad; $w.Write($c) }
  $w.Flush(); $a = $s.ToArray(); [BitConverter]::GetBytes([uint16]$a.Length).CopyTo($a, 0); , $a
}
$v = [version]"$Version.0"; $hi = ([uint32]$v.Major -shl 16) -bor $v.Minor; $lo = ([uint32]$v.Build -shl 16)
$fixed = [byte[]]([uint32[]](0xFEEF04BDL, 0x10000, $hi, $lo, $hi, $lo, 0x3F, 0, 0x40004, 1, 0, 0, 0) | ForEach-Object { [BitConverter]::GetBytes($_) })
$names = [ordered]@{ FileDescription='Usage Widget'; ProductName='Usage Widget'; FileVersion=$Version; ProductVersion=$Version; OriginalFilename='usage-widget.exe'; InternalName='usage-widget' }
$strings = $names.GetEnumerator() | ForEach-Object { , (Block $_.Key ([Text.Encoding]::Unicode.GetBytes("$($_.Value)`0")) ($_.Value.Length + 1) 1 @()) }
$info = Block 'VS_VERSION_INFO' $fixed $fixed.Length 0 @((Block 'StringFileInfo' $null 0 1 @(, (Block '040904B0' $null 0 1 $strings))), (Block 'VarFileInfo' $null 0 1 @(, (Block 'Translation' ([byte[]](9,4,0xB0,4)) 4 0 @()))))
$manifest = @'
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness><longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware></windowsSettings></application>
</assembly>
'@
$sizes = 16, 20, 24, 32, 48, 256; $group = New-Object IO.MemoryStream; $w = New-Object IO.BinaryWriter $group
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$h = [Res]::Open((Resolve-Path $Exe).Path); $id = 1
foreach ($n in $sizes) {
  $png = Icon-Png $n; [Res]::Add($h, 3, $id, $png); $e = [byte]($n % 256)
  $w.Write($e); $w.Write($e); $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]32); $w.Write([uint32]$png.Length); $w.Write([uint16]$id); $id++
}
$w.Flush(); [Res]::Add($h, 14, 1, $group.ToArray()); [Res]::Add($h, 16, 1, $info); [Res]::Add($h, 24, 1, [Text.Encoding]::UTF8.GetBytes($manifest)); [Res]::Save($h)
