#Requires -Version 7
# Tries a Windows installer the way a user meets it, without questions: install, read a PDF aloud (scripts/smoke-test.ps1), uninstall, and
# the library stays. Then an older release, and the new installer over it. At last it breaks the installed app in three ways, and the smoke
# test has to notice each. It installs into the user's own folders, so it runs only on a machine where Lectrice has never been.
# Usage: scripts/test-windows-installer.ps1 <setup.exe> <version> <folder of scripts/fetch-voice.sh> <older setup.exe> <its version> [-Loudspeaker]
param(
  [Parameter(Mandatory)] [string] $Setup,
  [Parameter(Mandatory)] [string] $Version,
  [Parameter(Mandatory)] [string] $Voice,
  [Parameter(Mandatory)] [string] $OlderSetup,
  [Parameter(Mandatory)] [string] $OlderVersion,
  [switch] $Loudspeaker
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$data = Join-Path $env:LOCALAPPDATA 'app.lectrice.desktop'
$clipFolder = Join-Path $data 'cache\audio'
$program = Join-Path $env:LOCALAPPDATA 'Lectrice'
$app = Join-Path $program 'lectrice.exe'
$startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Lectrice.lnk'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectrice'
$classes = 'HKCU:\Software\Classes'
$openCommand = "`"$app`" `"%1`""

function Step([string] $Text) { Write-Host "== $Text" }
function Assert([bool] $Holds, [string] $Otherwise) { if (-not $Holds) { throw $Otherwise } }
function Read-Value([string] $Key, [string] $Name) { if (Test-Path $Key) { (Get-Item $Key).GetValue($Name) } }

# Which app opens PDFs is the user's choice; Lectrice must never touch it.
function Get-DefaultPdfApp {
  $choice = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice'
  "$(Read-Value "$classes\.pdf" '')|$(Read-Value $choice 'ProgId')|$((Get-Item 'Registry::HKEY_CLASSES_ROOT\.pdf' -ErrorAction Ignore)?.GetValue(''))"
}

function Install([string] $Installer, [string] $Expected) {
  $run = Start-Process $Installer -ArgumentList '/S' -PassThru -Wait
  Assert ($run.ExitCode -eq 0) "the installer ended with code $($run.ExitCode)"
  foreach ($file in 'lectrice.exe', 'lectrice-pdf-worker.exe', 'uninstall.exe', 'native\pdfium.dll', 'native\ffmpeg.exe', 'licenses\NOTICE.txt') {
    Assert (Test-Path (Join-Path $program $file)) "$file wasn't installed"
  }
  Assert ((Read-Value $uninstallKey 'DisplayVersion') -eq $Expected) "Windows lists version $(Read-Value $uninstallKey 'DisplayVersion'), not $Expected"
  Assert ((Get-Item $app).VersionInfo.ProductVersion -eq $Expected) "the program is version $((Get-Item $app).VersionInfo.ProductVersion), not $Expected"
  $worker = & (Join-Path $program 'lectrice-pdf-worker.exe') --version
  Assert ($worker -eq $Expected) "the PDF worker is version $worker, not $Expected"
  Assert (Test-Path $startMenu) 'Lectrice is not in the Start menu'
  Assert ((Read-Value "$classes\Applications\lectrice.exe\shell\open\command" '') -eq $openCommand) '"Open with" does not start Lectrice'
  Assert ((Read-Value "$classes\Lectrice.pdf\shell\open\command" '') -eq $openCommand) "Lectrice's kind of PDF does not start Lectrice"
  Assert ((Get-Item "$classes\.pdf\OpenWithProgids").GetValueNames() -contains 'Lectrice.pdf') 'Lectrice is not offered for PDFs'
  Assert ((Get-DefaultPdfApp) -eq $defaultPdfApp) 'the installer changed which app opens PDFs'
  Write-Host "OK: $Expected is installed"
}

function Uninstall {
  Start-Process (Join-Path $program 'uninstall.exe') -ArgumentList '/S' -Wait
  # The uninstaller goes on as a copy of itself in another folder.
  for ($second = 0; $second -lt 60 -and ((Test-Path $program) -or (Test-Path $uninstallKey)); $second++) { Start-Sleep -Seconds 1 }
  Assert (-not (Test-Path $program)) "the uninstaller left: $(@(Get-ChildItem $program -Recurse -File -ErrorAction Ignore | ForEach-Object FullName) -join ', ')"
  foreach ($key in $uninstallKey, "$classes\Applications\lectrice.exe", "$classes\Lectrice.pdf") { Assert (-not (Test-Path $key)) "the uninstaller left $key" }
  Assert ((Get-Item "$classes\.pdf\OpenWithProgids" -ErrorAction Ignore)?.GetValueNames() -notcontains 'Lectrice.pdf') 'Lectrice is still offered for PDFs'
  Assert (-not (Test-Path $startMenu)) 'Lectrice is still in the Start menu'
  Assert ((Get-DefaultPdfApp) -eq $defaultPdfApp) 'the uninstaller changed which app opens PDFs'
}

# Every file of the user's data with its checksum: library, settings, places, voice, clips. Not the logs and the web view's own files.
function Get-Belongings {
  Get-ChildItem $data -Recurse -File | Where-Object { $_.FullName.Substring($data.Length) -notmatch '^\\(logs|EBWebView)\\' } | Sort-Object FullName |
    ForEach-Object { "$((Get-FileHash $_.FullName).Hash) $($_.FullName.Substring($data.Length))" }
}
function Assert-Kept([string[]] $Before, [string] $By) {
  $changes = @(Compare-Object $Before @(Get-Belongings) | ForEach-Object InputObject)
  Assert ($changes.Count -eq 0) "$By changed the user's data: $($changes -join ', ')"
  Write-Host "OK: $By kept all $($Before.Count) files of library, settings and voice"
}

function Start-SmokeTest([switch] $KeepClips) { & "$PSScriptRoot/smoke-test.ps1" $app -Loudspeaker:$Loudspeaker -KeepClips:$KeepClips }
function Read-Aloud { Start-SmokeTest; Assert ($LASTEXITCODE -eq 0) 'the smoke test failed' }
function Assert-Noticed([string] $Fault, [string] $Expected, [switch] $KeepClips) {
  Write-Host "-- $Fault, so the next test has to fail"
  $output = Start-SmokeTest -KeepClips:$KeepClips 6>&1 | Out-String
  Write-Host ($output.TrimEnd() -replace '(?m)^', '   ')
  Assert ($LASTEXITCODE -ne 0 -and $output -match $Expected) "the smoke test didn't notice: $Fault"
  Write-Host "OK: noticed"
}

Assert ([version] $OlderVersion -lt [version] $Version) "$OlderVersion is not older than $Version, so no update would be tried"
Assert (-not (Test-Path $program) -and -not (Test-Path $data)) 'Lectrice is or was on this machine, and this test would change its library'
$defaultPdfApp = Get-DefaultPdfApp

Step "$Version on a machine without Lectrice"
Install $Setup $Version
New-Item -ItemType Directory $data | Out-Null
Copy-Item $Voice (Join-Path $data 'models') -Recurse
Read-Aloud
$before = @(Get-Belongings)
Uninstall
Assert-Kept $before 'the uninstaller'
Remove-Item $data -Recurse -Force

Step "$Version over $OlderVersion"
Install $OlderSetup $OlderVersion
New-Item -ItemType Directory $data | Out-Null
Copy-Item $Voice (Join-Path $data 'models') -Recurse
Read-Aloud
$before = @(Get-Belongings)
Install $Setup $Version
Assert-Kept $before 'the update'
Read-Aloud
$books = @(Get-ChildItem (Join-Path $data 'library') -Recurse -File -Filter '*.pdf').Count
Assert ($books -eq 1) "the library has $books PDFs after the update, not the one from before"

Step 'Would the test notice a fault?'
$clips = Get-ChildItem $clipFolder -Recurse -File -Filter '*.wav'
foreach ($clip in $clips) {
  $bytes = [IO.File]::ReadAllBytes($clip.FullName)
  [Array]::Clear($bytes, 44, $bytes.Length - 44)
  [IO.File]::WriteAllBytes($clip.FullName, $bytes)
}
Assert-Noticed 'The clip of the first sentence is silent' 'is silent' -KeepClips
# A book that is in the library already needs neither the worker nor PDFium.
Remove-Item (Join-Path $data 'library'), $clipFolder -Recurse -Force
Rename-Item (Join-Path $program 'native\pdfium.dll') 'pdfium.gone'
Assert-Noticed 'pdfium.dll is missing' 'FAILED'
Rename-Item (Join-Path $program 'native\pdfium.gone') 'pdfium.dll'
Rename-Item (Join-Path $program 'lectrice-pdf-worker.exe') 'worker.gone'
Assert-Noticed 'The PDF worker is missing' 'FAILED'
Rename-Item (Join-Path $program 'worker.gone') 'lectrice-pdf-worker.exe'
Read-Aloud

Uninstall
Remove-Item $data -Recurse -Force
Write-Host "OK: $Version installs, reads aloud, updates $OlderVersion and leaves the library where it is"
exit 0
