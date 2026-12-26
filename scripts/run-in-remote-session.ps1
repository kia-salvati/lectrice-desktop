#Requires -Version 7
#Requires -RunAsAdministrator
# Runs a PowerShell script as a new Windows user without administrator rights, in a desktop session of its own that has a loudspeaker.
# GitHub's machines have no sound device. A remote desktop session has one that belongs to Windows ("Remote Audio") when the program at
# the other end takes sound. So this machine connects to itself, with FreeRDP, which throws the sound away.
# The script has to end with an error when it fails.
# It opens remote desktop and adds a user, so it runs only on a GitHub machine, which is thrown away afterwards.
# Usage: scripts/run-in-remote-session.ps1 <folder to give to the user> <script in it> <arguments, as text; {folder} is the folder there>
param([Parameter(Mandatory)] [string] $Folder, [Parameter(Mandatory)] [string] $Script, [string] $Arguments = '')
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'This changes the machine; run it on a GitHub machine.' }

$user = 'lectrice-test'
$shared = 'C:\lectrice-test'
$freeRdp = 'C:\msys64\ucrt64\bin'
$SessionWaitSeconds = 180
$RunMinutes = 25

# FreeRDP from MSYS2, which the machine brings; pacman checks the signature of every package.
& C:\msys64\usr\bin\bash.exe -lc 'pacman -Sy --noconfirm --needed mingw-w64-ucrt-x86_64-freerdp' | Select-Object -Last 3
if ($LASTEXITCODE -ne 0) { throw 'FreeRDP was not installed' }

$password = "Aa1!$([guid]::NewGuid().ToString('N'))"
New-LocalUser $user -Password (ConvertTo-SecureString $password -AsPlainText -Force) -PasswordNeverExpires | Out-Null
Add-LocalGroupMember 'Users' $user
Add-LocalGroupMember 'Remote Desktop Users' $user

# Remote desktop, with sound. The machine's firewall stays closed: the connection comes from the machine itself.
Set-ItemProperty 'HKLM:\System\CurrentControlSet\Control\Terminal Server' fDenyTSConnections 0
$policy = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows NT\Terminal Services'
New-Item $policy -Force | Out-Null
Set-ItemProperty $policy fDisableCam 0 -Type DWord
Set-Service Audiosrv -StartupType Automatic
Start-Service Audiosrv, TermService

New-Item -ItemType Directory $shared | Out-Null
Copy-Item (Join-Path $Folder '*') $shared -Recurse
& icacls $shared /grant "${user}:(OI)(CI)M" /Q | Out-Null
$output = Join-Path $shared 'output.txt'
$result = Join-Path $shared 'result.txt'
@"
`$env:LECTRICE_EVIDENCE = '$shared\evidence'
`$env:GITHUB_ACTIONS = `$null
try {
  & '$shared\$Script' $($Arguments.Replace('{folder}', $shared)) *>&1 | ForEach-Object { "`$_" | Out-File '$output' -Append }
  `$ended = 'passed'
} catch { `$ended = "`$_" }
`$ended | Out-File '$result.part'
Rename-Item '$result.part' '$result'
"@ | Set-Content (Join-Path $shared 'start.ps1')

function Get-UserSession { (quser $user 2>$null | Select-Object -Skip 1) -match '\bActive\b' }
function Connect {
  # The second one is for a machine whose own session can't show windows.
  foreach ($program in 'wfreerdp.exe', 'sdl-freerdp.exe') {
    $env:SDL_VIDEODRIVER = 'dummy'
    $log = Join-Path $env:RUNNER_TEMP "$program.log"
    $client = Start-Process (Join-Path $freeRdp $program) -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err" -ArgumentList `
      '/v:127.0.0.1', "/u:$user", "/p:$password", '/cert:ignore', '/sound:sys:fake', '/size:1280x900', '/log-level:INFO'
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $SessionWaitSeconds -and -not $client.HasExited) {
      if ((Get-UserSession) -and (Get-Process explorer -IncludeUserName -ErrorAction Ignore | Where-Object UserName -like "*\$user")) {
        Write-Host ('The session is there after {0:n0} s, through {1}' -f $watch.Elapsed.TotalSeconds, $program)
        return $client
      }
      Start-Sleep -Seconds 1
    }
    Write-Host "No session through ${program}:"
    Get-Content $log, "$log.err" -Tail 30 | ForEach-Object { Write-Host "  $_" }
    if (-not $client.HasExited) { $client.Kill() }
  }
  throw 'there is no remote desktop session'
}

$client = Connect
try {
  $task = @{
    TaskName  = 'lectrice-test'
    Action    = New-ScheduledTaskAction -Execute (Get-Process -Id $PID).Path -Argument "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File $shared\start.ps1"
    Principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive
    Settings  = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Minutes $RunMinutes)
  }
  Register-ScheduledTask @task | Out-Null
  Start-ScheduledTask 'lectrice-test'
  $shown = 0
  $until = (Get-Date).AddMinutes($RunMinutes)
  do {
    Start-Sleep -Seconds 1
    $isDone = Test-Path $result
    if (Test-Path $output) {
      $lines = @(Get-Content $output)
      if ($lines.Count -gt $shown) { $lines[$shown..($lines.Count - 1)] | ForEach-Object { Write-Host $_ } }
      $shown = $lines.Count
    }
  } until ($isDone -or (Get-Date) -gt $until)
  if (-not $isDone) { throw "the test didn't end within $RunMinutes minutes" }
  $ended = Get-Content $result -Raw
  if ($ended.Trim() -ne 'passed') { throw "the test failed: $ended" }
} finally {
  if (Test-Path "$shared\evidence") { Copy-Item "$shared\evidence" $Folder -Recurse -Force }
  if (-not $client.HasExited) { $client.Kill() }
}
exit 0
