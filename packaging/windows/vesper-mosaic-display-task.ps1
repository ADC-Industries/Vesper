# Registers (or removes) Vesper Mosaic Display as the scheduled task "Vesper Mosaic Display":
# at the logon of the display account, in that account's session (Windows shows no picture
# from a service or a startup task, docs/MOSAIC-DISPLAY-PLAN.md owner decision 6), so this PC
# must sign in to that account automatically (Windows' own setting, or Sysinternals Autologon;
# nothing here asks for or keeps a password). The task is started again every minute while it
# isn't running, so the box is back about a minute after a crash.
#
# The account (-User, else the existing task's, else the account Windows signs in to
# automatically, else the one signed in at the console) is checked before anything changes.
# The state folder %ProgramData%\Vesper Mosaic Display is readable and writable only by SYSTEM,
# Administrators and that account (it holds the box's site membership and the loopback join's
# secret). Administrators own it and the account can't delete or replace it (only what is in
# it), so it can't be swapped for a link to another folder that SYSTEM then opens up. Its
# subfolder "launcher" (the Launcher's machine ID for the box) is written by SYSTEM alone; the
# account may only read it.
# -Disabled registers the task disabled and doesn't start it (an upgrade of a box whose display
# role was turned off by the Vesper Launcher stays off).
# -Stop ends the box and disables the task, waits up to 30 s for the program to exit and exits 1
# when it doesn't; -Resume enables and starts it again.
# -Dir: the install folder (default: this script's folder; the installer runs its own, new
# script from its temporary folder for -Stop).
# Called by the installer and the Vesper Launcher; by hand from an elevated PowerShell:
#   powershell -ExecutionPolicy Bypass -File vesper-mosaic-display-task.ps1 -Install [-User NAME] [-Disabled]
#   powershell -ExecutionPolicy Bypass -File vesper-mosaic-display-task.ps1 -Remove
param(
    [switch]$Install,
    [string]$User,
    [switch]$Disabled,
    [switch]$Remove,
    [switch]$Stop,
    [switch]$Resume,
    [string]$Dir
)
$ErrorActionPreference = 'Stop'
$name = 'Vesper Mosaic Display'
$dir = if ($Dir) { $Dir.TrimEnd('\') } else { Split-Path -Parent $MyInvocation.MyCommand.Path }
$state = Join-Path $env:ProgramData 'Vesper Mosaic Display'
# The Launcher's machine ID for the box (written by SYSTEM, read by the box).
$launcher = Join-Path $state 'launcher'
$exe = Join-Path $dir 'vesper-mosaic-display.exe'

function Stop-Box {
    if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
        # Disabled first, or its every-minute trigger starts the box again while an upgrade
        # replaces the files.
        Disable-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue | Out-Null
        Stop-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    }
    # Also one started by hand from this folder (matched by its path). Stop-Process returns
    # before the process has exited and Windows has let go of the program and its DLLs:
    # waited for, up to 30 s, or an upgrade can't replace them.
    $deadline = (Get-Date).AddSeconds(30)
    while ($true) {
        $left = @(Get-CimInstance Win32_Process -Filter "Name = 'vesper-mosaic-display.exe'" -ErrorAction SilentlyContinue |
            Where-Object { $_.ExecutablePath -and ($_.ExecutablePath -eq $exe) })
        $left | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
        $task = Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
        $running = [bool]($task -and $task.State -eq 'Running')
        if ($left.Count -eq 0 -and -not $running) { return }
        if ((Get-Date) -gt $deadline) {
            if ($left.Count -gt 0) {
                throw "vesper-mosaic-display.exe (process $(($left | ForEach-Object { $_.ProcessId }) -join ', ')) was still running 30 s after it was stopped"
            }
            Write-Warning "The task $name still reports Running, but no vesper-mosaic-display.exe of $dir runs"
            return
        }
        Start-Sleep -Milliseconds 500
    }
}

function Resume-Box {
    if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
        Enable-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue | Out-Null
        Start-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    }
}

# The account the existing task runs for, or $null.
function Get-TaskUser {
    $task = Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    if ($task -and $task.Principal.UserId) { return $task.Principal.UserId }
    return $null
}

# The account Windows signs in to automatically (DOMAIN\name), or $null.
function Get-AutologonUser {
    $k = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon' -ErrorAction SilentlyContinue
    if (-not $k -or "$($k.AutoAdminLogon)".Trim() -ne '1' -or -not $k.DefaultUserName) { return $null }
    if ($k.DefaultDomainName) { return "$($k.DefaultDomainName)\$($k.DefaultUserName)" }
    return "$($k.DefaultUserName)"
}

# The account's SID, or a clear error when Windows doesn't know the name.
function Get-Sid([string]$user) {
    try {
        return (New-Object System.Security.Principal.NTAccount($user)).Translate([System.Security.Principal.SecurityIdentifier]).Value
    } catch {
        throw "Windows has no account named '$user'. Check the account name (DOMAIN\name or name) and run the installer again."
    }
}

# Whether $sid has an Allow rule on $path.
function Test-Right([string]$path, [string]$sid) {
    $rules = (Get-Acl -LiteralPath $path).Access | Where-Object {
        $_.AccessControlType -eq 'Allow' -and
        $(try { $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value } catch { '' }) -eq $sid
    }
    return [bool]$rules
}

# Well-known SIDs: any Windows language.
$system = 'S-1-5-18'
$admins = 'S-1-5-32-544'

# Whether $path is a junction or link (never followed here).
function Test-Link([string]$path) {
    $item = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
    return [bool]($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint))
}

# Removes the link $path itself, never what it points at.
function Remove-Link([string]$path) {
    $item = Get-Item -LiteralPath $path -Force
    Write-Output "Removing the link $path from the box's state folder"
    if ($item.PSIsContainer) { [IO.Directory]::Delete($path, $false) } else { [IO.File]::Delete($path) }
}

function Get-OwnerSid([string]$path) {
    try {
        return (Get-Acl -LiteralPath $path).GetOwner([Security.Principal.SecurityIdentifier]).Value
    } catch {
        return $null
    }
}

# Every link in the state folder removed (the links themselves); in "launcher", whatever
# SYSTEM or Administrators don't own goes too (only SYSTEM writes there).
function Remove-Untrusted {
    $pending = New-Object System.Collections.Generic.Stack[string]
    $pending.Push($state)
    while ($pending.Count -gt 0) {
        $folder = $pending.Pop()
        $inLauncher = ($folder -eq $launcher) -or
            $folder.StartsWith("$launcher\", [StringComparison]::OrdinalIgnoreCase)
        foreach ($item in @(Get-ChildItem -LiteralPath $folder -Force -ErrorAction SilentlyContinue)) {
            $path = $item.FullName
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { Remove-Link $path; continue }
            if ($inLauncher -and (@($system, $admins) -notcontains (Get-OwnerSid $path))) {
                Write-Output "Removing $path (not written by SYSTEM)"
                Remove-Item -LiteralPath $path -Recurse -Force
                continue
            }
            if ($item.PSIsContainer) { $pending.Push($path) }
        }
    }
}

function Invoke-Icacls([string]$what) {
    & icacls.exe @args /C /Q | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "icacls could not $what" }
}

# The state folder made safe, by SYSTEM (this script runs as SYSTEM from the installer and the
# Launcher; the box's account may have changed anything it could). Every icacls acts on the
# path itself, never through a link (/L), and links are removed, never followed:
#  1. a link in place of the folder is removed, then the folder alone is given to
#     Administrators with rights for SYSTEM and Administrators only: from then on the account
#     can't delete, rename or replace it, nor anything in it;
#  2. links in it are removed and everything in it is reset to inherit those rights;
#  3. "launcher" gets its own rights: SYSTEM and Administrators, the account reads;
#  4. the account gets Modify on what is in the folder (inherit-only) and on the folder itself
#     only list, read and add: not delete, not change its rights.
# Checked afterwards, not assumed. (Rights set with /T on every file too left files with no
# rights at all: the Launcher's 0.2.0 on Windows; so the folder's are inherited.)
function Protect-State([string]$sid) {
    if (Test-Link $env:ProgramData) { throw "$env:ProgramData is a link: not making $state there" }
    if (Test-Link $state) { Remove-Link $state }
    Remove-Untrusted
    New-Item -ItemType Directory -Force -Path $state | Out-Null
    Invoke-Icacls "give $state to Administrators" $state /setowner "*$admins" /L
    Invoke-Icacls "set the rights on $state" $state /inheritance:r /grant:r "*${system}:(OI)(CI)F" "*${admins}:(OI)(CI)F" /L
    # Anyone else's rules on the folder itself go (an owner before could have added any).
    $rules = (Get-Acl -LiteralPath $state).GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier])
    foreach ($r in $rules) {
        $who = $r.IdentityReference.Value
        if ($r.AccessControlType -eq 'Deny') {
            Invoke-Icacls "remove a rule on $state" $state /remove:d "*$who" /L
        } elseif (@($system, $admins) -notcontains $who) {
            Invoke-Icacls "remove a rule on $state" $state /remove:g "*$who" /L
        }
    }
    if (Test-Link $state) { throw "$state was replaced by a link while it was made safe" }
    Remove-Untrusted
    if (@(Get-ChildItem -LiteralPath $state -Force).Count -gt 0) {
        Invoke-Icacls "reset the rights in $state" (Join-Path $state '*') /reset /T /L
        Invoke-Icacls "give what is in $state to Administrators" (Join-Path $state '*') /setowner "*$admins" /T /L
    }
    New-Item -ItemType Directory -Force -Path (Join-Path $state 'logs') | Out-Null
    New-Item -ItemType Directory -Force -Path $launcher | Out-Null
    if ((Test-Link (Join-Path $state 'logs')) -or (Test-Link $launcher)) {
        throw "a link appeared in $state while it was made safe"
    }
    Invoke-Icacls "set the rights on $launcher" $launcher /inheritance:r /grant:r "*${system}:(OI)(CI)F" "*${admins}:(OI)(CI)F" "*${sid}:(OI)(CI)RX" /L
    Invoke-Icacls "give $state's rights to the box's account" $state /grant "*${sid}:(OI)(CI)(IO)M" "*${sid}:(RX,WD,AD)" /L
    if ((Get-OwnerSid $state) -ne $admins) { throw "Administrators don't own $state after making it safe" }
    foreach ($p in @($state, (Join-Path $state 'logs'), (Join-Path $state 'screens.json'), $launcher)) {
        if (-not (Test-Path -LiteralPath $p)) { continue }
        if (Test-Link $p) { throw "$p is a link after making $state safe" }
        if (-not (Test-Right $p $system)) { throw "SYSTEM has no rights on $p after making $state safe" }
        if (-not (Test-Right $p $sid)) { throw "the box's account has no rights on $p after making $state safe" }
    }
}

# The local group "idn" (the embedded IDN Node shares its pipe and memory with it), with the
# box's account in it. `net` refuses both harmlessly when they are there already.
function Add-IdnGroup([string]$user) {
    & net.exe localgroup idn /add /comment:"Programs that share the IDN Node" 2>&1 | Out-Null
    & net.exe localgroup idn "$user" /add 2>&1 | Out-Null
}

if ($Stop) {
    try { Stop-Box } catch { [Console]::Error.WriteLine("$_"); exit 1 }
    exit 0
}

if ($Resume) { Resume-Box; exit 0 }

if ($Remove) {
    Stop-Box
    if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $name -Confirm:$false
    }
    exit 0
}

if ($Install) {
    $hadTask = [bool](Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue)
    try {
        # In the try too: on an upgrade the installer's -Stop already disabled the task, and an
        # account that can't be found must bring it back as it was, like any other failure.
        $oldUser = Get-TaskUser
        if (-not $User) { $User = $oldUser }
        if (-not $User) { $User = Get-AutologonUser }
        if (-not $User) { $User = (Get-CimInstance Win32_ComputerSystem).UserName }
        if (-not $User) {
            throw "No display account: Windows doesn't sign in to one automatically and no one is signed in at this PC. Set up the automatic sign-in (or sign in to the display account), then run the installer again, or give the account (/USER=name)."
        }
        $sid = Get-Sid $User
        Stop-Box
        Protect-State $sid
        Add-IdnGroup $User
        $log = Join-Path $state 'logs\vesper-mosaic-display.log'
        $arguments = "run --displays window --state `"$state`" --log-file `"$log`""
        $trigger = New-ScheduledTaskTrigger -AtLogOn -User $User
        # Started again every minute, for ever: RestartCount below only covers a failure to
        # launch, not a box that started and then crashed; IgnoreNew makes the repeat a no-op
        # while it runs.
        $trigger.Repetition = (New-ScheduledTaskTrigger -Once -At (Get-Date) `
            -RepetitionInterval (New-TimeSpan -Minutes 1)).Repetition
        $principal = New-ScheduledTaskPrincipal -UserId $User -LogonType Interactive -RunLevel Limited
        # Working directory: the install folder (only administrators may write there).
        $action = New-ScheduledTaskAction -Execute $exe -Argument $arguments -WorkingDirectory $dir
        $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) `
            -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) `
            -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable `
            -DontStopOnIdleEnd -MultipleInstances IgnoreNew -Priority 4
        Register-ScheduledTask -TaskName $name `
            -Description "Vesper Mosaic Display: shows the site's sources on this PC's screens (in $User's session, which Windows must sign in to automatically)" `
            -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
    } catch {
        # Nothing new registered: the previous task comes back as it was (enabled, unless this
        # install keeps it disabled).
        if ($hadTask -and -not $Disabled) { Resume-Box }
        throw
    }
    if ($Disabled) {
        Disable-ScheduledTask -TaskName $name | Out-Null
        Write-Output "Registered for $User, disabled (the Vesper Launcher's display role is off)."
        exit 0
    }
    if (-not (Get-AutologonUser)) {
        Write-Warning "Windows doesn't sign in automatically: after a restart the screens stay dark until $User signs in."
    }
    # Runs now only if that account is signed in; else at its next sign-in.
    try {
        Start-ScheduledTask -TaskName $name
        Write-Output "Registered for $User and started."
    } catch {
        Write-Output "Registered for $User; it starts when $User signs in."
    }
    exit 0
}

Write-Error 'Use -Install, -Remove, -Stop or -Resume.'
