# Windows UI Automation fallback on disposable, private CI runners.
param($Window, [IntPtr]$Handle)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true' -or $env:FILEONAUT_CAPTURE -ne '1') {
    throw 'Only for the disposable screenshot job'
}
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FileonautWindow {
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr window, int command);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);

    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect rect);
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int left, top, right, bottom; }
}
'@
function Find-AppElement([string]$Name, [int]$Index = 0) {
    $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, $Name)
    for ($attempt = 0; $attempt -lt 18; $attempt++) {
        $found = $Window.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)
        if ($found.Count -gt $Index) { return $found[$Index] }
        Start-Sleep -Milliseconds 200
    }
    throw "Control unavailable: $Name"
}
function Invoke-AppElement([string]$Name) {
    $item = Find-AppElement $Name
    $action = $null
    if ($item.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$action)) {
        $action.Invoke()
    } else {
        $item.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Toggle()
    }
    Start-Sleep -Milliseconds 650
}
function Open-Sample([int]$Index, [string]$Folder, [string]$Expected) {
    $box = Find-AppElement 'Directory path' $Index
    $box.SetFocus()
    $value = $box.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    $value.SetValue((Join-Path "$env:SystemDrive\Fileonaut Studio" $Folder))
    Invoke-AppElement 'Go'
    $null = Find-AppElement $Expected
}
function Save-AppFrame([string]$Name) {
    $rect = New-Object 'FileonautWindow+Rect'
    if (-not [FileonautWindow]::GetClientRect($Handle, [ref]$rect)) { throw 'No window bounds' }
    if ($rect.right -lt 800 -or $rect.bottom -lt 550) { throw 'Application is minimized' }
    $image = [Drawing.Bitmap]::new($rect.right, $rect.bottom)
    try {
        $graphics = [Drawing.Graphics]::FromImage($image)
        try {
            $dc = $graphics.GetHdc()
            try {
                if (-not [FileonautWindow]::PrintWindow($Handle,$dc,3)) { throw 'No window pixels' }
            } finally { $graphics.ReleaseHdc($dc) }
        } finally { $graphics.Dispose() }
        $colors = @{}
        for ($y=0; $y -lt $image.Height; $y+=17) {
            for ($x=0; $x -lt $image.Width; $x+=19) { $colors[$image.GetPixel($x,$y).ToArgb()] = 1 }
        }
        if ($colors.Count -lt 40) { throw 'Window did not render' }
        $image.Save((Join-Path $PSScriptRoot "../../windows-screens/en-$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
    } finally { $image.Dispose() }
}
# Capture the full client area at native resolution, even on a small CI display.
$null = [FileonautWindow]::ShowWindowAsync($Handle, 9)
Start-Sleep -Milliseconds 800
$bounds = New-Object 'FileonautWindow+Rect'
if (-not [FileonautWindow]::SetWindowPos($Handle, [IntPtr]::Zero, 0, 0, 1600, 1000, 4)) { throw 'Window resize failed' }
Start-Sleep -Milliseconds 600
if (-not [FileonautWindow]::GetClientRect($Handle, [ref]$bounds)) { throw 'Cannot measure client area' }
$width = 1600 + 1536 - $bounds.right
$height = 1000 + 960 - $bounds.bottom
if (-not [FileonautWindow]::SetWindowPos($Handle, [IntPtr]::Zero, 0, 0, $width, $height, 4)) { throw 'Client resize failed' }
Start-Sleep -Milliseconds 800
Invoke-AppElement 'Dual pane'
Open-Sample 0 'Coast' 'Brief.txt'
Open-Sample 1 'Archive' 'Index.csv'
Invoke-AppElement 'Change theme'
Save-AppFrame 'light'
Invoke-AppElement 'Change theme'
Save-AppFrame 'dark'
