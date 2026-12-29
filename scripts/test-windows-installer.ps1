#Requires -Version 7
# Tries a Windows installer the way a user meets it, without questions: install, read a PDF aloud (scripts/smoke-test.ps1), uninstall, and
# the library stays. Then an older release, and the new installer over it. Then the voice program is ended while it reads
# (scripts/test-windows-voice.ps1), and the installer and the uninstaller come several times while the app reads. It also breaks the installed app in
# several ways, and the smoke test has to notice each. It installs into the user's own folders, so it runs only on a machine where
# Lectrice has never been.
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

. "$PSScriptRoot/windows-app.ps1"
# From this version on the voice has a program of its own.
$VoiceProgramSince = [version] '0.4.0'
# The very first Play on a new machine takes longer than any later one: up to 965 ms on GitHub's.
$FirstVoiceWithinMs = 2000
# Whether a program that ends is still in the way depends on the moment, so these are tried several times while a book is read.
$TimesWhileReading = 5
$StoryLines = 120
$programFolder = Join-Path $env:LOCALAPPDATA 'Lectrice'
$appFile = Join-Path $programFolder 'lectrice.exe'
$voiceFile = Join-Path $programFolder 'lectrice-voice.exe'
$workerFile = Join-Path $programFolder 'lectrice-pdf-worker.exe'
$startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Lectrice.lnk'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectrice'
$classes = 'HKCU:\Software\Classes'
$openCommand = "`"$appFile`" `"%1`""

# None runs yet.
$app = $null
# What was wrong at a failure can only be seen later in what is kept of it.
trap { Save-Evidence; break }

function Step([string] $Text) { Write-Host "== $Text" }
function Assert([bool] $Holds, [string] $Otherwise) { if (-not $Holds) { throw $Otherwise } }
function Read-Value([string] $Key, [string] $Name) { if (Test-Path $Key) { (Get-Item $Key).GetValue($Name) } }

# Which app opens PDFs is the user's choice; Lectrice must never touch it.
function Get-DefaultPdfApp {
  $choice = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice'
  "$(Read-Value "$classes\.pdf" '')|$(Read-Value $choice 'ProgId')|$((Get-Item 'Registry::HKEY_CLASSES_ROOT\.pdf' -ErrorAction Ignore)?.GetValue(''))"
}

function Test-HasVoiceProgram([string] $Of) { [version] $Of -ge $VoiceProgramSince }

function Install([string] $Installer, [string] $Expected) {
  $run = Start-Process $Installer -ArgumentList '/S' -PassThru -Wait
  Assert ($run.ExitCode -eq 0) "the installer ended with code $($run.ExitCode)"
  $script:installed = $Expected
  foreach ($file in 'lectrice.exe', 'uninstall.exe', 'native\pdfium.dll', 'native\ffmpeg.exe', 'licenses\NOTICE.txt') {
    Assert (Test-Path (Join-Path $programFolder $file)) "$file wasn't installed"
  }
  Assert ((Read-Value $uninstallKey 'DisplayVersion') -eq $Expected) "Windows lists version $(Read-Value $uninstallKey 'DisplayVersion'), not $Expected"
  $says = (Get-Item $appFile).VersionInfo.ProductVersion
  Assert ($says -eq $Expected) "the program is version $says, not $Expected"
  foreach ($file in @($workerFile) + @(if (Test-HasVoiceProgram $Expected) { $voiceFile })) {
    Assert (Test-Path $file) "$(Split-Path $file -Leaf) wasn't installed"
    $says = & $file --version
    Assert ($says -eq $Expected) "$(Split-Path $file -Leaf) is version $says, not $Expected"
  }
  Assert (Test-Path $startMenu) 'Lectrice is not in the Start menu'
  Assert ((Read-Value "$classes\Applications\lectrice.exe\shell\open\command" '') -eq $openCommand) '"Open with" does not start Lectrice'
  Assert ((Read-Value "$classes\Lectrice.pdf\shell\open\command" '') -eq $openCommand) "Lectrice's kind of PDF does not start Lectrice"
  Assert ((Get-Item "$classes\.pdf\OpenWithProgids").GetValueNames() -contains 'Lectrice.pdf') 'Lectrice is not offered for PDFs'
  Assert ((Get-DefaultPdfApp) -eq $defaultPdfApp) 'the installer changed which app opens PDFs'
  Write-Host "OK: $Expected is installed"
}

function Uninstall {
  Start-Process (Join-Path $programFolder 'uninstall.exe') -ArgumentList '/S' -Wait
  # The uninstaller goes on as a copy of itself in another folder.
  for ($second = 0; $second -lt 60 -and ((Test-Path $programFolder) -or (Test-Path $uninstallKey)); $second++) { Start-Sleep -Seconds 1 }
  Assert (-not (Test-Path $programFolder)) "the uninstaller left: $(@(Get-ChildItem $programFolder -Recurse -File -ErrorAction Ignore | ForEach-Object FullName) -join ', ')"
  foreach ($key in $uninstallKey, "$classes\Applications\lectrice.exe", "$classes\Lectrice.pdf") { Assert (-not (Test-Path $key)) "the uninstaller left $key" }
  Assert ((Get-Item "$classes\.pdf\OpenWithProgids" -ErrorAction Ignore)?.GetValueNames() -notcontains 'Lectrice.pdf') 'Lectrice is still offered for PDFs'
  Assert (-not (Test-Path $startMenu)) 'Lectrice is still in the Start menu'
  Assert ((Get-DefaultPdfApp) -eq $defaultPdfApp) 'the uninstaller changed which app opens PDFs'
}

# Every file of the user's data with its checksum: library, settings, places, voice, clips. Not the logs and the web view's own files.
# While Lectrice runs, only the ones that nobody writes (`$Only`) can be read.
function Get-Belongings([string] $Only = '') {
  Get-ChildItem $data -Recurse -File | Where-Object { $path = $_.FullName.Substring($data.Length); $path -notmatch '^\\(logs|EBWebView)\\' -and $path -match $Only } | Sort-Object FullName |
    ForEach-Object { "$((Get-FileHash $_.FullName).Hash) $($_.FullName.Substring($data.Length))" }
}
function Assert-Kept([string[]] $Before, [string] $By) {
  $changes = @(Compare-Object $Before @(Get-Belongings) | ForEach-Object InputObject)
  Assert ($changes.Count -eq 0) "$By changed the user's data: $($changes -join ', ')"
  Write-Host "OK: $By kept all $($Before.Count) files of library, settings and voice"
}

function Start-SmokeTest([switch] $KeepClips, [int] $VoiceWithinMs = 1000) {
  & "$PSScriptRoot/smoke-test.ps1" $appFile -Loudspeaker:$Loudspeaker -KeepClips:$KeepClips -VoiceInApp:(-not (Test-HasVoiceProgram $installed)) -VoiceWithinMs $VoiceWithinMs
}
function Read-Aloud([int] $VoiceWithinMs = 1000) { Start-SmokeTest -VoiceWithinMs $VoiceWithinMs; Assert ($LASTEXITCODE -eq 0) 'the smoke test failed' }
function Assert-Noticed([string] $Fault, [string] $Expected, [switch] $KeepClips) {
  Write-Host "-- $Fault, so the next test has to fail"
  $output = Start-SmokeTest -KeepClips:$KeepClips 6>&1 | Out-String
  Write-Host ($output.TrimEnd() -replace '(?m)^', '   ')
  Assert ($LASTEXITCODE -ne 0 -and $output -match $Expected) "the smoke test didn't notice: $Fault"
  Write-Host "OK: noticed"
}

# Lectrice while it reads a long book aloud and makes speech ahead, stopped at another moment each time.
function Start-ReadingAloud {
  Clear-Traces
  $port = Find-FreePort
  $script:app = Start-Lectrice $appFile $story $port
  $null = Wait-Until $VoiceLoadSeconds "the voice program wasn't ready after $VoiceLoadSeconds s" { Test-Logged $VoiceReady }
  $null = Wait-Until $ClipWaitSeconds "the voice made nothing after $ClipWaitSeconds s" { @(Find-Clips).Count -ge 2 }
  $page = Connect-Page $port
  Watch-Sound $page
  $null = Start-Reading $page
  Start-Sleep -Milliseconds (Get-Random -Maximum 1500)
  Assert (@(Get-VoiceProcesses).Count -eq 1) 'no voice program runs'
}

# A fault of the voice: the test notices, the app stays open meanwhile (Wait-Until tells it when not) and its log names the reason.
function Assert-VoiceFault([string] $Fault, [string] $Logged) {
  Assert-Noticed $Fault "the voice program wasn't ready"
  Assert (Test-Logged $Logged) "the log doesn't say '$Logged' after: $Fault"
  Write-Host "OK: the app stayed open and its log says why"
}

Assert ([version] $OlderVersion -lt [version] $Version) "$OlderVersion is not older than $Version, so no update would be tried"
Assert (-not (Test-Path $programFolder) -and -not (Test-Path $data)) 'Lectrice is or was on this machine, and this test would change its library'
$defaultPdfApp = Get-DefaultPdfApp

Step "$Version on a machine without Lectrice"
Install $Setup $Version
New-Item -ItemType Directory $data | Out-Null
Copy-Item $Voice (Join-Path $data 'models') -Recurse
Read-Aloud $FirstVoiceWithinMs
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

if (Test-HasVoiceProgram $Version) {
  Step 'The voice program ends, and so does the app'
  & "$PSScriptRoot/test-windows-voice.ps1" $appFile -Loudspeaker:$Loudspeaker
  Assert ($LASTEXITCODE -eq 0) 'the test of the voice program failed'

  # Where a reader is in a book changes while it is read; the books and the voice files never do.
  function Get-Kept { $kept = @(Get-Belongings '^\\(library\\.*\.pdf|models\\.*)$'); Assert ($kept.Count -ge 2) 'no books and voice files were found'; $kept }
  $story = Join-Path ([IO.Path]::GetTempPath()) "lectrice-installer-test-$PID.pdf"
  Write-Pdf $story @(New-Story $StoryLines)

  $original = (Get-FileHash $voiceFile).Hash
  for ($time = 1; $time -le $TimesWhileReading; $time++) {
    Step "$Version over $Version while it reads, time $time of $TimesWhileReading"
    # One byte more changes nothing in what the program does, and shows whether the installer really wrote its own.
    Add-Content $voiceFile ([byte[]] @(0)) -AsByteStream
    Start-ReadingAloud
    $before = @(Get-Kept)
    Install $Setup $Version
    Assert ((Get-FileHash $voiceFile).Hash -eq $original) "the installer didn't replace lectrice-voice.exe"
    Assert (-not (Wait-Leftovers)) 'the Lectrice from before the update still runs'
    Assert (-not (Compare-Object $before @(Get-Kept))) "the installer changed the user's books or voice"
  }

  for ($time = 1; $time -le $TimesWhileReading; $time++) {
    Step "Uninstalled while it reads, time $time of $TimesWhileReading"
    Start-ReadingAloud
    $before = @(Get-Kept)
    Uninstall
    Assert (-not (Wait-Leftovers)) 'Lectrice still runs after it was uninstalled'
    Assert (-not (Compare-Object $before @(Get-Kept))) "the uninstaller changed the user's books or voice"
    Write-Host 'OK: nothing of the program stayed, and the books and the voice did'
    Install $Setup $Version
  }

  Step 'The voice program is held by another program'
  $programs = @(Get-ChildItem $programFolder -Recurse -File | Get-FileHash | ForEach-Object Hash)
  $held = [IO.File]::Open($voiceFile, 'Open', 'Read', 'Read')
  try { $run = Start-Process $Setup -ArgumentList '/S' -PassThru -Wait } finally { $held.Dispose() }
  Assert ($run.ExitCode -ne 0) 'the installer ended as if all were well, and could not write the voice program'
  Assert (-not (Compare-Object $programs @(Get-ChildItem $programFolder -Recurse -File | Get-FileHash | ForEach-Object Hash))) 'the installer gave up, but only after it had changed the program'
  Write-Host "OK: the installer said so (code $($run.ExitCode)) and changed nothing"
  Remove-Item $story
}
Read-Aloud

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
Rename-Item (Join-Path $programFolder 'native\pdfium.dll') 'pdfium.gone'
Assert-Noticed 'pdfium.dll is missing' 'FAILED'
Rename-Item (Join-Path $programFolder 'native\pdfium.gone') 'pdfium.dll'
Rename-Item $workerFile 'worker.gone'
Assert-Noticed 'The PDF worker is missing' 'FAILED'
Rename-Item (Join-Path $programFolder 'worker.gone') 'lectrice-pdf-worker.exe'
if (Test-HasVoiceProgram $Version) {
  Rename-Item $voiceFile 'voice.gone'
  Assert-VoiceFault 'The voice program is missing' 'The voice program is missing'
  # Any program that doesn't answer with the app's version.
  Copy-Item (Join-Path $env:SystemRoot 'System32\whoami.exe') $voiceFile
  Assert-VoiceFault 'The voice program is of another build' 'is of another build'
  Move-Item (Join-Path $programFolder 'voice.gone') $voiceFile -Force

  $model = Get-ChildItem (Join-Path $data 'models') -Recurse -File -Filter 'model*.onnx' | Select-Object -First 1
  Copy-Item $model.FullName "$($model.FullName).whole"
  $file = [IO.File]::OpenWrite($model.FullName)
  $file.SetLength($model.Length / 2)
  $file.Dispose()
  Assert-VoiceFault 'Half of the voice file is missing' '"trouble":"VoiceFiles"'
  Move-Item "$($model.FullName).whole" $model.FullName -Force
}
Read-Aloud

Uninstall
Remove-Item $data -Recurse -Force
Write-Host "OK: $Version installs, reads aloud, updates $OlderVersion and leaves the library where it is"
exit 0
