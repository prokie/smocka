# Build once, then start a host on the left half of the secondary monitor and a joiner on the
# right. Pass -Monitor primary (or set SMOCKA_MONITOR=primary) to use the primary monitor instead.
# Pass -Players N (or set SMOCKA_PLAYERS=N, default 2, e.g. `.\tools\dev.ps1 -Players 8`) to also
# spawn N-2 headless joiners (`P3`..`PN`) with no window or GPU rendering, for testing 3-8 player
# games on one machine. They play by themselves. Closing the joiner (or Ctrl+C) closes the host and
# every headless joiner.
# Pass -Windows 1 (or set SMOCKA_WINDOWS=1, default 2) to only open the host's window and make every
# joiner headless (`P2`..`PN`), e.g. `.\tools\dev.ps1 -Windows 1 -Players 4`. Closing the host (or
# Ctrl+C) then closes every joiner.
# Extra arguments go to `cargo build`, e.g. `.\tools\dev.ps1 -Release` or
# `.\tools\dev.ps1 --release`.
# Shows the game's debug logs (set RUST_LOG to override), each line marked [host], [join], or
# [p2].., and keeps each player's log in logs\<peer>.log.
# Only the host plays sound: the joiner is muted, so nothing is heard twice.
# Pass -Lag good|average|poor (or set SMOCKA_LAG=good|average|poor) to play as if over the
# internet: all peers get `--lag` (see the README), e.g. `.\tools\dev.ps1 -Lag average`.
[CmdletBinding(PositionalBinding = $false)]
param(
    [int]$Players = $(if ($env:SMOCKA_PLAYERS) { [int]$env:SMOCKA_PLAYERS } else { 2 }),
    [int]$Windows = $(if ($env:SMOCKA_WINDOWS) { [int]$env:SMOCKA_WINDOWS } else { 2 }),
    [ValidateSet('primary', 'secondary')]
    [string]$Monitor = $(if ($env:SMOCKA_MONITOR) { $env:SMOCKA_MONITOR } else { 'secondary' }),
    [ValidateSet('', 'good', 'average', 'poor')]
    [string]$Lag = $(if ($env:SMOCKA_LAG) { $env:SMOCKA_LAG } else { '' }),
    [switch]$Release,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$CargoArgs = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ($Players -lt 2) {
    [Console]::Error.WriteLine("SMOCKA_PLAYERS must be an integer >= 2 (got: $Players)")
    exit 2
}

if ($Windows -ne 1 -and $Windows -ne 2) {
    [Console]::Error.WriteLine("SMOCKA_WINDOWS must be 1 or 2 (got: $Windows)")
    exit 2
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
try {
    $buildArgs = @()
    if ($CargoArgs) {
        $buildArgs += $CargoArgs
    }
    if ($Release -and ($buildArgs -notcontains '--release')) {
        $buildArgs += '--release'
    }

    & cargo build @buildArgs
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
} finally {
    Pop-Location
}

$profile = if ($buildArgs -contains '--release') { 'release' } else { 'debug' }
$game = Join-Path $root "target\$profile\smocka.exe"
$targetLibDir = (& rustc --print target-libdir).Trim()
# Started directly, not through cargo, Windows finds Bevy's and Rust's DLLs via PATH.
$childPath = "$root\target\$profile;$targetLibDir;$env:PATH"
# The game's `debug!` logs too; the graphics libraries only when something's wrong (see README).
$childRustLog = if ($env:RUST_LOG) { $env:RUST_LOG } else { 'info,smocka=debug,wgpu=error,naga=warn' }
# Started directly, not through cargo, the game would look for `assets\` next to the binary.
$childAssetRoot = $root

$logs = Join-Path $root 'logs'
if (-not (Test-Path $logs)) {
    New-Item -ItemType Directory -Path $logs -Force | Out-Null
}

if (-not ('SmockaDevPeer' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;

public sealed class SmockaDevPeer : IDisposable
{
    private static readonly object ConsoleLock = new object();
    private static readonly Regex AnsiRegex = new Regex(@"\x1b\[[0-9;]*m", RegexOptions.Compiled);

    private readonly string _prefix;
    private readonly object _writerLock = new object();
    private StreamWriter _writer;
    private Process _process;
    private bool _disposed;

    public bool HasExited
    {
        get
        {
            if (_process == null)
            {
                return true;
            }
            try
            {
                return _process.HasExited;
            }
            catch (InvalidOperationException)
            {
                return true;
            }
        }
    }

    public static SmockaDevPeer Start(
        string peer,
        string exePath,
        string[] args,
        string workingDirectory,
        string logPath,
        string pathEnv,
        string rustLogEnv,
        string assetRootEnv)
    {
        SmockaDevPeer handle = new SmockaDevPeer(peer, logPath);
        ProcessStartInfo psi = new ProcessStartInfo();
        psi.FileName = exePath;
        psi.Arguments = JoinArgs(args);
        psi.WorkingDirectory = workingDirectory;
        psi.UseShellExecute = false;
        psi.CreateNoWindow = true;
        psi.RedirectStandardOutput = true;
        psi.RedirectStandardError = true;
        psi.StandardOutputEncoding = Encoding.UTF8;
        psi.StandardErrorEncoding = Encoding.UTF8;
        psi.EnvironmentVariables["PATH"] = pathEnv;
        psi.EnvironmentVariables["RUST_LOG"] = rustLogEnv;
        psi.EnvironmentVariables["BEVY_ASSET_ROOT"] = assetRootEnv;

        Process proc = new Process();
        proc.StartInfo = psi;
        proc.EnableRaisingEvents = true;
        proc.OutputDataReceived += handle.OnData;
        proc.ErrorDataReceived += handle.OnData;

        handle._process = proc;
        try
        {
            proc.Start();
            proc.BeginOutputReadLine();
            proc.BeginErrorReadLine();
        }
        catch
        {
            handle.Dispose();
            throw;
        }
        return handle;
    }

    private SmockaDevPeer(string peer, string logPath)
    {
        _prefix = "[" + peer + "] ";
        _writer = new StreamWriter(logPath, false, new UTF8Encoding(false));
        _writer.AutoFlush = true;
    }

    private void OnData(object sender, DataReceivedEventArgs e)
    {
        if (e.Data == null)
        {
            return;
        }
        string line = e.Data;
        lock (ConsoleLock)
        {
            Console.WriteLine(_prefix + line);
        }
        string clean = AnsiRegex.Replace(line, string.Empty);
        lock (_writerLock)
        {
            if (!_disposed && _writer != null)
            {
                _writer.WriteLine(clean);
            }
        }
    }

    public void Stop()
    {
        if (_process != null)
        {
            try
            {
                if (!_process.HasExited)
                {
                    _process.Kill();
                }
            }
            catch (InvalidOperationException)
            {
            }
            catch (System.ComponentModel.Win32Exception)
            {
            }

            try
            {
                if (_process.WaitForExit(2000))
                {
                    // Ensure async OutputDataReceived/ErrorDataReceived callbacks finish draining.
                    _process.WaitForExit();
                }
            }
            catch (InvalidOperationException)
            {
            }

            _process.OutputDataReceived -= OnData;
            _process.ErrorDataReceived -= OnData;
            _process.Dispose();
            _process = null;
        }

        lock (_writerLock)
        {
            _disposed = true;
            if (_writer != null)
            {
                try
                {
                    _writer.Flush();
                    _writer.Dispose();
                }
                catch (ObjectDisposedException)
                {
                }
                _writer = null;
            }
        }
    }

    public void Dispose()
    {
        Stop();
    }

    private static string JoinArgs(string[] args)
    {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < args.Length; i++)
        {
            if (i > 0)
            {
                sb.Append(' ');
            }
            sb.Append(QuoteArg(args[i]));
        }
        return sb.ToString();
    }

    private static string QuoteArg(string arg)
    {
        if (arg.Length > 0 && arg.IndexOfAny(new char[] { ' ', '\t', '"' }) == -1)
        {
            return arg;
        }
        StringBuilder sb = new StringBuilder();
        sb.Append('"');
        int backslashes = 0;
        for (int i = 0; i < arg.Length; i++)
        {
            char c = arg[i];
            if (c == '\\')
            {
                backslashes++;
            }
            else if (c == '"')
            {
                sb.Append('\\', backslashes * 2 + 1);
                sb.Append('"');
                backslashes = 0;
            }
            else
            {
                if (backslashes > 0)
                {
                    sb.Append('\\', backslashes);
                    backslashes = 0;
                }
                sb.Append(c);
            }
        }
        if (backslashes > 0)
        {
            sb.Append('\\', backslashes * 2);
        }
        sb.Append('"');
        return sb.ToString();
    }
}
'@
}

$monitorArgs = @()
if ($Monitor -eq 'secondary') {
    $monitorArgs += '--secondary'
}
$lagArgs = @()
if ($Lag) {
    $lagArgs += "--lag=$Lag"
}

$peers = New-Object System.Collections.Generic.List[SmockaDevPeer]
try {
    $hostArgs = @('host', '--left', '--name=Host') + $monitorArgs + $lagArgs
    $hostPeer = [SmockaDevPeer]::Start(
        'host',
        $game,
        $hostArgs,
        $root,
        (Join-Path $logs 'host.log'),
        $childPath,
        $childRustLog,
        $childAssetRoot
    )
    $peers.Add($hostPeer)

    # Give the host a moment to start listening before joiners knock.
    for ($tick = 0; $tick -lt 10; $tick++) {
        if ($hostPeer.HasExited) {
            break
        }
        Start-Sleep -Milliseconds 100
    }

    # The host is player 1, and the joiner's window (if there is one) is player 2.
    for ($i = $Windows + 1; $i -le $Players; $i++) {
        $peerName = "p$i"
        $headlessArgs = @('join', '--headless', "--name=P$i") + $lagArgs
        $headlessPeer = [SmockaDevPeer]::Start(
            $peerName,
            $game,
            $headlessArgs,
            $root,
            (Join-Path $logs "$peerName.log"),
            $childPath,
            $childRustLog,
            $childAssetRoot
        )
        $peers.Add($headlessPeer)
    }

    if ($Windows -eq 1) {
        $waitTarget = $hostPeer
    } else {
        $joinArgs = @('join', '--right', '--name=Joiner', '--mute') + $monitorArgs + $lagArgs
        $joinPeer = [SmockaDevPeer]::Start(
            'join',
            $game,
            $joinArgs,
            $root,
            (Join-Path $logs 'join.log'),
            $childPath,
            $childRustLog,
            $childAssetRoot
        )
        $peers.Add($joinPeer)
        $waitTarget = $joinPeer
    }

    while (-not $waitTarget.HasExited) {
        Start-Sleep -Milliseconds 100
    }
} finally {
    foreach ($peer in $peers) {
        $peer.Stop()
    }
}
