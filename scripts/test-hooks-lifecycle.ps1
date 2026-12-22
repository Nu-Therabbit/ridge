# Ridge's agent hooks across install, upgrade and uninstall, with a real installer, a real uninstaller and the real app
# (CI's installer job). Each case ends in a check of the four agents' config files and of the record in app data.
#
# It installs and uninstalls Ridge, writes this user's agent configs and kills every ridge.exe, so it runs on CI only.
param(
  [Parameter(Mandatory)][string]$Setup,
  # No spaces: NSIS takes /D and _? unquoted.
  [Parameter(Mandatory)][string]$InstallDir
)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This would replace your own agent hooks and your installed Ridge: it runs on CI only.' }
. (Join-Path $PSScriptRoot 'lib/installer-windows.ps1')

$data = Join-Path $env:APPDATA 'io.github.nu-therabbit.ridge'
$record = Join-Path $data 'hook-lifecycle.json'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Ridge'
$port = 9333
# CI runs as administrator, where WebView2 ignores WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS and HKCU; it still reads this.
$browserArguments = 'HKLM:\Software\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
$configs = [ordered]@{
  claude      = Join-Path $env:USERPROFILE '.claude\settings.json'
  codex       = Join-Path $env:USERPROFILE '.codex\hooks.json'
  antigravity = Join-Path $env:USERPROFILE '.gemini\config\hooks.json'
  cursor      = Join-Path $env:USERPROFILE '.cursor\hooks.json'
}
$agents = @($configs.Keys)

function Assert([bool]$ok, [string]$what) {
  if (-not $ok) { throw "FAILED: $what" }
  Write-Host "  ok: $what"
}

function Wait-Until([scriptblock]$done, [string]$what, [int]$seconds = 60) {
  $end = (Get-Date).AddSeconds($seconds)
  while (-not (& $done)) {
    if ((Get-Date) -gt $end) { throw "FAILED: waited $seconds s for: $what" }
    Start-Sleep -Milliseconds 300
  }
}

# --- The agents' config files ---

# One old hook of Ridge's per agent, from a copy that is gone, beside one of the user's: starting Ridge brings the rest.
function Set-Configs {
  $old = 'C:\\Gone\\ridge-notify.exe'
  $texts = @{
    claude      = '{ "theme": "dark", "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "echo mine" }] }, { "hooks": [{ "type": "command", "command": "' + $old + '", "args": ["hook", "claude-code", "-e", "Stop"] }] }] } }'
    codex       = '{ "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "echo mine" }] }, { "hooks": [{ "type": "command", "command": "' + $old + ' hook codex -e Stop" }] }] } }'
    antigravity = '{ "mine": { "Stop": [{ "type": "command", "command": "echo mine" }] }, "ridge": { "Stop": [{ "type": "command", "command": "' + $old + ' hook antigravity -e Stop" }] } }'
    cursor      = '{ "version": 1, "hooks": { "stop": [{ "command": "echo mine" }, { "command": "' + $old + ' hook cursor -e stop" }] } }'
  }
  foreach ($agent in $agents) {
    New-Item -ItemType Directory -Force (Split-Path $configs[$agent]) | Out-Null
    [IO.File]::WriteAllText($configs[$agent], $texts[$agent])
  }
}

# Ridge may be replacing the file right now, which can refuse a read for a moment: share everything, and try again.
function Read-Shared([string]$path) {
  $end = (Get-Date).AddSeconds(5)
  while ($true) {
    try {
      $reader = [IO.StreamReader]::new([IO.FileStream]::new($path, 'Open', 'Read', 'ReadWrite, Delete'))
      try { return $reader.ReadToEnd() } finally { $reader.Dispose() }
    } catch {
      if ((Get-Date) -gt $end) { throw }
      Start-Sleep -Milliseconds 50
    }
  }
}

function Get-Commands($node) {
  if ($node -is [System.Collections.IDictionary]) {
    foreach ($key in $node.Keys) {
      if ($key -eq 'command' -and $node[$key] -is [string]) { $node[$key] } else { Get-Commands $node[$key] }
    }
  } elseif ($node -is [System.Collections.IEnumerable] -and $node -isnot [string]) {
    foreach ($item in $node) { Get-Commands $item }
  }
}

function Get-AgentCommands([string]$agent) {
  @(Get-Commands (Read-Shared $configs[$agent] | ConvertFrom-Json -AsHashtable))
}

function Get-RidgeHooks([string]$agent) { @(Get-AgentCommands $agent | Where-Object { $_ -match 'ridge-notify' }) }

$full = @{}
function Test-Installed([string]$dir) {
  foreach ($agent in $agents) {
    $hooks = Get-RidgeHooks $agent
    if ($hooks.Count -lt 2 -or @($hooks | Where-Object { -not $_.Contains("$dir\ridge-notify.exe") }).Count) { return $false }
    if ($full[$agent] -and $hooks.Count -ne $full[$agent]) { return $false }
  }
  $true
}

# Windows refuses to replace a file that anyone has open, even to share, so reading a config while Ridge starts can make it
# miss its write. The folder's listing opens no file: it tells when Ridge has replaced each one.
function Get-ConfigStamp([string]$agent) {
  $file = [IO.DirectoryInfo]::new((Split-Path $configs[$agent])).GetFiles((Split-Path $configs[$agent] -Leaf)) | Select-Object -First 1
  if ($file) { "$($file.LastWriteTimeUtc.Ticks) $($file.Length)" }
}

# For a start that changes all four configs; Start-Ridge took the stamps before it.
$stamps = @{}
function Wait-Installed([string]$dir, [string]$what, [int]$seconds = 20) {
  Wait-Until { -not @($agents | Where-Object { (Get-ConfigStamp $_) -in $null, $stamps[$_] }).Count } "$what (Ridge has not written every config)" $seconds
  Wait-Until { Test-Installed $dir } $what $seconds
}

function Assert-UserHooks {
  foreach ($agent in $agents) {
    if (@(Get-AgentCommands $agent | Where-Object { $_ -eq 'echo mine' }).Count -ne 1) { throw "FAILED: the user's own $agent hook changed" }
  }
}

function Assert-Installed([string]$dir, [string]$when) {
  Assert (Test-Installed $dir) "all four agents have each hook once, on $dir ($when)"
  Assert-UserHooks
}

function Assert-Removed([string]$when) {
  $left = @($agents | Where-Object { (Get-RidgeHooks $_).Count })
  Assert ($left.Count -eq 0) "only Ridge's hooks are gone ($when)"
  Assert-UserHooks
}

function Assert-Record([string]$when) {
  Assert (Test-Path $record) "the record is kept ($when)"
  $listed = (Read-Shared $record | ConvertFrom-Json).agents
  Assert (($listed -join ',') -eq ($agents -join ',')) "the record lists all four agents ($when)"
}

function Get-ConfigTexts { ($agents | ForEach-Object { Read-Shared $configs[$_] }) -join "`n" }

# --- The app ---

# Runs in the notch's page, where Ridge's own commands can be called.
function Invoke-Notch([string]$expression) {
  foreach ($page in @((Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 5) | Where-Object type -eq 'page')) {
    $guarded = "window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label === 'notch' ? (async () => JSON.stringify({ value: await ($expression) }))() : null"
    $answer = Invoke-Page $page.webSocketDebuggerUrl $guarded
    if ($answer) { return ($answer | ConvertFrom-Json).value }
  }
  throw 'the notch page is not there yet'
}

function Start-Ridge([string]$from = $InstallDir) {
  foreach ($agent in $agents) { $stamps[$agent] = Get-ConfigStamp $agent }
  Start-Process (Join-Path $from 'ridge.exe')
  $script:lastError = ''
  try {
    Wait-Until { try { (Invoke-Notch 'document.readyState') -eq 'complete' } catch { $script:lastError = "$_"; $false } } 'the notch page'
  } catch { throw "$_ ($script:lastError)" }
}

function Stop-Ridge {
  Get-Process ridge -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
  Wait-Until { -not (Get-Process ridge -ErrorAction SilentlyContinue) } 'Ridge to end' 20
  # WebView2's processes end after it; a new start would share the old ones and their port.
  Wait-Until { try { Invoke-RestMethod "http://127.0.0.1:$port/json/version" -TimeoutSec 2 | Out-Null; $false } catch { $true } } 'WebView2 to end' 30
}

function Assert-AsksOnce([bool]$answer) {
  Start-Ridge
  Wait-Until { Invoke-Notch "window.__TAURI_INTERNALS__.invoke('hooks_restore_prompt')" } 'Ridge to ask' 20
  Start-Sleep 3
  $asked = (Invoke-Notch "window.__TAURI_INTERNALS__.invoke('hooks_restore_prompt')").agents
  Assert (($asked -join ',') -eq ($agents -join ',')) 'Ridge asks about all four agents'
  Assert-Removed 'before the answer'
  $restore = "$answer".ToLower()
  Invoke-Notch "window.__TAURI_INTERNALS__.invoke('hooks_restore_answer', { restore: $restore, codexApprovals: false })" | Out-Null
  if ($answer) { Assert-Installed $InstallDir 'after a yes' } else { Assert-Removed 'after a no' }
  Assert (-not (Test-Path $record)) 'the record is cleared'
  Stop-Ridge
  Start-Ridge
  Start-Sleep 3
  Assert (-not (Invoke-Notch "window.__TAURI_INTERNALS__.invoke('hooks_restore_prompt')")) 'the next start does not ask again'
  if ($answer) { Assert-Installed $InstallDir 'at the next start' } else { Assert-Removed 'at the next start' }
  Stop-Ridge
}

function Assert-RestoredAtStart([string]$when) {
  Stop-Ridge
  Start-Ridge
  Wait-Installed $InstallDir 'the hooks to come back'
  Assert-Installed $InstallDir $when
  Wait-Until { -not (Test-Path $record) } 'the record to be cleared' 10
  Stop-Ridge
}

# --- The installer and the uninstaller ---

function Install-Ridge([string[]]$flags = @('/S')) {
  $run = Start-Process $Setup -ArgumentList ($flags + "/D=$InstallDir") -Wait -PassThru
  if ($run.ExitCode -ne 0) { throw "FAILED: the installer exited with $($run.ExitCode)" }
  if (-not (Test-Path "$InstallDir\ridge.exe")) { throw 'FAILED: the installer left no ridge.exe' }
}

# The installer then sees an older version there, as in a real upgrade.
function Set-OldVersion { Set-ItemProperty $uninstallKey DisplayVersion '0.0.1' }

# Without this, an installer that did nothing would pass as one that kept the hooks.
function Assert-Upgraded { Assert ((Get-ItemProperty $uninstallKey).DisplayVersion -ne '0.0.1') 'the installer replaced the old version' }

# As Windows' Settings runs it: the uninstaller copies itself away and the first process ends at once.
function Uninstall-Ridge {
  Start-Process "$InstallDir\uninstall.exe" -ArgumentList '/S' -Wait
  Wait-Until { -not (Test-Path $uninstallKey) -and -not (Test-Path "$InstallDir\ridge.exe") -and -not (Get-Process 'Un_*', 'Au_*' -ErrorAction SilentlyContinue) } 'the uninstaller to finish'
}

# With its window, in this process: `_?` is also how the installer runs the old version's uninstaller.
function Start-UninstallWindow { Start-Process "$InstallDir\uninstall.exe" -ArgumentList "_?=$InstallDir" -PassThru }

function Stop-Uninstaller($process) {
  if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force }
  $process.WaitForExit()
}

# Ridge is running, so the uninstaller asks whether to close it, with the hooks already removed.
function Start-UninstallUpToQuestion {
  $process = Start-UninstallWindow
  Wait-Until { [InstallerWindows]::Click($process.Id, 1) } 'the uninstall button'
  Wait-Until { [InstallerWindows]::MessageBox($process.Id) } 'the question to close Ridge'
  $process
}

function Stop-AtQuestion {
  $process = Start-UninstallUpToQuestion
  Assert ([InstallerWindows]::CancelMessageBox($process.Id)) 'the uninstall is cancelled'
  Wait-Until { -not [InstallerWindows]::MessageBox($process.Id) } 'the question to close' 10
  Start-Sleep 1
  Stop-Uninstaller $process
  Assert (Test-Path "$InstallDir\ridge.exe") 'Ridge is still installed'
}

function Reset-Ridge {
  Stop-Ridge
  Install-Ridge
  Remove-Item $record, (Join-Path $data 'hook-lifecycle.done') -ErrorAction SilentlyContinue
  Set-Configs
  Start-Ridge
  Wait-Installed $InstallDir 'the hooks to be installed' 60
  Start-Sleep 1
}

# --- The cases ---

function Test-Case([string]$name, [scriptblock]$body) {
  Write-Host "`n== $name"
  $watch = [Diagnostics.Stopwatch]::StartNew()
  & $body
  Write-Host "  ($([int]$watch.Elapsed.TotalSeconds) s)"
}

$hadBrowserArguments = Test-Path $browserArguments
try {
  # -Force on a key that is there would drop its other values.
  if (-not $hadBrowserArguments) { New-Item $browserArguments -Force | Out-Null }
  Set-ItemProperty $browserArguments 'ridge.exe' "--remote-debugging-port=$port --remote-allow-origins=*"

  Test-Case 'Setup: a first start updates the hooks of a copy that is gone' {
    Reset-Ridge
    foreach ($agent in $agents) { $full[$agent] = (Get-RidgeHooks $agent).Count }
    Assert-Installed $InstallDir 'after the first start'
    Stop-Ridge
  }

  Test-Case 'In-app update' {
    Set-OldVersion
    $before = Get-ConfigTexts
    Install-Ridge '/P', '/UPDATE'
    Assert-Upgraded
    Assert ((Get-ConfigTexts) -ceq $before) 'the installer changes no config'
    Assert (-not (Test-Path $record)) 'nothing is recorded'
    Start-Ridge
    Start-Sleep 3
    Assert-Installed $InstallDir 'after the update'
    Stop-Ridge
  }

  Test-Case 'New installer run over the old version' {
    Set-OldVersion
    $before = Get-ConfigTexts
    Install-Ridge
    Assert-Upgraded
    Assert ((Get-ConfigTexts) -ceq $before) 'the installer changes no config'
    Start-Ridge
    Start-Sleep 3
    Assert-Installed $InstallDir 'after the upgrade'
    Stop-Ridge
  }

  Test-Case 'Upgrade that removes the old version first' {
    Set-OldVersion
    $old = Start-Process "$InstallDir\uninstall.exe" -ArgumentList '/P', "_?=$InstallDir" -Wait -PassThru
    Assert ($old.ExitCode -eq 0 -and -not (Test-Path "$InstallDir\ridge.exe")) 'the old version is removed'
    Assert-Removed 'between the versions'
    Assert-Record 'between the versions'
    Install-Ridge
    Assert-AsksOnce $true
  }

  Test-Case 'Uninstall cancelled' {
    Reset-Ridge
    Stop-AtQuestion
    Assert-Removed 'cancelled'
    Assert-Record 'cancelled'
    Assert-RestoredAtStart 'after a cancelled uninstall'
  }

  Test-Case 'Uninstall cancelled, then uninstall again before Ridge starts' {
    Reset-Ridge
    Stop-AtQuestion
    Stop-AtQuestion
    Assert-Record 'after the second removal'
    Assert-RestoredAtStart 'after two cancelled uninstalls'
    Reset-Ridge
    Stop-AtQuestion
    Stop-Ridge
    Uninstall-Ridge
    Assert-Record 'after a second uninstall that finished'
  }

  Test-Case 'Upgrade that fails part-way: the removal did not finish' {
    Reset-Ridge
    Stop-Uninstaller (Start-UninstallUpToQuestion)
    Assert-Removed 'the removal stopped'
    Assert-RestoredAtStart 'after a failed upgrade'
  }

  Test-Case 'Upgrade that fails part-way: the removal finished' {
    Reset-Ridge
    Stop-Ridge
    Start-Process "$InstallDir\uninstall.exe" -ArgumentList '/P', "_?=$InstallDir" -Wait
    # The new version's installer fails here; the user runs it again later.
    Install-Ridge
    Assert-AsksOnce $true
  }

  Test-Case 'Uninstall, then install again with app data kept' {
    Reset-Ridge
    Stop-Ridge
    Uninstall-Ridge
    Assert-Removed 'uninstalled'
    Assert-Record 'uninstalled'
    Install-Ridge
    Assert-AsksOnce $false
  }

  Test-Case 'Portable folder moved' {
    Reset-Ridge
    Stop-Ridge
    $a = "$InstallDir-portable-a"
    $b = "$InstallDir-portable-b"
    Copy-Item $InstallDir $a -Recurse
    New-Item "$a\Ridge.portable" | Out-Null
    Start-Ridge $a
    Wait-Installed $a 'the portable copy to take the hooks over'
    Stop-Ridge
    # WebView2 may hold its profile in there a moment longer.
    Wait-Until { try { Move-Item $a $b; $true } catch { $false } } 'the folder to move' 30
    Start-Ridge $b
    Wait-Installed $b 'the moved copy to update the path'
    Assert-Installed $b 'after the move'
    Assert (-not (Invoke-Notch "window.__TAURI_INTERNALS__.invoke('hooks_restore_prompt')")) 'it asks nothing'
    Stop-Ridge
    Uninstall-Ridge
    Assert-Installed $b 'after uninstalling the installed copy'
    Assert (-not (Test-Path $record)) 'nothing is recorded for the installed copy'
  }

  Test-Case 'Real uninstall that deletes app data' {
    Reset-Ridge
    Stop-Ridge
    $process = Start-UninstallWindow
    Wait-Until { [InstallerWindows]::Check($process.Id) } 'the box to delete app data'
    Wait-Until { [InstallerWindows]::Click($process.Id, 1) } 'the uninstall button'
    Wait-Until { -not (Test-Path $uninstallKey) -and -not (Test-Path $data) } 'the uninstall'
    Start-Sleep 2
    Stop-Uninstaller $process
    Assert-Removed 'uninstalled'
    Assert (-not (Test-Path $data)) 'the record is gone with the app data'
    Assert ((Get-Content -Raw $configs.claude | ConvertFrom-Json).theme -eq 'dark') "the user's other settings are kept"
  }
  Write-Host "`nAll cases passed."
} catch {
  Write-Host "::error::$_"
  Write-Host $_.ScriptStackTrace
  # The state may be what broke: a config that cannot be read must not hide the error above.
  try {
    Write-Host "`n--- State at the failure"
    if (Test-Path $record) { Get-Content -Raw $record }
    foreach ($agent in $agents) { if (Test-Path $configs[$agent]) { "$agent`: $(Get-RidgeHooks $agent | Select-Object -First 3 | Out-String)" } }
    Get-Process ridge, 'Un*', '*setup*' -ErrorAction SilentlyContinue | Format-Table Id, ProcessName, Path | Out-String
    Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" | Where-Object CommandLine -notmatch '--type=' | ForEach-Object { "$($_.ExecutablePath)`n  $($_.CommandLine)" }
  } catch { Write-Host "the state could not be shown: $_" }
  exit 1
} finally {
  if ($hadBrowserArguments) { Remove-ItemProperty $browserArguments 'ridge.exe' -ErrorAction SilentlyContinue }
  else { Remove-Item $browserArguments -ErrorAction SilentlyContinue }
  Get-Process ridge -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
