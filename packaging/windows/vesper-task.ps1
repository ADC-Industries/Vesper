# Registers (or removes) the Vesper server as the scheduled task "Vesper". Two ways to run it:
# - headless (the default): at boot, before anyone logs in, as SYSTEM, with no window;
# - -Desktop ("Show screens on this PC's monitors"): when -User logs on, in that user's session,
#   so display outputs can show windows on this PC's monitors (a SYSTEM process at startup can't
#   draw on anyone's desktop). The server then runs only while that user is signed in. Without
#   -User an upgrade keeps the user the existing logon task runs as; a first install, or
#   -ConsoleUser (the installer's account box left empty), takes the user signed in at the
#   console.
# The vesper.exe the task starts runs the server's programs (vesper.exe --role ...) and starts
# one that crashed again by itself. The task is started again every minute (while it isn't
# running), so the server is back about a minute after that one ended. The data folder is readable and writable only by SYSTEM,
# Administrators and (with -Desktop) that user.
# -Stop stops the server and disables the task (it stays stopped), stops every program run
# from the install folder (the server's programs and IDN's helpers, all vesper.exe), waits up to
# 30 s for them to exit
# and exits 1 when one doesn't; -Resume enables and starts
# the existing task again (by hand; the installer, when an upgrade fails after -Stop, runs the
# same two commands inline, since the installed script may predate -Resume). A failed
# -Install leaves the previous task as it was, enabled.
# -PrepareGpu has this PC's graphics driver compile the server's shaders (`vesper.exe
# prepare-gpu` in -Dir), as the account the existing task runs as: the driver keeps them for each
# account. The installer runs it on an upgrade before -Stop, from the new files in a folder of
# their own, so the old server runs on meanwhile; a first -Install does the same once the server
# is started. It takes at most a minute and never fails: without it Vesper Transept only starts
# a few seconds later, once.
# -Dir: the install folder (default: this script's folder; the installer runs its own, new
# script from its temporary folder for -Stop, whatever script an earlier version installed).
# Called by the installer; can be run by hand from an elevated PowerShell:
#   powershell -ExecutionPolicy Bypass -File vesper-task.ps1 -Install [-Desktop [-User NAME | -ConsoleUser]]
#   powershell -ExecutionPolicy Bypass -File vesper-task.ps1 -Remove
param(
    [switch]$Install,
    [switch]$Desktop,
    [string]$User,
    [switch]$ConsoleUser,
    [switch]$Remove,
    [switch]$Stop,
    [switch]$Resume,
    [switch]$PrepareGpu,
    [string]$Dir
)
$ErrorActionPreference = 'Stop'
$name = 'Vesper'
$dir = if ($Dir) { $Dir.TrimEnd('\') } else { Split-Path -Parent $MyInvocation.MyCommand.Path }
$data = Join-Path $env:ProgramData 'Vesper'

function Stop-Vesper {
    if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
        # Disabled first, or its every-minute trigger starts the server again while an upgrade
        # replaces the files; -Install enables it again (Enable-ScheduledTask by hand).
        Disable-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue | Out-Null
        Stop-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    }
    # Stop-ScheduledTask ends the task's process; make sure nothing run from this folder still
    # holds its files: vesper.exe (say one started by hand) and every helper, such as the
    # plugin host of Vesper Cantor's desk (vesper.exe --idn-helper idn-plugin-host; an older
    # version's idn-plugin-host.exe), which can outlive a vesper.exe that was killed (the
    # installer then could not replace it: bug run 3). The vesper.exe that starts the others is
    # stopped first (the one without --role and --idn-helper; Windows ends its programs with
    # it), so nothing is started again meanwhile. Matched by
    # Win32_Process.ExecutablePath under this folder (case-insensitive), which a 32-bit
    # PowerShell can read for a 64-bit process too (Get-Process's Path can't).
    # Stop-Process returns before the process has exited and Windows has let go of its files:
    # waited for, up to 30 s, or the files can't be replaced (0.4.3's upgrades).
    $prefix = ($dir.TrimEnd('\') + '\').ToLowerInvariant()
    $deadline = (Get-Date).AddSeconds(30)
    while ($true) {
        $left = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue |
            Where-Object { $_.ExecutablePath -and $_.ExecutablePath.ToLowerInvariant().StartsWith($prefix) } |
            Sort-Object @{ Expression = { if ($_.Name -ieq 'vesper.exe' -and "$($_.CommandLine)" -notmatch '--idn-helper|--role') { 0 } else { 1 } } })
        $left | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
        $task = Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
        $running = [bool]($task -and $task.State -eq 'Running')
        if ($left.Count -eq 0 -and -not $running) { return }
        if ((Get-Date) -gt $deadline) {
            if ($left.Count -gt 0) {
                throw "still running 30 s after they were stopped: $(($left | ForEach-Object { "$($_.Name) (process $($_.ProcessId))" }) -join ', ')"
            }
            # The task still says Running with nothing of this folder left: nothing holds the
            # files.
            Write-Warning "The task $name still reports Running, but nothing from $dir runs"
            return
        }
        Start-Sleep -Milliseconds 500
    }
}

# The user an existing logon task (-Desktop) runs as, or $null.
function Get-TaskUser {
    $task = Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    if ($task -and $task.Principal.LogonType -eq 'Interactive' -and $task.Principal.UserId) {
        return $task.Principal.UserId
    }
    return $null
}

# Only SYSTEM, Administrators and (with -Desktop) the task's user may read or write the data
# folder: the SYSTEM task must not load anything another user dropped there, and the folder
# holds the site's and sign-ins' state. Well-known SIDs, so it works on any Windows language.
function Protect-Data([string]$user) {
    # Back to inherited rights everywhere (drops a previous -Desktop user's grants), then the
    # folder itself stops inheriting ProgramData's (Users may create files there).
    & icacls.exe $data /reset /T /C /Q | Out-Null
    & icacls.exe $data /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' /C /Q | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "icacls could not set the rights on $data" }
    if ($user) {
        & icacls.exe $data /grant "${user}:(OI)(CI)M" /C /Q | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "icacls could not give $user rights on $data" }
    }
}

# The existing task enabled and started again (after a -Stop whose upgrade failed).
function Resume-Vesper {
    if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
        Enable-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue | Out-Null
        Start-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    }
}

# `vesper.exe prepare-gpu` as $principal, in a task of its own that is gone afterwards. Says in
# one line how it went.
function Invoke-PrepareGpu($principal) {
    $once = "$name GPU"
    $limit = 60
    try {
        $exe = Join-Path $dir 'vesper.exe'
        if ($principal.LogonType -eq 'Interactive') {
            # No console window in the user's session (as the server's own task, below).
            $action = New-ScheduledTaskAction -Execute (Join-Path $env:SystemRoot 'System32\conhost.exe') `
                -Argument "--headless `"$exe`" prepare-gpu" -WorkingDirectory $dir
        } else {
            $action = New-ScheduledTaskAction -Execute $exe -Argument 'prepare-gpu' -WorkingDirectory $dir
        }
        $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Seconds $limit) `
            -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
        Register-ScheduledTask -TaskName $once -Description 'Vesper: shaders for the next start (removed by itself)' `
            -Action $action -Principal $principal -Settings $settings -Force | Out-Null
        $started = Get-Date
        Start-ScheduledTask -TaskName $once
        while ($true) {
            Start-Sleep -Milliseconds 250
            $secs = [int]((Get-Date) - $started).TotalSeconds
            # 0x41301: it runs; 0x41303: it hasn't run yet (its user isn't signed in).
            $result = (Get-ScheduledTaskInfo -TaskName $once).LastTaskResult
            if ($result -eq 0x41303 -and $secs -ge 10) { return 'GPU: not prepared, the task did not start' }
            if ($result -ne 0x41301 -and $result -ne 0x41303) { return "GPU: prepared in $secs s (exit $result)" }
            if ($secs -ge $limit) { return "GPU: not prepared in $limit s" }
        }
    } catch {
        return "GPU: not prepared: $_"
    } finally {
        Stop-ScheduledTask -TaskName $once -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskName $once -Confirm:$false -ErrorAction SilentlyContinue
    }
}

# The account's SID, or a clear error when Windows doesn't know the name (a typo in the
# installer's account box): checked before anything is changed.
function Assert-Account([string]$user) {
    try {
        (New-Object System.Security.Principal.NTAccount($user)).Translate([System.Security.Principal.SecurityIdentifier]) | Out-Null
    } catch {
        throw "Windows has no account named '$user'. Check the account name (DOMAIN\name or name) and run the installer again."
    }
}

if ($Stop) {
    try { Stop-Vesper } catch { [Console]::Error.WriteLine("$_"); exit 1 }
    exit 0
}

if ($Resume) { Resume-Vesper; exit 0 }

if ($PrepareGpu) {
    $task = Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    if ($task) { Invoke-PrepareGpu $task.Principal }
    exit 0
}

if ($Remove) {
    Stop-Vesper
    if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $name -Confirm:$false
    }
    exit 0
}

if ($Install) {
    # Read before Stop-Vesper/Register replace anything: an upgrade keeps the task's user, and a
    # failure puts the previous task back as it was.
    $hadTask = [bool](Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue)
    $oldUser = Get-TaskUser
    if ($Desktop -and -not $User -and -not $ConsoleUser) { $User = $oldUser }
    if ($Desktop -and -not $User) {
        # The person at this PC (the installer itself may run as another, elevated account).
        $User = (Get-CimInstance Win32_ComputerSystem).UserName
    }
    if ($Desktop -and -not $User) { $User = "$env:USERDOMAIN\$env:USERNAME" }
    try {
        if ($Desktop) { Assert-Account $User }
        Stop-Vesper
        New-Item -ItemType Directory -Force -Path (Join-Path $data 'logs') | Out-Null
        New-Item -ItemType Directory -Force -Path (Join-Path $data 'portable') | Out-Null
        $exe = Join-Path $dir 'vesper.exe'
        $arguments = "--data `"$data`" --ui-dir `"$(Join-Path $dir 'ui')`" --log-file `"$(Join-Path $data 'logs\vesper.log')`""
        if ($Desktop) {
            # Files the SYSTEM task wrote before must stay writable for the user.
            Protect-Data $User
            $arguments += ' --displays window'
            $trigger = New-ScheduledTaskTrigger -AtLogOn -User $User
            $principal = New-ScheduledTaskPrincipal -UserId $User -LogonType Interactive -RunLevel Limited
            $description = "Vesper presentation server (in $User's session: shows screens on this PC's monitors)"
        } else {
            Protect-Data $null
            # Session 0 has no desktop anyone sees: no display outputs (they would open windows
            # nobody can see). "Show screens on this PC's monitors" is the -Desktop task.
            $arguments += ' --displays none'
            $trigger = New-ScheduledTaskTrigger -AtStartup
            $principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
            $description = 'Vesper presentation server (headless)'
        }
        # Started again every minute, for ever: RestartCount below only covers a failure to
        # launch, not a server that started and then crashed; MultipleInstances IgnoreNew makes
        # the repeat a no-op while it runs.
        $trigger.Repetition = (New-ScheduledTaskTrigger -Once -At (Get-Date) `
            -RepetitionInterval (New-TimeSpan -Minutes 1)).Repetition
        # Working directory: the install folder (only administrators may write there), so no DLL
        # a user drops into a writable folder is found through the current directory.
        if ($Desktop) {
            # vesper.exe is a console program (so `vesper` run in a terminal prints there): run
            # in the user's session it would get a console window nobody needs, and closing it
            # would stop the server. Windows' console host without a window runs it instead
            # (Windows 10 1809 and later); its log is vesper.log either way. Stop-Vesper ends
            # vesper.exe by its path, and conhost ends with it.
            $conhost = Join-Path $env:SystemRoot 'System32\conhost.exe'
            $action = New-ScheduledTaskAction -Execute $conhost `
                -Argument "--headless `"$exe`" $arguments" -WorkingDirectory $dir
        } else {
            $action = New-ScheduledTaskAction -Execute $exe -Argument $arguments -WorkingDirectory $dir
        }
        # No time limit (the default stops a task after 72 hours), retry a failed launch, run on
        # battery, never start a second copy.
        $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) `
            -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) `
            -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable `
            -MultipleInstances IgnoreNew -Priority 4
        Register-ScheduledTask -TaskName $name -Description $description `
            -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
    } catch {
        # Nothing new registered: the previous task comes back as it was (its user's rights on
        # the data folder, enabled, started), so a failed upgrade still runs the old server.
        if ($hadTask) {
            try { Protect-Data $oldUser } catch { Write-Warning "Could not restore the rights on ${data}: $_" }
            Resume-Vesper
        }
        throw
    }
    Start-ScheduledTask -TaskName $name
    # (An upgrade did it before the old server was stopped.)
    if (-not $hadTask) { Invoke-PrepareGpu $principal }
    exit 0
}

Write-Error 'Use -Install, -Remove, -Stop, -Resume or -PrepareGpu.'
