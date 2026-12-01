# Spike S1: cold start and idle memory of the release desktop client (ADR-0015).
#
# For each run: start the app, time the main window, read the page's own timing marks over
# the DevTools protocol (when -CdpPort is set), wait -SettleSeconds, then sum memory over the
# process tree (the client and every msedgewebview2 child). Optionally navigates to a probe
# route (-Route '#/dev/pixi') before the memory sample.
param(
    [Parameter(Mandatory)] [string] $Exe,
    [int] $Runs = 3,
    [int] $SettleSeconds = 10,
    [int] $CdpPort = 0,
    [string] $Route = ''
)
$ErrorActionPreference = 'Stop'
# GNU builds load WebView2Loader.dll from the exe's folder (MSVC builds link it statically).
# Without it Windows shows a modal "DLL not found" dialog instead of starting the app.
if (-not (Test-Path (Join-Path (Split-Path $Exe) 'WebView2Loader.dll'))) {
    throw "WebView2Loader.dll is missing next to $Exe; copy it from the build folder first"
}$cdp = Join-Path $PSScriptRoot 'cdp.mjs'

function Get-Tree([int] $RootId) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine
    $ids = [System.Collections.Generic.List[int]]::new()
    $ids.Add($RootId)
    for ($i = 0; $i -lt $ids.Count; $i++) {
        foreach ($p in $all | Where-Object ParentProcessId -eq $ids[$i]) { $ids.Add([int]$p.ProcessId) }
    }
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $ids -contains $_.IDProcess }
    foreach ($id in $ids) {
        $p = Get-Process -Id $id -ErrorAction SilentlyContinue
        if (-not $p) { continue }
        $cmd = ($all | Where-Object ProcessId -eq $id).CommandLine
        $kind = if ($cmd -match '--type=([a-z-]+)') { $Matches[1] } elseif ($p.ProcessName -eq 'msedgewebview2') { 'browser' } else { 'client' }
        if ($cmd -match '--utility-sub-type=([A-Za-z.]+)') { $kind += ' ' + ($Matches[1] -replace '^.*\.', '') }
        [pscustomobject]@{
            Id         = $id
            Name       = $p.ProcessName
            Kind       = $kind
            WorkingSet = $p.WorkingSet64 / 1MB
            Private    = $p.PrivateMemorySize64 / 1MB
            PrivateWS  = (($perf | Where-Object IDProcess -eq $id).WorkingSetPrivate) / 1MB
        }
    }
}

if ($CdpPort) { $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$CdpPort" }
else { Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue }

foreach ($run in 1..$Runs) {
    $proc = Start-Process -FilePath $Exe -PassThru
    $start = $proc.StartTime
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($proc.MainWindowHandle -eq 0 -and $sw.ElapsedMilliseconds -lt 20000) {
        Start-Sleep -Milliseconds 5
        $proc.Refresh()
    }
    $windowMs = ((Get-Date) - $start).TotalMilliseconds
    $line = "run ${run}: window after {0:N0} ms" -f $windowMs
    if ($CdpPort) {
        $expr = "(async () => { for (let i = 0; i < 400 && !performance.getEntriesByName('app-mounted').length; i++) await new Promise(r => setTimeout(r, 25)); const m = performance.getEntriesByName('app-mounted')[0]; const fcp = performance.getEntriesByName('first-contentful-paint')[0]; return { origin: location.origin, timeOrigin: performance.timeOrigin, mounted: m && m.startTime, fcp: fcp && fcp.startTime }; })()"
        $t = node $cdp $CdpPort $expr | ConvertFrom-Json
        $startEpoch = [DateTimeOffset]::new($start.ToUniversalTime()).ToUnixTimeMilliseconds() + ($start.Ticks % 10000) / 10000
        $line += "; navigation +{0:N0} ms; mounted +{1:N0} ms; first paint +{2:N0} ms (origin {3})" -f `
            ($t.timeOrigin - $startEpoch), ($t.timeOrigin + $t.mounted - $startEpoch), ($t.timeOrigin + $t.fcp - $startEpoch), $t.origin
        if ($Route) { node $cdp $CdpPort "location.hash = '$Route'; true" | Out-Null }
    }
    Start-Sleep -Seconds $SettleSeconds
    $tree = @(Get-Tree $proc.Id)
    $client = $tree | Where-Object Id -eq $proc.Id
    $line += "`n  client: WS {0:N1} MB, private {1:N1} MB, private WS {2:N1} MB" -f $client.WorkingSet, $client.Private, $client.PrivateWS
    $line += "`n  tree ({0} processes): WS {1:N1} MB, private {2:N1} MB, private WS {3:N1} MB" -f $tree.Count,
        ($tree | Measure-Object WorkingSet -Sum).Sum, ($tree | Measure-Object Private -Sum).Sum, ($tree | Measure-Object PrivateWS -Sum).Sum
    Write-Output $line
    if ($run -eq $Runs) {
        $tree | Sort-Object PrivateWS -Descending | Format-Table Name, Kind, Id, @{n='WS MB';e={'{0:N1}' -f $_.WorkingSet}}, @{n='Private MB';e={'{0:N1}' -f $_.Private}}, @{n='Private WS MB';e={'{0:N1}' -f $_.PrivateWS}} | Out-String | Write-Output
        if ($CdpPort) { Write-Output ("page: " + (node $cdp $CdpPort "JSON.stringify(window.__spike)")) }
    }
    # Close the window the way a user would, so WebView2 shuts its profile down cleanly;
    # force-kill only what is left after 10 s.
    [void]$proc.CloseMainWindow()
    if (-not $proc.WaitForExit(3000)) { Write-Output '  (window close timed out; killing)' }
    foreach ($p in $tree) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ((Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $tree.Id -contains $_.ProcessId }) -and $sw.ElapsedMilliseconds -lt 10000) {
        Start-Sleep -Milliseconds 100
    }
    Start-Sleep -Seconds 2
}
