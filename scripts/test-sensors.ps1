# Ridge's own sensor reader (src-tauri/src/system/own.rs) put on a PC and taken off again by the real app (CI's installer job).
# It writes to Program Files and Task Scheduler and would take your own reader off, so it runs on CI only.
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This would change the sensor reader on your PC: it runs on CI only.' }

$dir = Join-Path $env:ProgramFiles 'Ridge Sensors'
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$task = "Ridge Sensors $sid"

function Assert([bool]$ok, [string]$what) {
  if (-not $ok) { throw "FAILED: $what" }
  Write-Host "  ok: $what"
}
function Invoke-Ridge([string]$flag, [string]$value) { (Start-Process -FilePath $Exe -ArgumentList $flag, $value -Wait -PassThru).ExitCode }
function Test-Task { [bool](Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue) }

Assert ((Invoke-Ridge '--sensors-install' 'S-1-1-0') -ne 0) 'a group (Everyone) is refused'
Assert (-not (Test-Path $dir)) 'and nothing was written'

# Twice: the second time is an update over a reader that runs.
foreach ($round in 'on', 'updated while it runs') {
  Assert ((Invoke-Ridge '--sensors-install' $sid) -eq 0) "switched $round"
  foreach ($file in 'ridge-sensors.exe', 'LibreHardwareMonitorLib.dll', 'version.txt', "users/$sid") { Assert (Test-Path (Join-Path $dir $file)) $file }
  Assert (-not (Test-Path (Join-Path $dir 'BlackSharp.Driver.dll'))) "no driver of the library's own"
  $found = Get-ScheduledTask -TaskName $task
  Assert ($found.Principal.UserId -match '^(SYSTEM|S-1-5-18)$' -and -not $found.Triggers) 'the task runs as SYSTEM and has no trigger'
  $service = New-Object -ComObject Schedule.Service
  $service.Connect()
  $rights = New-Object Security.AccessControl.RawSecurityDescriptor $service.GetFolder('\').GetTask($task).GetSecurityDescriptor(7)
  Assert ($rights.Owner.Value -in 'S-1-5-32-544', 'S-1-5-18') "the account does not own the task ($($rights.Owner))"
  $mine = @($rights.DiscretionaryAcl | Where-Object { $_.SecurityIdentifier.Value -notin 'S-1-5-32-544', 'S-1-5-18' })
  # Read and execute, nothing that writes, deletes or changes rights.
  Assert ($mine.Count -eq 1 -and $mine[0].SecurityIdentifier.Value -eq $sid -and $mine[0].AccessMask -eq 0x1200A9) 'the account may only read and start it'
  Assert ($found.Actions[0].Execute -eq (Join-Path $dir 'ridge-sensors.exe')) 'the task runs the protected file'
  $writers = (Get-Acl $dir).Access | Where-Object { $_.AccessControlType -eq 'Allow' -and $_.FileSystemRights -match 'Write|Modify|FullControl' -and $_.IdentityReference -notmatch 'Administrators|SYSTEM|TrustedInstaller|CREATOR OWNER' }
  Assert (-not $writers) 'only administrators can write the folder'
  Start-ScheduledTask -TaskName $task
  $end = (Get-Date).AddSeconds(20)
  while (-not (Get-Process ridge-sensors -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 200 }
  $reader = Get-CimInstance Win32_Process -Filter "Name = 'ridge-sensors.exe'" | Select-Object -First 1
  Assert ([bool]$reader) 'the reader starts'
  Assert ((Invoke-CimMethod -InputObject $reader -MethodName GetOwnerSid).Sid -eq 'S-1-5-18') 'it runs as SYSTEM, out of reach of the account''s environment variables'
}
Assert (-not (Get-Service HAWK -ErrorAction SilentlyContinue)) 'it installed no driver'

Assert ((Invoke-Ridge '--sensors-remove' $sid) -eq 0) 'switched off while it runs'
Assert (-not (Test-Task)) 'the task is gone'
Assert (-not (Test-Path $dir)) 'the folder is gone'
Assert ((Invoke-Ridge '--sensors-remove' $sid) -eq 0) 'switching off twice is no error'
exit 0
