$ErrorActionPreference = 'Stop'
try {
    $path = $env:OCE_REMOVE_PATH
    $original = (Get-FileHash -LiteralPath $path).Hash
    $app = Get-Process -Id $env:OCE_REMOVE_PID -ErrorAction SilentlyContinue
    if ($app -and !$app.WaitForExit(30000)) { throw 'OCE is still running.' }
    if ((Get-FileHash -LiteralPath $path).Hash -ne $original) { throw 'The application has changed.' }
    Add-Type -AssemblyName Microsoft.VisualBasic
    [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($path, 'OnlyErrorDialogs', 'SendToRecycleBin', 'ThrowException')
} catch {
    Add-Type -AssemblyName System.Windows.Forms
    [System.Windows.Forms.MessageBox]::Show("Please remove the current OCE executable manually.$([Environment]::NewLine)$_", 'OCE')
}
