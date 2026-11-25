param(
    [string]$Executable,
    [switch]$Remove
)

$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'Windows is required.'
}

$owner = 'com.fileworks.desktop'

$keys = @(
    'Software\Classes\*\shell\FileWorks.Open',
    'Software\Classes\Directory\shell\FileWorks.Open'
)

$registry = [Microsoft.Win32.Registry]::CurrentUser

if (-not $Remove) {
    if ([string]::IsNullOrWhiteSpace($Executable)) {
        throw 'Specify the FileWorks executable.'
    }

    $file = Get-Item -LiteralPath $Executable

    if ($file.PSIsContainer -or $file.Extension -ne '.exe') {
        throw 'A valid executable is required.'
    }

    $exe = $file.FullName
    $command = '"{0}" --open "%1"' -f $exe
    $icon = '"{0}",0' -f $exe
}

# Check ownership before modifying any keys.
foreach ($name in $keys) {
    $key = $registry.OpenSubKey($name)

    if ($null -ne $key) {
        try {
            if ($key.GetValue('FileWorksOwner') -ne $owner) {
                throw "Existing registry key is not owned by FileWorks: $name"
            }
        }
        finally {
            $key.Dispose()
        }
    }
}

foreach ($name in $keys) {
    if ($Remove) {
        $registry.DeleteSubKeyTree($name, $false)
        continue
    }

    $key = $registry.CreateSubKey($name)

    try {
        $key.SetValue('FileWorksOwner', $owner)
        $key.SetValue('', 'Open in FileWorks')
        $key.SetValue('Icon', $icon)
        $key.SetValue('MultiSelectModel', 'Single')

        $commandKey = $key.CreateSubKey('command')

        try {
            $commandKey.SetValue('', $command)
        }
        finally {
            $commandKey.Dispose()
        }
    }
    finally {
        $key.Dispose()
    }
}

if ($Remove) {
    Write-Host 'FileWorks Explorer integration removed.'
}
else {
    Write-Host 'FileWorks Explorer integration installed.'
}
