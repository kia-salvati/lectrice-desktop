#Requires -Version 7
# Starts an installed Lectrice on Windows, gives it an invented PDF, and waits for the book in its library. That needs the window, the page,
# the core, the PDF worker and PDFium to work together. Then it presses the space bar and listens on three levels:
#   1. the core made a clip for the first sentence, and it isn't silent,
#   2. the page's sound element moves on, soon after the key,
#   3. the loudspeaker gets the sound, soon after the key (only when the machine has one, see run-in-remote-session.ps1).
# At the end it closes the window; no process may stay.
# Lectrice has to be installed with its voice (scripts/test-windows-installer.ps1 does that). It uses the user's own library, so it runs
# only where none of value is.
# With LECTRICE_EVIDENCE set to a folder, a failure leaves the log, the list of processes and a picture of the screen there.
# Usage: scripts/smoke-test.ps1 <lectrice.exe> [-Loudspeaker] [-KeepClips] [-VoiceInApp] [-VoiceWithinMs <n>]
param(
  [Parameter(Mandatory)] [string] $Program,
  # Level 3 has to pass. Without it, level 3 is left out.
  [switch] $Loudspeaker,
  # Clips of an earlier start stay. Usually they go first, so that this start has to make its own.
  [switch] $KeepClips,
  # A version before 0.4.0: its voice has no program of its own.
  [switch] $VoiceInApp,
  # From Play to the sound, for the page and for the loudspeaker.
  [int] $VoiceWithinMs = 1000
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$WaitBeforePlaySeconds = 5
$WorkerInUse = 'PDFs are read in the worker program'
$ExporterReady = 'Audio exporter ready'
$Sentence = 'The lighthouse keeper counted eleven boats before the evening rain.'

. "$PSScriptRoot/windows-app.ps1"
$Program = (Resolve-Path $Program).Path
$programFolder = Split-Path $Program
$work = Join-Path ([IO.Path]::GetTempPath()) "lectrice-smoke-$PID"
New-Item -ItemType Directory $work | Out-Null

Clear-Traces -KeepClips:$KeepClips
$pdf = Join-Path $work 'smoke.pdf'
Write-Pdf $pdf $Sentence
$port = Find-FreePort

$app = $null
$meter = $null
try {
  $app = Start-Lectrice $Program $pdf $port

  $bookAfter = Wait-Until $BookWaitSeconds "the book isn't in the library after $BookWaitSeconds s" { Test-BookInLibrary $Sentence }
  # Without its worker beside it, the app would load PDFium itself.
  $null = Wait-Until 30 "the PDF worker wasn't used" { Test-Logged $WorkerInUse }
  $null = Wait-Until 30 "the FFmpeg that comes with Lectrice doesn't run" { Test-Logged $ExporterReady }
  Write-Host ('OK: the page and the PDF worker brought the book into the library after about {0:n0} s' -f $bookAfter)

  if (-not $VoiceInApp) {
    $null = Wait-Until $VoiceLoadSeconds "the voice program wasn't ready after $VoiceLoadSeconds s" { Test-Logged $VoiceReady }
    $commands = @(Get-VoiceProcesses | ForEach-Object CommandLine)
    $path = Join-Path $programFolder 'lectrice-voice.exe'
    # Every program of this computer can read a command line, so it says nothing of a book or a folder.
    if ($commands.Count -ne 1 -or $commands[0] -ne "`"$path`" --parent-pid $($app.Id)") { throw "not the voice program that was expected: $($commands -join ' | ')" }
    Write-Host 'OK: the voice runs in its own program'
  }
  $null = Wait-Until $ClipWaitSeconds "there is no sound for the first sentence after $ClipWaitSeconds s" { Find-Clips }
  $highest = (Find-Clips | ForEach-Object { Get-HighestSample $_.FullName } | Measure-Object -Maximum).Maximum
  if ($highest -le $SoundLevel) { throw "the clip of the first sentence is silent (highest sample $highest)" }
  Write-Host "OK, level 1: the voice made a clip, its highest sample is $highest of 32767"

  $page = Connect-Page $port
  Watch-Sound $page
  if ($Loudspeaker) {
    $meter = [LoudspeakerMeter]::Open($SoundLevel / 32767)
    if ($null -eq $meter) { throw 'Windows has no loudspeaker' }
  }
  Start-Sleep -Seconds $WaitBeforePlaySeconds
  if ($meter -and $meter.HeardAt -ne 0) { throw 'the loudspeaker played something before Play' }

  $pressedAt = Start-Reading $page
  $movedMs = [Math]::Round($page.Evaluate('lectriceProbe.movedAt - lectriceProbe.keyAt'))
  if ($page.Evaluate('lectriceProbe.isMuted')) { throw "the page's sound is switched off" }
  if ($movedMs -gt $VoiceWithinMs) { throw "the page's sound moved $movedMs ms after Play, $VoiceWithinMs ms are allowed" }
  $null = Wait-Until 5 "the page's sound stopped at once" { $page.Evaluate('lectriceProbe.position > 1') }
  Write-Host "OK, level 2: the page's sound moved on $movedMs ms after Play"

  if ($meter) {
    $null = Wait-Until $ListenSeconds "nothing came to the loudspeaker within $ListenSeconds s after Play" { $meter.HeardAt -ne 0 }
    $heardMs = [Math]::Round(($meter.HeardAt - $pressedAt) * 1000 / [Diagnostics.Stopwatch]::Frequency)
    if ($heardMs -gt $VoiceWithinMs) { throw "the voice came $heardMs ms after Play, $VoiceWithinMs ms are allowed" }
    Write-Host "OK, level 3: the voice came to the loudspeaker $heardMs ms after Play"
  } else { Write-Host 'Level 3 left out: no loudspeaker' }

  $memory = Get-Process lectrice, lectrice-voice -ErrorAction Ignore | ForEach-Object { '{0} {1:n0} MB' -f $_.Name, ($_.WorkingSet64 / 1MB) }
  $asked = @(Read-SoundRequests | Where-Object Method -eq 'OPTIONS').Count
  Write-Host "Memory while reading: $($memory -join ', '). Sounds the web view asked for permission first: $asked"

  $closed = Close-Lectrice
  Write-Host ('OK: the window closed after {0:n1} s and no process stayed' -f $closed)
} catch {
  Write-Host "FAILED: $($_.Exception.Message)"
  Save-Evidence
  exit 1
} finally {
  if ($meter) { $meter.Dispose() }
  Stop-Lectrice
  Remove-Item $work -Recurse -Force -ErrorAction Ignore
}
exit 0
