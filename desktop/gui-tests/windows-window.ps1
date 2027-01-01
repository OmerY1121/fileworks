param([int]$AppProcess, [string]$Version, [string]$Scenario)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true') {
    throw 'Only for disposable Windows runners'
}
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$process = Get-Process -Id $AppProcess
$process.Refresh()
Write-Host "Window: $($process.MainWindowTitle), ready: $($process.Responding)"
Write-Host "WebView2 child count:" @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $AppProcess AND Name = 'msedgewebview2.exe'").Count
if ($process.MainWindowHandle -eq 0) { throw 'No native window' }
$root = [Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
function Find-Control([string]$Pattern) {
    for ($i = 0; $i -lt 25; $i++) {
        $elements = $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
        foreach ($element in $elements) {
            if ($element.Current.Name -match $Pattern -or $element.Current.AutomationId -match $Pattern) {
                return $element
            }
        }
        Start-Sleep -Milliseconds 400
    }
    $elements | Select-Object -First 16 | ForEach-Object { Write-Host $_.Current.AutomationId $_.Current.Name.Substring(0, [Math]::Min(60, $_.Current.Name.Length)) }
    throw "Control unavailable: $Pattern"
}
function Toggle-Setting($Control) {
    $toggle = $Control.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
    $toggle.Toggle()
    Start-Sleep -Milliseconds 350
}
function Invoke-Button($Control) {
    $Control.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    Start-Sleep -Milliseconds 500
}
$binary = [Diagnostics.FileVersionInfo]::GetVersionInfo($process.Path)
if ("$($binary.FileMajorPart).$($binary.FileMinorPart).$($binary.FileBuildPart)" -ne $Version) { throw 'Wrong installed version' }
if ($Scenario -eq 'previous') {
    $null = Find-Control 'terms-agreement|accept the terms|beta koşullarını'
    Write-Host 'Previous installer opened the terms dialog'
    exit 0
}
if ($Scenario -eq 'clean') {
    $startup = Find-Control 'welcome-update-auto|Check GitHub for updates at startup|Açılışta GitHub'
    if ($startup.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -ne 'On') { throw 'Unexpected startup default' }
    Toggle-Setting $startup
    Toggle-Setting (Find-Control 'terms-agreement|accept the terms|koşullarını okudum')
    Toggle-Setting (Find-Control 'privacy-read|I have read the privacy|gizlilik bildirimini okudum')
    Invoke-Button (Find-Control '^Accept and continue$|^Kabul et ve devam et$')
    Invoke-Button (Find-Control '^Skip$|^Atla$')
}
$null = Find-Control '^Core connected$|^Çekirdek bağlı$'
if ($Scenario -eq 'clean' -and $env:FILEONAUT_CAPTURE -eq '1') {
    try {
        & (Join-Path $PSScriptRoot 'windows-screenshots.ps1') -Window $root -Handle $process.MainWindowHandle
    } catch {
        Write-Warning "Window capture unavailable: $($_.Exception.Message)"
    }
}
Invoke-Button (Find-Control '^Settings$|^Ayarlar$')
$check = Find-Control '^update-auto$|Check GitHub for updates at startup|Açılışta GitHub'
if ($check.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -ne 'Off') { throw 'Update preference not retained' }
$null = Find-Control '^update-check$|^Check for updates$|^Güncellemeleri denetle$'
Write-Host "Windows UI Automation passed for $Scenario and $Version"
