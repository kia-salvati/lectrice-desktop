#Requires -Version 7
# Listens to an installed Lectrice for some minutes, at Windows' own mixer. Trials, each with its own line in the result:
#   pauses        how long it is quiet between sentences and paragraphs (measured only),
#   permission    how often the web view asks with OPTIONS before it fetches a sound, and what that costs (measured only),
#   speed         200 single and quick changes of the speed: the voice has to go on,
#   page's end    the process that draws the page is ended: the reading has to go on without Play. WebView2 may show a page of its own
#                 first, with a button to load ours again; the trial presses it, and says so.
# A red line says whose fault it is: "FAULT OF LECTRICE" was measured and is wrong; "NOT MEASURED" means that the script or the machine
# didn't get so far, and says nothing about Lectrice. Before the trials the script pauses the reading once, to prove that it notices silence.
# It installs Lectrice, so it runs only on a machine where Lectrice has never been.
# Usage: scripts/test-windows-reading.ps1 <setup.exe> <version> <folder of scripts/fetch-voice.sh>
param(
  [Parameter(Mandatory)] [string] $Setup,
  [Parameter(Mandatory)] [string] $Version,
  [Parameter(Mandatory)] [string] $Voice
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# About 25 minutes at 1x. A paragraph has so many sentences.
$StoryLines = 360
$ParagraphLines = 5
# The voice must stay ahead of the reading, or "Preparing audio" would look like a stop. A minute after a book was opened the core makes nothing
# more ahead until somebody listens: 43 sentences on GitHub's machine.
$ClipsBeforePlay = 25
$PrepareSeconds = 90
$PauseListenSeconds = 90
$ControlPauseSeconds = 5
# Quieter for so long, while nobody paused, is a stop. The longest wanted pause is 1.1 s.
$LongestQuietSeconds = 4
$SpeedChanges = 200
$SlowestRate = 0.75
$FastestRate = 2
# The same presses in every run.
$Seed = 39
$BackByItselfSeconds = 10
$BackAfterReloadSeconds = 30
# "Natural", the start value (shared-cases/pauses.json in the main repo).
$WantedPauseMs = [ordered] @{ sentence = 400; paragraph = 700 }
# From this version on the reading goes on after the end of the page.
$GoesOnSince = [version] '0.4.0'

. "$PSScriptRoot/windows-app.ps1"
$programFolder = Join-Path $env:LOCALAPPDATA 'Lectrice'
$work = Join-Path ([IO.Path]::GetTempPath()) "lectrice-reading-test-$PID"

class LectriceFault : Exception { LectriceFault([string] $text) : base($text) { } }
$results = [Collections.Generic.List[string]]::new()
$isRed = $false

# Runs one trial, which answers what it measured. One that only measures never makes the run red.
function Invoke-Trial([string] $Name, [scriptblock] $Trial, [switch] $OnlyMeasures) {
  Write-Host "== $Name"
  try { $line = "GOOD, ${Name}: $(& $Trial)" } catch {
    $isFault = $_.Exception -is [LectriceFault] -or ($app -and $app.HasExited)
    $line = if ($isFault) { "FAULT OF LECTRICE, ${Name}: $_" } else { "NOT MEASURED (the script or the machine), ${Name}: $_ [line $($_.InvocationInfo.ScriptLineNumber)]" }
    if (-not $OnlyMeasures) { $script:isRed = $true }
    Save-Evidence
  }
  $results.Add($line)
  Write-Host $line
}

function Get-Middle([double[]] $Numbers) { $sorted = @($Numbers | Sort-Object); $sorted[[Math]::Floor(($sorted.Count - 1) / 2)] }
function Format-Numbers([double[]] $Numbers) {
  $sorted = @($Numbers | Sort-Object)
  '{0:n0} ms in the middle, 90 % up to {1:n0}, {2:n0} to {3:n0}, {4} times' -f (Get-Middle $sorted), $sorted[[Math]::Ceiling($sorted.Count * 0.9) - 1], $sorted[0], $sorted[-1], $sorted.Count
}

# The sentence that was heard last, as the page told the core. -1: none yet.
function Get-Place { $saved = @(Read-LogEvents | Where-Object { $_.message -eq 'saving reading position' }); if ($saved) { $saved[-1].sentence_id } else { -1 } }

# The kind of pause after each sentence of the book, in their order. The book has no titles.
function Get-PauseKinds {
  $document = Get-ChildItem (Join-Path $data 'library') -Recurse -File -Filter 'document.json' | Select-Object -First 1 | Get-Content -Raw | ConvertFrom-Json -AsHashtable
  foreach ($block in $document.blocks) {
    for ($sentence = 1; $sentence -lt $block.sentences.Count; $sentence++) { 'sentence' }
    'paragraph'
  }
}

function Measure-Pauses([long] $PlayedAt) {
  $kinds = @(Get-PauseKinds)
  # A sentence of this book takes about four seconds, so a quiet part soon after another one is a breath inside a sentence.
  $pauses = [Collections.Generic.List[object]]::new()
  foreach ($part in $meter.Quiet.Since($PlayedAt)) {
    if ($part.Ms -ge 250 -and $part.AtSeconds -gt 1 -and ($pauses.Count -eq 0 -or $part.AtSeconds - $pauses[-1].AtSeconds -gt 2.5)) { $pauses.Add($part) }
  }
  $place = Get-Place
  if ([Math]::Abs($pauses.Count - $place) -gt 1) { throw "$($pauses.Count) pauses were heard, but the page is at sentence $place, so nobody knows which is which" }
  $byKind = [ordered] @{}
  for ($index = 0; $index -lt [Math]::Min($pauses.Count, $kinds.Count); $index++) { $byKind[$kinds[$index]] = @($byKind[$kinds[$index]]) + @($pauses[$index].Ms) }
  $said = foreach ($kind in $WantedPauseMs.Keys) {
    $heard = @($byKind[$kind] | Where-Object { $null -ne $_ })
    if ($heard) { "after a $kind (wanted $($WantedPauseMs[$kind])) $(Format-Numbers $heard)" }
  }
  $said -join '; '
}

function Measure-Permission {
  $requests = @(Read-SoundRequests)
  $fetched = @($requests | Where-Object Method -eq 'GET').Count
  if ($fetched -lt 5) { throw "the log names only $fetched sounds" }
  $asked = @($requests | Where-Object Method -eq 'OPTIONS')
  if (-not $asked) { return "never asked before $fetched sounds" }
  # From the moment the question reached Lectrice to the moment the request for the sound did.
  $costs = foreach ($question in $asked) {
    $sound = $requests | Where-Object { $_.Method -eq 'GET' -and $_.Sentence -eq $question.Sentence -and $_.At -ge $question.At } | Select-Object -First 1
    if ($sound) { ($sound.At - $question.At).TotalMilliseconds - $sound.ServerMs + $question.ServerMs }
  }
  "asked $($asked.Count) times before $fetched sounds, each cost $(Format-Numbers @($costs)) (more than 5 in the middle is too much)"
}

# Fails when the voice has stopped by itself, and tells what brings it back.
function Assert-Heard([string] $When) {
  $quiet = $meter.SecondsSinceSound
  if ($quiet -le $LongestQuietSeconds) { return }
  $sound = $page.Evaluate('lectriceProbe.sound()')
  $state = $sound | ConvertTo-Json -Compress
  if ($sound.isPreparing) { throw "the voice is made too slowly on this machine, so the reading waits ${When}: $state" }
  if ((Get-Place) -ge $StoryLines - 3) { throw "the book ended ${When}" }
  $null = [Keyboard]::Press([Keyboard]::Space)
  Start-Sleep -Milliseconds 700
  $null = [Keyboard]::Press([Keyboard]::Space)
  Start-Sleep -Seconds 5
  $after = if ($meter.SecondsSinceSound -lt 2) { 'After the space bar twice it read on.' } else { 'The space bar twice did not bring it back.' }
  throw [LectriceFault]::new(('nothing was heard for {0:n1} s {1}, and nobody had paused. The page said: {2}. {3}' -f $quiet, $When, $state, $after))
}

function Test-SpeedChanges {
  $random = [Random]::new($Seed)
  $from = Get-Place
  $startedAt = [Diagnostics.Stopwatch]::GetTimestamp()
  $presses = 0
  $strayed = 0
  $percent = [Math]::Round($page.Evaluate('lectriceProbe.sound().rate') * 100)
  for ($change = 1; $change -le $SpeedChanges; $change++) {
    if (-not [Keyboard]::BringToFront($app.MainWindowHandle)) { throw 'another window took the keys' }
    $count = if ($change % 2) { 1 } else { $random.Next(4, 9) }
    for ($press = 0; $press -lt $count; $press++) {
      $isFaster = if ($percent -le $SlowestRate * 100) { $true } elseif ($percent -ge $FastestRate * 100) { $false } else { $random.Next(2) -eq 1 }
      $null = [Keyboard]::Press(($isFaster ? [Keyboard]::F : [Keyboard]::S))
      $percent += $isFaster ? 5 : -5
      $presses++
      Start-Sleep -Milliseconds 50
    }
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $listenMs = $random.Next(500, 3000)
    while ($watch.ElapsedMilliseconds -lt $listenMs) { Assert-Heard "at change $change of $SpeedChanges"; Start-Sleep -Milliseconds 100 }
    $shown = [Math]::Round($page.Evaluate('lectriceProbe.sound().rate') * 100)
    if ($shown -ne $percent) { $strayed++; $percent = $shown }
  }
  # A stop at the very last change shows only now.
  $watch = [Diagnostics.Stopwatch]::StartNew()
  while ($watch.Elapsed.TotalSeconds -lt $LongestQuietSeconds + 2) { Assert-Heard 'after the last change'; Start-Sleep -Milliseconds 100 }
  if ($strayed -gt $SpeedChanges / 10) { throw "after $strayed of $SpeedChanges changes the speed wasn't the one of the keys, so too few came through" }
  $read = (Get-Place) - $from
  if ($read -lt 20) { throw [LectriceFault]::new("the page came only $read sentences further during $SpeedChanges changes") }
  $longest = ($meter.Quiet.Since($startedAt) | Measure-Object -Property Ms -Maximum).Maximum
  'the voice went on through {0} changes ({1} presses) and {2} sentences; it was quiet for {3:n0} ms at most; other speed than the keys said: {4} times' -f $SpeedChanges, $presses, $read, $longest, $strayed
}

# Answers how long after the moment the voice is heard again, or nothing. What still sounds in the first second is of before.
function Wait-VoiceBack([Diagnostics.Stopwatch] $Watch, [int] $Seconds) {
  $until = $Watch.Elapsed.TotalSeconds + $Seconds
  while ($Watch.Elapsed.TotalSeconds -lt $until) {
    if ($app.HasExited) { throw "Lectrice ended with its page (code $($app.ExitCode))" }
    if ($Watch.Elapsed.TotalSeconds -gt 1.5 -and $meter.SecondsSinceSound -lt 0.1) { return $Watch.Elapsed.TotalSeconds }
    Start-Sleep -Milliseconds 50
  }
}

function Test-PageEnd([int] $Port) {
  if ($meter.SecondsSinceSound -gt 2) { throw 'the book is not being read, so nothing would be proven' }
  $renderers = @(Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" | Where-Object { $_.CommandLine -like "*$AppId*" -and $_.CommandLine -like '*--type=renderer*' })
  if (-not $renderers) { throw 'the process that draws the page was not found' }
  $before = Get-Place
  $endedAt = [datetime]::UtcNow
  $watch = [Diagnostics.Stopwatch]::StartNew()
  Stop-Process -Id $renderers.ProcessId -Force
  $how = 'by itself'
  $back = Wait-VoiceBack $watch $BackByItselfSeconds
  if ($null -eq $back) {
    # WebView2 shows "This page is having a problem" then, with the button "Refresh" in focus. Its debugging port may name no page meanwhile.
    $how = 'after Enter on "Refresh" in the page that WebView2 shows (not by itself)'
    if (-not [Keyboard]::BringToFront($app.MainWindowHandle)) { throw 'another window took the keys' }
    $null = [Keyboard]::Press([Keyboard]::Enter)
    $watch.Restart()
    $back = Wait-VoiceBack $watch $BackAfterReloadSeconds
  }
  # A page that is loaded asks for this first.
  $isLoaded = [bool] (Read-LogEvents | Where-Object { $_.message -eq 'finished processing request' -and $_.span.path -eq '/api/health' -and $_.timestamp -gt $endedAt })
  if (-not $isLoaded) { throw "Lectrice's page was not loaded again, $how" }
  if ($null -eq $back) { throw [LectriceFault]::new("the reading didn't go on within $BackAfterReloadSeconds s $how, sentence $before") }
  if ((Connect-Page $Port).Evaluate('typeof globalThis.lectriceProbe') -ne 'undefined') { throw 'the page is still the one from before, so nothing was proven' }
  $after = Read-SoundRequests | Where-Object { $_.Method -eq 'GET' -and $_.At -gt $endedAt } | Select-Object -First 1 -ExpandProperty Sentence
  if ($null -eq $after) { throw 'the log names no sound after the end of the page' }
  # The place may have been saved a moment before the page ended, or not yet.
  if ([Math]::Abs($after - $before) -gt 1) { throw [LectriceFault]::new("the reading went on $how at sentence $after, not at $before") }
  'the reading went on without Play, {0}, after {1:n1} s, at sentence {2} (before: {3})' -f $how, $back, $after, $before
}

if ((Test-Path $programFolder) -or (Test-Path $data)) { throw 'Lectrice is or was on this machine, and this test would change its library' }
New-Item -ItemType Directory $work | Out-Null
$app = $null
$meter = $null
$page = $null
$playedAt = 0
$port = Find-FreePort
try {
  Invoke-Trial 'the start' {
    $run = Start-Process $Setup -ArgumentList '/S' -PassThru -Wait
    if ($run.ExitCode -ne 0) { throw "the installer ended with code $($run.ExitCode)" }
    New-Item -ItemType Directory $data | Out-Null
    Copy-Item $Voice (Join-Path $data 'models') -Recurse
    $story = @(New-Story $StoryLines)
    $pdf = Join-Path $work 'story.pdf'
    # An empty line after each paragraph.
    Write-Pdf $pdf @(for ($line = 0; $line -lt $story.Count; $line++) { $story[$line]; if (($line + 1) % $ParagraphLines -eq 0) { '' } })
    $script:app = Start-Lectrice (Join-Path $programFolder 'lectrice.exe') $pdf $port
    $null = Wait-Until $BookWaitSeconds "the book isn't in the library after $BookWaitSeconds s" { Test-BookInLibrary $story[0] }
    $prepared = Wait-Until $PrepareSeconds "the voice made fewer than $ClipsBeforePlay sentences in $PrepareSeconds s" { @(Find-Clips).Count -ge $ClipsBeforePlay }

    $script:page = Connect-Page $port
    Watch-Sound $page
    $script:meter = [LoudspeakerMeter]::Open($SoundLevel / 32767)
    if ($null -eq $meter) { throw 'Windows has no loudspeaker' }
    $script:playedAt = Start-Reading $page
    $null = Wait-Until $ListenSeconds 'nothing comes to the loudspeaker' { $meter.HeardAt -ne 0 }
    'the voice made {0} sentences in {1:n0} s and reads' -f $ClipsBeforePlay, $prepared
  }
  if (-not $isRed) {
    Start-Sleep -Seconds $PauseListenSeconds
    Invoke-Trial 'pauses' { Measure-Pauses $playedAt } -OnlyMeasures
    Invoke-Trial 'permission' { Measure-Permission } -OnlyMeasures
    Invoke-Trial 'the script notices silence' {
      $pausedAt = [Keyboard]::Press([Keyboard]::Space)
      Start-Sleep -Seconds $ControlPauseSeconds
      $null = [Keyboard]::Press([Keyboard]::Space)
      Start-Sleep -Seconds 3
      $longest = ($meter.Quiet.Since($pausedAt) | Measure-Object -Property Ms -Maximum).Maximum
      if ($longest -lt $LongestQuietSeconds * 1000) { throw "a pause of $ControlPauseSeconds s was heard as $longest ms" }
      'a pause of {0} s was heard as {1:n0} ms' -f $ControlPauseSeconds, $longest
    }
  }
  if (-not $isRed) {
    Invoke-Trial 'speed' { Test-SpeedChanges }
    if ([version] $Version -ge $GoesOnSince) { Invoke-Trial "page's end" { Test-PageEnd $port } }
  }
} finally {
  if ($meter) { $meter.Dispose() }
  Stop-Lectrice
  Remove-Item $work -Recurse -Force -ErrorAction Ignore
}
Write-Host '== Result'
$results | ForEach-Object { Write-Host $_ }
if ($isRed) { throw "not everything went on: $(@($results | Where-Object { $_ -notlike 'GOOD*' }) -join ' | ')" }
