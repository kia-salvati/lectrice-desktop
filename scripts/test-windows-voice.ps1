#Requires -Version 7
# Ends the voice program of an installed Lectrice while a book is read, and Lectrice itself, and closes the window in the middle of a long
# sentence. What has to hold: the app stays and reads on when the voice breaks, the voice goes when the app does, and closing never waits
# for a sentence. Lectrice has to be installed with its voice, as for scripts/smoke-test.ps1, which has to pass first.
# Usage: scripts/test-windows-voice.ps1 <lectrice.exe> [-Loudspeaker]
param(
  [Parameter(Mandatory)] [string] $Program,
  [switch] $Loudspeaker
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# A third one within ten minutes would switch the voice off, as it should.
$Kills = 2
$ClipsBeforeKill = 6
$NewVoiceSeconds = 30
# The listener may wait for the new program when nothing was ready yet, but not longer.
$LongestStillMs = 15000
$VoiceGoneSeconds = 5
$CloseInSentenceSeconds = 5
$VoiceBroke = 'The voice program broke'

. "$PSScriptRoot/windows-app.ps1"
$Program = (Resolve-Path $Program).Path
$programFolder = Split-Path $Program
$work = Join-Path ([IO.Path]::GetTempPath()) "lectrice-voice-test-$PID"
New-Item -ItemType Directory $work | Out-Null

# Enough to say for some minutes. No two lines are alike, or they would look like the headers of pages.
function New-Story {
  $who = 'keeper', 'captain', 'baker', 'teacher', 'painter', 'doctor', 'farmer', 'postman', 'gardener', 'sailor', 'clockmaker', 'cook'
  $did = 'painted', 'carried', 'counted', 'forgot', 'repaired', 'borrowed', 'cleaned', 'measured', 'described', 'returned'
  $what = 'wooden boat', 'copper lamp', 'old map', 'heavy rope', 'small window', 'silver bell', 'long ladder', 'broken clock', 'green door', 'empty basket'
  for ($line = 0; $line -lt $who.Count * $did.Count; $line++) {
    "The $($who[$line % $who.Count]) $($did[[Math]::Floor($line / $who.Count)]) the $($what[($line * 7 + 3) % $what.Count]) before the rain reached the harbour."
  }
}

# One sentence that takes the voice much longer than the window may take to close.
function New-LongSentence {
  $places = 'harbour', 'market', 'station', 'library', 'garden', 'mill', 'bridge', 'lighthouse', 'school', 'bakery', 'churchyard', 'valley', 'forest', 'river', 'island', 'castle'
  'On that long evening the keeper walked past the old boats by the quiet shore,'
  foreach ($place in $places) { "and then he went on to the $place, where nobody had lit a lamp since spring," }
  'and at last he came home.'
}

# Lectrice with a book of these lines that isn't in its library yet, once the voice is there. The caller keeps it in `$app`.
function Open-Book([string] $Name, [string[]] $Lines, [int] $Port) {
  $pdf = Join-Path $work "$Name.pdf"
  Write-Pdf $pdf $Lines
  Clear-Traces
  return Start-Lectrice $Program $pdf $Port
}
function Wait-Voice([string] $Text) {
  $null = Wait-Until $BookWaitSeconds "the book isn't in the library after $BookWaitSeconds s" { Test-BookInLibrary $Text }
  $null = Wait-Until $VoiceLoadSeconds "the voice program wasn't ready after $VoiceLoadSeconds s" { Test-Logged $VoiceReady }
}

function Get-ClipCount { @(Find-Clips).Count }
function Get-VoiceId { $ids = @(Get-VoiceProcesses | ForEach-Object ProcessId); if ($ids.Count -gt 1) { throw "$($ids.Count) voice programs run for one voice" }; $ids | Select-Object -First 1 }

# Sentences are made one after the other, so a missing number is a sentence that was lost.
function Assert-NoGap {
  $numbers = @(Find-Clips | ForEach-Object { [int] $_.BaseName } | Sort-Object)
  $missing = @($numbers[0]..$numbers[-1] | Where-Object { $_ -notin $numbers })
  if ($missing) { throw "sentences without a sound: $($missing -join ', ')" }
}

function Test-KilledVoice([Page] $Page) {
  for ($kill = 1; $kill -le $Kills; $kill++) {
    $clips = Get-ClipCount
    $old = Get-VoiceId
    Stop-Process -Id $old -Force
    $after = Wait-Until $NewVoiceSeconds "no new voice program came within $NewVoiceSeconds s" { $id = Get-VoiceId; $id -and $id -ne $old }
    $null = Wait-Until $ClipWaitSeconds 'the new voice program made nothing' { (Get-ClipCount) -ge $clips + 3 }
    Write-Host ('OK: voice program ended, time {0}: a new one came after {1:n1} s' -f $kill, $after)
  }
  # A new program could also come without a break, when nothing was being said just then.
  if (-not (Test-Logged $VoiceBroke)) { throw 'the voice was never ended during a sentence, so nothing is proven' }
  Assert-NoGap
  $stillMs = [Math]::Round($Page.Evaluate('Math.max(lectriceProbe.longestStillMs, performance.now() - lectriceProbe.lastMoveAt)'))
  if ($stillMs -gt $LongestStillMs) { throw "the page's sound stood still for $stillMs ms" }
  if ($meter -and $meter.SecondsSinceSound -gt $LongestStillMs / 1000) { throw "the loudspeaker has been silent for $($meter.SecondsSinceSound) s" }
  if (Get-Process WerFault -ErrorAction Ignore) { throw "Windows shows its own message about the voice program" }
  Write-Host "OK: the reading went on, no sentence was lost, and the longest wait was $stillMs ms"
}

function Test-KilledApp {
  if (-not (Get-VoiceProcesses)) { throw 'no voice program runs, so nothing is proven' }
  $app.Kill()
  $watch = [Diagnostics.Stopwatch]::StartNew()
  while (Get-VoiceProcesses) {
    if ($watch.Elapsed.TotalSeconds -gt $VoiceGoneSeconds) { throw "the voice program still runs $VoiceGoneSeconds s after Lectrice was ended" }
    Start-Sleep -Milliseconds 100
  }
  Write-Host ('OK: the voice program was gone {0:n1} s after Lectrice was ended' -f $watch.Elapsed.TotalSeconds)
  $left = Wait-Leftovers
  if ($left) { throw "still running after Lectrice was ended: $($left.Name -join ', ')" }
}

function Test-CloseInSentence {
  $voice = Get-Process -Id (Get-VoiceId)
  $loaded = $voice.CPU
  $null = Wait-Until 30 'the voice program has nothing to do' { $voice.Refresh(); $voice.CPU -gt $loaded + 1 }
  if (Get-ClipCount) { throw 'the sentence was ready before the window could be closed, so nothing is proven' }
  $closed = Close-Lectrice
  if (Get-ClipCount) { throw 'the window waited for the end of the sentence' }
  if ($closed -gt $CloseInSentenceSeconds) { throw ('closing in the middle of a sentence took {0:n1} s, {1} s are allowed' -f $closed, $CloseInSentenceSeconds) }
  Write-Host ('OK: closing in the middle of a sentence took {0:n1} s' -f $closed)
}

$app = $null
$meter = $null
try {
  $port = Find-FreePort
  $story = @(New-Story)
  $app = Open-Book 'story' $story $port
  Wait-Voice $story[0]
  $null = Wait-Until ($ClipsBeforeKill * 20) 'the voice makes no sentences' { (Get-ClipCount) -ge $ClipsBeforeKill }
  $page = Connect-Page $port
  Watch-Sound $page
  if ($Loudspeaker) {
    $meter = [LoudspeakerMeter]::Open($SoundLevel / 32767)
    if ($null -eq $meter) { throw 'Windows has no loudspeaker' }
  }
  $null = Start-Reading $page
  if ((Get-ClipCount) -gt $story.Count - 20) { throw 'the voice is nearly done with the book, so ending it proves nothing' }
  Test-KilledVoice $page
  Test-KilledApp

  $long = @(New-LongSentence)
  $app = Open-Book 'long' $long (Find-FreePort)
  Wait-Voice $long[0]
  Test-CloseInSentence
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
