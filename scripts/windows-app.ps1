#Requires -Version 7
# What the tests of an installed Lectrice share: starting it with a PDF, watching its page and the loudspeaker, its log and its processes.
# Loaded with `.` by smoke-test.ps1, test-windows-voice.ps1, test-windows-reading.ps1 and test-windows-installer.ps1. The functions that wait look at `$app`, the
# running Lectrice, and stop when it ends by itself.

$AppId = 'app.lectrice.desktop'
$BookWaitSeconds = 90
$ClipWaitSeconds = 90
$VoiceLoadSeconds = 60
$ListenSeconds = 30
$CloseWaitSeconds = 20
# Of 32767, as in smoke-test.sh.
$SoundLevel = 300
$PageTitle = 'Lectrice'
$LinesOfAPage = 44
$VoiceReady = 'Voice program ready'

$data = Join-Path $env:LOCALAPPDATA $AppId
$clipFolder = Join-Path $data 'cache\audio'

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

public static class Keyboard {
  [StructLayout(LayoutKind.Sequential)] struct KeyInput { public ushort Key; public ushort Scan; public uint Flags; public uint Time; public IntPtr Extra; }
  [StructLayout(LayoutKind.Explicit, Size = 40)] struct Input { [FieldOffset(0)] public uint Type; [FieldOffset(8)] public KeyInput Key; }
  const uint TypeKeyboard = 1, KeyUp = 2;
  const ushort Alt = 0x12;
  public const ushort Enter = 0x0D, Space = 0x20, F = 0x46, S = 0x53;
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
  public static long Press(ushort key) {
    Send(key, 0);
    var pressed = Stopwatch.GetTimestamp();
    Send(key, KeyUp);
    return pressed;
  }
}

// The quiet parts between moments with sound. Moments are counted as Stopwatch does.
public sealed class QuietParts {
  public sealed class Part { public double AtSeconds; public double Ms; }
  readonly double shortestMs;
  readonly List<long[]> parts = new List<long[]>();
  long lastSound;
  public QuietParts(double shortestMs) { this.shortestMs = shortestMs; }
  static double Ms(long from, long to) { return (to - from) * 1000.0 / Stopwatch.Frequency; }
  public void Hear(long now) {
    lock (parts) {
      if (lastSound != 0 && Ms(lastSound, now) >= shortestMs) parts.Add(new[] { lastSound, now });
      lastSound = now;
    }
  }
  // Those that ended after this moment.
  public Part[] Since(long moment) {
    lock (parts) return parts.FindAll(part => part[1] > moment).ConvertAll(part => new Part { AtSeconds = Ms(moment, part[0]) / 1000, Ms = Ms(part[0], part[1]) }).ToArray();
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
  long heardAt, lastHeardAt;
  float highest;
  // A consonant can be quiet for nearly 100 ms.
  public readonly QuietParts Quiet = new QuietParts(100);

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
        if (peak > level) {
          var now = Stopwatch.GetTimestamp();
          Interlocked.CompareExchange(ref heardAt, now, 0);
          Interlocked.Exchange(ref lastHeardAt, now);
          Quiet.Hear(now);
        }
      }
      Thread.Sleep(5);
    }
  }

  // 0 while nothing was heard.
  public long HeardAt { get { return Interlocked.Read(ref heardAt); } }
  public double SecondsSinceSound { get { return (Stopwatch.GetTimestamp() - Interlocked.Read(ref lastHeardAt)) / (double)Stopwatch.Frequency; } }
  public float Highest { get { return highest; } }
  public void Dispose() { isDone = true; thread.Join(); }
}
'@

# A PDF of these lines, with a correct cross-reference table.
function Write-Pdf([string] $File, [string[]] $Lines) {
  $pages = [Math]::Ceiling($Lines.Count / $LinesOfAPage)
  $objects = @(
    '<< /Type /Catalog /Pages 2 0 R >>'
    "<< /Type /Pages /Kids [$(@(0..($pages - 1) | ForEach-Object { "$(4 + 2 * $_) 0 R" }) -join ' ')] /Count $pages >>"
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>'
  )
  for ($page = 0; $page -lt $pages; $page++) {
    $shown = $Lines | Select-Object -Skip ($page * $LinesOfAPage) -First $LinesOfAPage
    $text = "BT /F1 12 Tf 15 TL 72 720 Td $(@($shown | ForEach-Object { "($_) Tj T*" }) -join ' ') ET"
    $objects += "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents $(5 + 2 * $page) 0 R /Resources << /Font << /F1 3 0 R >> >> >>"
    $objects += "<< /Length $($text.Length) >>`nstream`n$text`nendstream"
  }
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

# So many lines to read aloud, a sentence each. No two are alike, or they would look like the headers of pages.
function New-Story([int] $Lines) {
  $who = 'keeper', 'captain', 'baker', 'teacher', 'painter', 'doctor', 'farmer', 'postman', 'gardener', 'sailor', 'clockmaker', 'cook'
  $did = 'painted', 'carried', 'counted', 'forgot', 'repaired', 'borrowed', 'cleaned', 'measured', 'described', 'returned'
  $what = 'wooden boat', 'copper lamp', 'old map', 'heavy rope', 'small window', 'silver bell', 'long ladder', 'broken clock', 'green door', 'empty basket'
  $when = 'before the rain reached the harbour', 'while the evening train crossed the bridge', 'after the last visitor had gone home'
  for ($line = 0; $line -lt $Lines; $line++) {
    $round = [Math]::Floor($line / $who.Count)
    "The $($who[$line % $who.Count]) $($did[$round % $did.Count]) the $($what[($line * 7 + 3) % $what.Count]) $($when[[Math]::Floor($round / $did.Count)])."
  }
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

# Tells the page to note when a key comes and when its sound moves on. The page plays a book through one element that isn't in the document.
function Watch-Sound([Page] $Page) {
  $prototype = $Page.Ask('Runtime.evaluate', @{ expression = 'HTMLAudioElement.prototype' }).result.objectId
  $elements = $Page.Ask('Runtime.queryObjects', @{ prototypeObjectId = $prototype }).objects.objectId
  $watch = @'
function () {
  const probe = { elements: this.length, keyAt: null, movedAt: null, position: 0, isMuted: false, lastMoveAt: null, longestStillMs: 0 };
  // The element that moved last. The page has a second one for examples of a voice.
  let heard = this[0];
  probe.sound = () => ({ isPreparing: document.body.innerText.includes('Preparing audio'), paused: heard.paused, ended: heard.ended, at: heard.currentTime, length: heard.duration, rate: heard.playbackRate });
  let before = null;
  globalThis.lectriceProbe = probe;
  addEventListener('keydown', () => { probe.keyAt ??= performance.now(); }, true);
  setInterval(() => {
    for (const audio of this) {
      if (audio.currentTime > 0 && probe.keyAt !== null) {
        probe.movedAt ??= performance.now();
        probe.position = Math.max(probe.position, audio.currentTime);
        const now = performance.now();
        if (audio.currentTime !== before) {
          probe.longestStillMs = Math.max(probe.longestStillMs, now - (probe.lastMoveAt ?? now));
          probe.lastMoveAt = now;
          before = audio.currentTime;
          heard = audio;
        }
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

# The log's lines as objects. The last one may be half written.
function Read-LogEvents { "$(Read-Log)" -split '\r?\n' | Where-Object { $_.EndsWith('}') } | ConvertFrom-Json -AsHashtable }

# What the page asked for the sound of sentences, in the order of the answers.
function Read-SoundRequests {
  foreach ($line in Read-LogEvents) {
    if ($line.message -eq 'finished processing request' -and $line.span.path -match '/sentences/(\d+)/audio$') {
      [pscustomobject]@{ At = [datetime] $line.timestamp; Method = $line.span.method; Sentence = [int] $Matches[1]; ServerMs = [double] ($line.latency -replace ' ms$') }
    }
  }
}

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

function Test-BookInLibrary([string] $Text) {
  # A file that is being written may be gone before it is read.
  [bool] (Get-ChildItem (Join-Path $data 'library') -Recurse -File -Filter '*.json' -ErrorAction Ignore | Select-String -SimpleMatch -List -Pattern $Text -ErrorAction Ignore)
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

function Get-VoiceProcesses { Get-CimInstance Win32_Process -Filter "Name = 'lectrice-voice.exe'" }

function Find-FreePort {
  $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
  $listener.Start()
  try { $listener.LocalEndpoint.Port } finally { $listener.Stop() }
}

# Nothing of an earlier run is left but the library, and the clips when they shall stay.
function Clear-Traces([switch] $KeepClips) {
  if (Get-Leftovers) { throw 'Lectrice runs already' }
  Remove-Item (Join-Path $data 'logs') -Recurse -Force -ErrorAction Ignore
  if (-not $KeepClips) { Remove-Item $clipFolder -Recurse -Force -ErrorAction Ignore }
}

# Answers the process. The page can be watched at the port then (Connect-Page).
function Start-Lectrice([string] $Program, [string] $Pdf, [int] $Port) {
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$Port"
  try { $started = Start-Process $Program -ArgumentList "`"$Pdf`"" -PassThru } finally { $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $null }
  $null = $started.Handle # Without this PowerShell can't tell the exit code later.
  return $started
}

# Answers the moment of the press.
function Start-Reading([Page] $Page) {
  $app.Refresh()
  if ($app.MainWindowHandle -eq 0) { throw 'Lectrice has no window' }
  if (-not [Keyboard]::BringToFront($app.MainWindowHandle)) { Write-Host "Windows didn't put Lectrice in front" }
  $pressedAt = [Keyboard]::Press([Keyboard]::Space)
  $null = Wait-Until 5 "the space bar didn't reach the page" { $Page.Evaluate('lectriceProbe.keyAt !== null') }
  $null = Wait-Until $ListenSeconds "the page's sound didn't move within $ListenSeconds s after Play" { $Page.Evaluate('lectriceProbe.movedAt !== null') }
  return $pressedAt
}

# Answers how long that took.
function Close-Lectrice {
  $watch = [Diagnostics.Stopwatch]::StartNew()
  $app.Refresh()
  if (-not $app.CloseMainWindow()) { throw "Lectrice's window can't be closed" }
  if (-not $app.WaitForExit($CloseWaitSeconds * 1000)) { throw "Lectrice still runs $CloseWaitSeconds s after its window was closed" }
  $closed = $watch.Elapsed.TotalSeconds
  if ($app.ExitCode -ne 0) { throw "Lectrice ended with code $($app.ExitCode)" }
  $left = Wait-Leftovers
  if ($left) { throw "still running after Lectrice was closed: $($left.Name -join ', ')" }
  return $closed
}

function Stop-Lectrice {
  if ($app -and -not $app.HasExited) {
    $app.Kill($true)
    $null = Wait-Leftovers
  }
}
