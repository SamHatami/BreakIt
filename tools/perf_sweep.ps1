# Runs the scripted perf run (crates/breakit-game/src/perfrun.rs) over
# sheets, quality presets and water backends, appending to one CSV.
#
#   pwsh tools/perf_sweep.ps1 [-Out perf.csv] [-Exe target/release/breakit-game.exe]
#                             [-Qualities low,medium,high,ultra] [-Repeat 1]
param(
    [string]$Out = "perf.csv",
    [string]$Exe = "target/release/breakit-game.exe",
    [string[]]$Qualities = @("low", "medium", "high", "ultra"),
    [int]$Repeat = 1,
    [string]$Size = "1920x1080"
)

# (label, sheet, truss, water backends to try)
$cases = @(
    @{ Label = "bridge";   Sheet = "B-01"; Truss = "";     Water = @("cpu") },
    @{ Label = "collapse"; Sheet = "B-01"; Truss = "weak"; Water = @("cpu") },
    @{ Label = "flume";    Sheet = "F-01"; Truss = "";     Water = @("cpu", "gpu") }
)

# `pwsh -File` passes "low,medium" as one string.
$Qualities = $Qualities | ForEach-Object { $_ -split ',' }

foreach ($r in 1..$Repeat) {
    foreach ($c in $cases) {
        foreach ($q in $Qualities) {
            foreach ($w in $c.Water) {
                $env:BREAKIT_PERF_RUN = $Out
                $env:BREAKIT_PERF_LABEL = $c.Label
                $env:BREAKIT_PERF_SIZE = $Size
                $env:BREAKIT_SHEET = $c.Sheet
                $env:BREAKIT_QUALITY = $q
                $env:BREAKIT_WATER = $w
                if ($c.Truss) { $env:BREAKIT_TRUSS = $c.Truss } else { Remove-Item Env:BREAKIT_TRUSS -ErrorAction SilentlyContinue }
                # Other compilers on the machine skew every number: wait them out.
                while (Get-Process rustc, cc, link -ErrorAction SilentlyContinue) { Start-Sleep 10 }
                Write-Host "run $r  $($c.Label)  $q  water=$w"
                $p = Start-Process -FilePath $Exe -PassThru
                if (-not $p.WaitForExit(120000)) {
                    Write-Warning "timed out, killing"
                    $p.Kill()
                }
            }
        }
    }
}
Get-ChildItem Env:BREAKIT_* | ForEach-Object { Remove-Item "Env:$($_.Name)" }
