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
# Usage: scripts/smoke-test.ps1 <lectrice.exe> [-Loudspeaker] [-KeepClips]
param(
  [Parameter(Mandatory)] [string] $Program,
  # Level 3 has to pass. Without it, level 3 is left out.
  [switch] $Loudspeaker,
  # Clips of an earlier start stay. Usually they go first, so that this start has to make its own.
  [switch] $KeepClips
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$AppId = 'app.lectrice.desktop'
$BookWaitSeconds = 90
$ClipWaitSeconds = 90
$WaitBeforePlaySeconds = 5
$VoiceWithinMs = 1000
$ListenSeconds = 30
$CloseWaitSeconds = 20
# Of 32767, as in smoke-test.sh.
$SoundLevel = 300
$WorkerInUse = 'PDFs are read in the worker program'
$ExporterReady = 'Audio exporter ready'
$Sentence = 'The lighthouse keeper counted eleven boats before the evening rain.'
$PageTitle = 'Lectrice'

$data = Join-Path $env:LOCALAPPDATA $AppId
$clipFolder = Join-Path $data 'cache\audio'
$programFolder = Split-Path (Resolve-Path $Program).Path
$work = Join-Path ([IO.Path]::GetTempPath()) "lectrice-smoke-$PID"
New-Item -ItemType Directory $work | Out-Null

Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

public static class Keyboard {
  [StructLayout(LayoutKind.Sequential)] struct KeyInput { public ushort Key; public ushort Scan; public uint Flags; public uint Time; public IntPtr Extra; }
  [StructLayout(LayoutKind.Explicit, Size = 40)] struct Input { [FieldOffset(0)] public uint Type; [FieldOffset(8)] public KeyInput Key; }
  const uint TypeKeyboard = 1, KeyUp = 2;
  const ushort Alt = 0x12, Space = 0x20;
  [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, Input[] inputs, int size);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();

  static void Send(ushort key, uint flags) {
    var input = new Input { Type = TypeKeyboard, Key = new KeyInput { Key = key, Flags = flags } };
    if (SendInput(1, new[] { input }, Marshal.SizeOf<Input>()) != 1) throw new Exception("Windows took no key: error " + Marshal.GetLastWin32Error());
  }

  // Windows lets a program put another window in front only while the Alt key is down (or when it had the last input itself).
  public static bool BringToFront(IntPtr window) {
    if (GetForegroundWindow() == window) return true;
    Send(Alt, 0);
    SetForegroundWindow(window);
    Send(Alt, KeyUp);
    Thread.Sleep(300);
    return GetForegroundWindow() == window;
  }

  // Answers the moment of the press, as Stopwatch counts.
  public static long PressSpace() {
    Send(Space, 0);
    var pressed = Stopwatch.GetTimestamp();
    Send(Space, KeyUp);
    return pressed;
  }
}

// What Windows sends to its usual loudspeaker: the highest level since the last look, from the mixer itself.
public sealed class LoudspeakerMeter : IDisposable {
  [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class DeviceEnumerator { }
  [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IDeviceEnumerator { int EnumAudioEndpoints(int flow, int state, out IntPtr devices); [PreserveSig] int GetDefaultAudioEndpoint(int flow, int role, out IDevice device); }
  [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IDevice { [PreserveSig] int Activate(ref Guid id, int context, IntPtr parameters, [MarshalAs(UnmanagedType.IUnknown)] out object found); }
  [ComImport, Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IMeter { [PreserveSig] int GetPeakValue(out float peak); }

  readonly float level;
  readonly Thread thread;
  readonly ManualResetEventSlim isOpen = new ManualResetEventSlim();
  Exception failure;
  volatile bool hasLoudspeaker, isDone;
  long heardAt;
  float highest;

  // Null when Windows has no loudspeaker.
  public static LoudspeakerMeter Open(float level) {
    var meter = new LoudspeakerMeter(level);
    meter.isOpen.Wait();
    if (meter.failure != null) throw meter.failure;
    return meter.hasLoudspeaker ? meter : null;
  }

  LoudspeakerMeter(float level) {
    this.level = level;
    thread = new Thread(Watch) { IsBackground = true, Priority = ThreadPriority.AboveNormal };
    // Windows' sound objects stay in the thread that made them.
    if (OperatingSystem.IsWindows()) thread.SetApartmentState(ApartmentState.MTA);
    thread.Start();
  }

  static IMeter Find() {
    IDevice device;
    if (((IDeviceEnumerator)new DeviceEnumerator()).GetDefaultAudioEndpoint(0, 1, out device) != 0) return null;
    var id = typeof(IMeter).GUID;
    object found;
    Marshal.ThrowExceptionForHR(device.Activate(ref id, 23, IntPtr.Zero, out found));
    return (IMeter)found;
  }

  void Watch() {
    IMeter meter = null;
    try { meter = Find(); } catch (Exception error) { failure = error; }
    hasLoudspeaker = meter != null;
    isOpen.Set();
    while (meter != null && !isDone) {
      float peak;
      if (meter.GetPeakValue(out peak) == 0) {
        if (peak > highest) highest = peak;
        if (peak > level && Interlocked.Read(ref heardAt) == 0) Interlocked.Exchange(ref heardAt, Stopwatch.GetTimestamp());
      }
      Thread.Sleep(5);
    }
  }

  // 0 while nothing was heard.
  public long HeardAt { get { return Interlocked.Read(ref heardAt); } }
  public float Highest { get { return highest; } }
  public void Dispose() { isDone = true; thread.Join(); }
}
'@

# A one-page PDF with a correct cross-reference table.
function Write-Pdf([string] $File) {
  $text = "BT /F1 12 Tf 72 700 Td ($Sentence) Tj ET"
  $objects = @(
    '<< /Type /Catalog /Pages 2 0 R >>'
    '<< /Type /Pages /Kids [3 0 R] /Count 1 >>'
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>'
    "<< /Length $($text.Length) >>`nstream`n$text`nendstream"
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>'
  )
  $pdf = "%PDF-1.4`n"
  $table = "xref`n0 $($objects.Count + 1)`n0000000000 65535 f `n"
  for ($index = 0; $index -lt $objects.Count; $index++) {
    $table += "{0:d10} 00000 n `n" -f $pdf.Length
    $pdf += "$($index + 1) 0 obj`n$($objects[$index])`nendobj`n"
  }
  $start = $pdf.Length
  $pdf += "${table}trailer`n<< /Size $($objects.Count + 1) /Root 1 0 R >>`nstartxref`n$start`n%%EOF`n"
  [IO.File]::WriteAllText($File, $pdf, [Text.Encoding]::ASCII)
}

# The page through the web view's debugging port, which is open only because this script asks the web view for it.
class Page {
  [Net.WebSockets.ClientWebSocket] $Socket
  [int] $LastId = 0

  Page([string] $address) {
    $this.Socket = [Net.WebSockets.ClientWebSocket]::new()
    $this.Socket.ConnectAsync($address, [Threading.CancellationToken]::None).Wait(10000)
  }

  [object] Ask([string] $method, [hashtable] $params) {
    $this.LastId++
    $id = $this.LastId
    $question = [Text.Encoding]::UTF8.GetBytes((@{ id = $id; method = $method; params = $params } | ConvertTo-Json -Depth 10 -Compress))
    $limit = [Threading.CancellationTokenSource]::new(15000)
    $this.Socket.SendAsync([ArraySegment[byte]]::new($question), [Net.WebSockets.WebSocketMessageType]::Text, $true, $limit.Token).GetAwaiter().GetResult() | Out-Null
    $buffer = [byte[]]::new(65536)
    while ($true) {
      $answer = [IO.MemoryStream]::new()
      do {
        $part = $this.Socket.ReceiveAsync([ArraySegment[byte]]::new($buffer), $limit.Token).GetAwaiter().GetResult()
        $answer.Write($buffer, 0, $part.Count)
      } until ($part.EndOfMessage)
      $message = [Text.Encoding]::UTF8.GetString($answer.ToArray()) | ConvertFrom-Json -AsHashtable
      if ($message['id'] -ne $id) { continue }
      if ($message.ContainsKey('error')) { throw "The page refused ${method}: $($message.error.message)" }
      $result = $message.result
      if ($result.ContainsKey('exceptionDetails')) { throw "The page failed at ${method}: $($result.exceptionDetails.text)" }
      return $result
    }
    return $null
  }

  [object] Evaluate([string] $expression) {
    return $this.Ask('Runtime.evaluate', @{ expression = $expression; returnByValue = $true }).result['value']
  }
}

function Connect-Page([int] $Port) {
  for ($try = 0; $try -lt 60; $try++) {
    try {
      $page = (Invoke-RestMethod "http://127.0.0.1:$Port/json/list" -TimeoutSec 5) | Where-Object { $_.type -eq 'page' -and $_.title -like "*$PageTitle*" } | Select-Object -First 1
      if ($page) { return [Page]::new($page.webSocketDebuggerUrl) }
    } catch { Write-Verbose "The page isn't there yet: $_" }
    Start-Sleep -Milliseconds 500
  }
  throw "the web view shows no page"
}

# Tells the page to note when a key comes and when its sound moves on. The page plays through one element that isn't in the document.
function Watch-Sound([Page] $Page) {
  $prototype = $Page.Ask('Runtime.evaluate', @{ expression = 'HTMLAudioElement.prototype' }).result.objectId
  $elements = $Page.Ask('Runtime.queryObjects', @{ prototypeObjectId = $prototype }).objects.objectId
  $watch = @'
function () {
  const probe = { elements: this.length, keyAt: null, movedAt: null, position: 0, isMuted: false };
  globalThis.lectriceProbe = probe;
  addEventListener('keydown', () => { probe.keyAt ??= performance.now(); }, true);
  setInterval(() => {
    for (const audio of this) {
      if (audio.currentTime > 0 && probe.keyAt !== null) {
        probe.movedAt ??= performance.now();
        probe.position = Math.max(probe.position, audio.currentTime);
        probe.isMuted = audio.muted || audio.volume === 0;
      }
    }
  }, 5);
  return probe.elements;
}
'@
  $count = $Page.Ask('Runtime.callFunctionOn', @{ objectId = $elements; functionDeclaration = $watch; returnByValue = $true }).result.value
  if ($count -lt 1) { throw 'the page has no sound element' }
}

function Find-Clips { Get-ChildItem $clipFolder -Recurse -File -Filter '*.wav' -ErrorAction Ignore }

# The highest sample of a 16-bit WAV.
function Get-HighestSample([string] $File) {
  $bytes = [IO.File]::ReadAllBytes($File)
  $at = 12
  while ([Text.Encoding]::ASCII.GetString($bytes, $at, 4) -ne 'data') { $at += 8 + [BitConverter]::ToInt32($bytes, $at + 4) }
  $length = [Math]::Min([BitConverter]::ToInt32($bytes, $at + 4), $bytes.Length - $at - 8)
  $samples = [int16[]]::new([Math]::Floor($length / 2))
  [Buffer]::BlockCopy($bytes, $at + 8, $samples, 0, $samples.Length * 2)
  $highest = 0
  foreach ($sample in $samples) { $size = [Math]::Abs([int] $sample); if ($size -gt $highest) { $highest = $size } }
  return $highest
}

# Lectrice has the file open for writing.
function Read-Log {
  foreach ($file in Get-ChildItem (Join-Path $data 'logs') -File -ErrorAction Ignore) {
    $reader = [IO.StreamReader]::new([IO.File]::Open($file.FullName, 'Open', 'Read', 'ReadWrite,Delete'))
    try { $reader.ReadToEnd() } finally { $reader.Dispose() }
  }
}
function Test-Logged([string] $Text) { return "$(Read-Log)".Contains($Text) }

# Every process that belongs to Lectrice: its own programs, and the web view's with its data.
function Get-Leftovers {
  Get-CimInstance Win32_Process | Where-Object {
    ($_.ExecutablePath -and $_.ExecutablePath.StartsWith($programFolder, 'OrdinalIgnoreCase')) -or
    ($_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -like "*$AppId*")
  }
}

# Answers those that are still there in the end.
function Wait-Leftovers {
  for ($second = 0; $second -lt $CloseWaitSeconds; $second++) {
    if (-not (Get-Leftovers)) { return }
    Start-Sleep -Seconds 1
  }
  Get-Leftovers
}

function Wait-Until([int] $Seconds, [string] $Otherwise, [scriptblock] $Condition) {
  $watch = [Diagnostics.Stopwatch]::StartNew()
  while ($watch.Elapsed.TotalSeconds -lt $Seconds) {
    if (& $Condition) { return $watch.Elapsed.TotalSeconds }
    if ($app.HasExited) { throw "Lectrice ended by itself (code $($app.ExitCode)) while the test waited: $Otherwise" }
    Start-Sleep -Milliseconds 250
  }
  throw $Otherwise
}

function Test-BookInLibrary {
  # A file that is being written may be gone before it is read.
  [bool] (Get-ChildItem (Join-Path $data 'library') -Recurse -File -Filter '*.json' -ErrorAction Ignore | Select-String -SimpleMatch -List -Pattern $Sentence -ErrorAction Ignore)
}

function Save-Evidence {
  $folder = $env:LECTRICE_EVIDENCE
  if (-not $folder) { return }
  New-Item -ItemType Directory -Force $folder | Out-Null
  $name = Get-Date -Format 'HHmmss'
  Read-Log | Set-Content (Join-Path $folder "$name-log.txt")
  Get-Process | Sort-Object ProcessName | Format-Table ProcessName, Id, MainWindowTitle | Out-String -Width 200 | Set-Content (Join-Path $folder "$name-processes.txt")
  try {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = [Drawing.Bitmap]::new($screen.Width, $screen.Height)
    [Drawing.Graphics]::FromImage($picture).CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
    $picture.Save((Join-Path $folder "$name-screen.png"))
  } catch { Write-Host "No picture of the screen: $_" }
}

if (Get-Leftovers) { throw 'Lectrice runs already' }
Remove-Item (Join-Path $data 'logs') -Recurse -Force -ErrorAction Ignore
if (-not $KeepClips) { Remove-Item $clipFolder -Recurse -Force -ErrorAction Ignore }
$pdf = Join-Path $work 'smoke.pdf'
Write-Pdf $pdf
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$listener.Start()
$port = $listener.LocalEndpoint.Port
$listener.Stop()

$app = $null
$meter = $null
try {
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$port"
  $app = Start-Process $Program -ArgumentList "`"$pdf`"" -PassThru
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $null
  $null = $app.Handle # Without this PowerShell can't tell the exit code later.

  $bookAfter = Wait-Until $BookWaitSeconds "the book isn't in the library after $BookWaitSeconds s" { Test-BookInLibrary }
  # Without its worker beside it, the app would load PDFium itself.
  $null = Wait-Until 30 "the PDF worker wasn't used" { Test-Logged $WorkerInUse }
  $null = Wait-Until 30 "the FFmpeg that comes with Lectrice doesn't run" { Test-Logged $ExporterReady }
  Write-Host ('OK: the page and the PDF worker brought the book into the library after about {0:n0} s' -f $bookAfter)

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

  $app.Refresh()
  if ($app.MainWindowHandle -eq 0) { throw "Lectrice has no window" }
  if (-not [Keyboard]::BringToFront($app.MainWindowHandle)) { Write-Host "Windows didn't put Lectrice in front" }
  $pressedAt = [Keyboard]::PressSpace()
  $null = Wait-Until 5 "the space bar didn't reach the page" { $page.Evaluate('lectriceProbe.keyAt !== null') }
  $null = Wait-Until $ListenSeconds "the page's sound didn't move within $ListenSeconds s after Play" { $page.Evaluate('lectriceProbe.movedAt !== null') }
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

  if (-not $app.CloseMainWindow()) { throw "Lectrice's window can't be closed" }
  if (-not $app.WaitForExit($CloseWaitSeconds * 1000)) { throw "Lectrice still runs $CloseWaitSeconds s after its window was closed" }
  if ($app.ExitCode -ne 0) { throw "Lectrice ended with code $($app.ExitCode)" }
  $left = Wait-Leftovers
  if ($left) { throw "still running after Lectrice was closed: $($left.Name -join ', ')" }
  Write-Host "OK: the window closed and no process stayed"
} catch {
  Write-Host "FAILED: $($_.Exception.Message)"
  Save-Evidence
  exit 1
} finally {
  if ($meter) { $meter.Dispose() }
  if ($app -and -not $app.HasExited) {
    $app.Kill($true)
    $null = Wait-Leftovers
  }
  Remove-Item $work -Recurse -Force -ErrorAction Ignore
}
exit 0
