# Start the app in $Folder and wait for a window whose title is like $Title.
param(
    [Parameter(Mandatory)][string]$Folder,
    [Parameter(Mandatory)][string]$Title
)
$ErrorActionPreference = 'Stop'
$folder = (Resolve-Path -LiteralPath $Folder).Path
$app = Start-Process -FilePath (Join-Path $folder 'AsciiDoc Editor.exe') -WorkingDirectory $folder -PassThru
try {
    $timer = [System.Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 500
        $app.Refresh()
        if ($app.HasExited) { throw "The app stopped during startup with code $($app.ExitCode)." }
        if ($timer.Elapsed.TotalSeconds -ge 60) {
            throw "No window with the title '$Title'. The last title was '$($app.MainWindowTitle)'."
        }
    } until ($app.MainWindowTitle -clike $Title)
    Write-Host "Started: $($app.MainWindowTitle)"
} finally {
    if (!$app.HasExited) {
        [void]$app.CloseMainWindow()
        if (!$app.WaitForExit(5000)) { $app.Kill() }
    }
    $app.Dispose()
}
