# Builds the release executable, adds its icon and version, and puts the portable program, the
# installer script and the licences in dist\. Needs the toolchain described in docs\BUILD.md.
param([switch]$NoBuild)
$ErrorActionPreference = 'Stop'; $root = (Resolve-Path "$PSScriptRoot\..").Path
$env:RUSTUP_HOME = "$root\.toolchain\rustup"; $env:CARGO_HOME = "$root\.toolchain\cargo"; $cargo = "$root\.toolchain\cargo\bin\cargo.exe"
Push-Location $root
try {
  if (-not $NoBuild) { $ErrorActionPreference = 'Continue'; & $cargo build --release --offline --locked; $ErrorActionPreference = 'Stop'; if ($LASTEXITCODE) { throw 'The build failed.' } }
  $meta = & $cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-pc-windows-gnu | Out-String | ConvertFrom-Json
  $version = ($meta.packages | Where-Object name -eq 'usage-widget').version
  $out = "$root\dist\UsageWidget"; if (Test-Path $out) { Remove-Item $out -Recurse -Force }; [void](New-Item -ItemType Directory -Force $out)
  Copy-Item "$root\target\release\usage-widget.exe", "$root\tools\install.ps1" $out
  & "$PSScriptRoot\stamp.ps1" -Exe "$out\usage-widget.exe" -Version $version

  $text = New-Object Text.StringBuilder
  [void]$text.AppendLine("Licences of Usage Widget and of the third-party work it contains.`r`n")
  [void]$text.AppendLine("==== Usage Widget (MIT) ====`r`n").AppendLine([IO.File]::ReadAllText("$root\LICENSE"))
  [void]$text.AppendLine("==== Inter typeface (SIL Open Font License 1.1) ====`r`n").AppendLine([IO.File]::ReadAllText("$root\assets\fonts\Inter-LICENSE.txt"))
  [void]$text.AppendLine("==== Lucide, for the shapes of the chevron and the check mark (ISC) ====`r`n").AppendLine([IO.File]::ReadAllText("$root\assets\icons\Lucide-LICENSE.txt"))
  [void]$text.AppendLine("==== Rust standard library (MIT OR Apache-2.0) and MinGW-w64 runtime ====`r`n`r`nCopyright (c) The Rust Project Contributors. The MIT text below applies.`r`nMinGW-w64 runtime notices: https://www.mingw-w64.org/license/`r`n")
  # The MIT option is used wherever it is offered. Same text, different authors, so it is grouped.
  $groups = $meta.packages | Where-Object name -ne 'usage-widget' | ForEach-Object {
    $dir = Split-Path $_.manifest_path; $f = Get-ChildItem $dir -File | Where-Object Name -match '^(license-mit|license)$' | Select-Object -First 1
    if (-not $f) { throw "No licence text for $($_.name)." }
    [pscustomobject]@{ Name = "$($_.name) $($_.version)"; Text = [IO.File]::ReadAllText($f.FullName).Trim() } } | Group-Object Text
  foreach ($g in $groups) { [void]$text.AppendLine("==== $(($g.Group.Name) -join ', ') ====`r`n").AppendLine($g.Name).AppendLine() }
  [IO.File]::WriteAllText("$out\LICENSES.txt", $text.ToString())

  $zip = "$root\dist\UsageWidget-$version-x64.zip"; if (Test-Path $zip) { Remove-Item $zip }; Compress-Archive "$out\*" $zip
  Get-Item "$out\*", $zip | ForEach-Object { "{0,-34} {1,9:N0} bytes  SHA256 {2}" -f $_.Name, $_.Length, (Get-FileHash $_.FullName).Hash }
} finally { Pop-Location }
