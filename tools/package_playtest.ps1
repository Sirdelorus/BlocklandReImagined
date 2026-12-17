[CmdletBinding()]
param(
    [string]$RepoRoot = (Split-Path -Parent $PSScriptRoot),
    [string]$ExecutablePath,
    [string]$DestinationRoot,
    [string]$Version,
    [string]$ExpectedExecutableSha256,
    [switch]$ValidateOnly,
    # Private previews need the verified playable folder before archive work.
    [switch]$SkipArchive,
    # Only for an explicitly named private preview: retain and verify the
    # previous imported inventory, without asserting current importer output.
    [switch]$PreviousImportsForPrivatePreview,
    [string]$VerifyPackage,
    # Also ship the Stress Lab mod packages (packages/stresslab), enabled in
    # content/packages.json.
    [switch]$StressLab,
    # Tools shipped beside bri-client.exe from the same build: the ones the
    # client runs, and the Add-On checker and runner modders use without Rust.
    [string[]]$CompanionExecutables = @('bri-import-addon.exe', 'bri-server.exe', 'bri-addon-check.exe', 'bri-addon-run.exe'),
    # Code signing, for when there is a certificate: the SHA-1 thumbprint of
    # a code-signing certificate in the current user's or machine's store.
    # Every shipped .exe is signed and timestamped, which stops Windows
    # SmartScreen's "Windows protected your PC" once the certificate has
    # reputation. Without it the package is unsigned (the README explains
    # "Run anyway").
    [string]$SignCertificateThumbprint,
    [string]$TimestampUrl = 'http://timestamp.digicert.com',
    # Packaging tests use a stand-in executable that cannot report a version.
    [switch]$SkipVersionCheck,
    # The Python that runs tools/release_credits.py.
    [string]$Python = 'python',
    # The DirectX Shader Compiler release tools/shader-compiler.json pins,
    # already downloaded. Default: <repo>/dist/shader-compiler/<its file>,
    # fetched from the pinned URL when missing.
    [string]$ShaderCompilerArchive
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($PreviousImportsForPrivatePreview -and (-not $SkipArchive -or $Version -notmatch '-preview[.\-]')) {
    throw 'Previous imported Add-Ons are permitted only for a named private preview with -SkipArchive.'
}

$RepoRoot = (Resolve-Path -LiteralPath $RepoRoot).Path
if ([string]::IsNullOrWhiteSpace($ExecutablePath)) { $ExecutablePath = Join-Path $RepoRoot 'target/release/bri-client.exe' }
if ([string]::IsNullOrWhiteSpace($DestinationRoot)) { $DestinationRoot = Join-Path $RepoRoot 'dist' }
$ExecutablePath = [IO.Path]::GetFullPath($ExecutablePath)
$DestinationRoot = [IO.Path]::GetFullPath($DestinationRoot)
# The restructured content model's base roles (2026-12-14): the reference maps
# are Add-On rows under addons/map_* rather than a map_bundle pack, item
# presentation and weapon debris merged into the weapons pack, and vehicles
# left the base list — maps, vehicles and items ship as Add-Ons now.
$script:PackFields = @('brick_catalog','geometry','effects','worlds','ui_pack','brick_materials','avatar','effects_runtime','audio','weather','foliage','weapons','events','tutorial')

function Get-PackageFiles([string]$Path) {
    $all = @(Get-ChildItem -LiteralPath $Path -Force -Recurse)
    foreach ($item in $all) {
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw "Package inputs may not contain symbolic links or junctions: $($item.FullName)" }
    }
    return @($all | Where-Object { -not $_.PSIsContainer })
}

# Copy a directory's contents into a destination, merging: a folder that
# already exists at the destination is filled in, not replaced by a copy of
# the source folder itself. The restructured content nests one pack inside
# another (the effects pack ships inside the effects-runtime pack), and
# Copy-Item -Recurse into an existing destination would put the second
# pack's files one level too deep (source/source/...).
function Copy-MergedDirectory([string]$Source, [string]$Destination) {
    [IO.Directory]::CreateDirectory($Destination) | Out-Null
    foreach ($child in Get-ChildItem -LiteralPath $Source -Force) {
        $target = Join-Path $Destination $child.Name
        if ($child.PSIsContainer) {
            Copy-MergedDirectory $child.FullName $target
        } else {
            Copy-Item -LiteralPath $child.FullName -Destination $target -Force
        }
    }
}

function Read-PackageList([string]$Path) {
    $info = Get-Item -LiteralPath $Path
    if (($info.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw "$Path must not be a symbolic link." }
    if ($info.Length -gt 1048576) { throw "$Path exceeds 1 MiB." }
    $list = Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json
    if ([int]$list.schema_version -ne 1) { throw "Unsupported package list schema version in $Path." }
    return $list
}

# The packages the client loads: content/packages.json when present,
# otherwise the base game's list (crates/package/base-packages.json).
function Get-EffectivePackages([string]$Root) {
    $override = Join-Path (Join-Path $Root 'content') 'packages.json'
    if (Test-Path -LiteralPath $override -PathType Leaf) {
        $list = Read-PackageList $override; $source = 'content/packages.json override'
    } else {
        $base = Join-Path $Root 'crates/package/base-packages.json'
        if (-not (Test-Path -LiteralPath $base -PathType Leaf)) { throw "Missing base package list: $base" }
        $list = Read-PackageList $base; $source = 'crates/package/base-packages.json'
    }
    $roles = @{}
    foreach ($package in @($list.packages)) {
        $name = [string]$package.dir
        if ([string]::IsNullOrWhiteSpace($name) -or $name.Contains('\') -or $name.Contains(':') -or
            @($name.Split('/') | Where-Object { $_ -in @('','.', '..') -or $_.EndsWith(' ') -or $_.EndsWith('.') }).Count -gt 0) {
            throw "Unsafe/empty package directory for '$($package.id)': $name"
        }
        $role = $package.PSObject.Properties['role']
        if ($null -ne $role) { $roles[[string]$role.Value] = $true }
    }
    foreach ($field in $script:PackFields) {
        if (-not $roles.ContainsKey($field)) { throw "The package list has no package for the '$field' role." }
    }
    return [pscustomobject]@{ list = $list; source = $source }
}

function Get-RelativePackagePath([string]$Root,[string]$File) {
    return $File.Substring($Root.Length).TrimStart([IO.Path]::DirectorySeparatorChar,[IO.Path]::AltDirectorySeparatorChar).Replace('\','/')
}

function Get-ManifestEntries([string]$Root) {
    $files = @(Get-PackageFiles $Root | Where-Object {
        $relative = Get-RelativePackagePath $Root $_.FullName
        -not $relative.StartsWith('logs/',[StringComparison]::Ordinal)
    })
    $paths = @($files | ForEach-Object { Get-RelativePackagePath $Root $_.FullName })
    [Array]::Sort($paths, [StringComparer]::Ordinal)
    $records = foreach ($relative in $paths) {
        $path = Join-Path $Root ($relative.Replace('/',[IO.Path]::DirectorySeparatorChar))
        $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        [ordered]@{ path = $relative; bytes = (Get-Item -LiteralPath $path).Length; sha256 = $hash }
    }
    return @($records)
}

# A release credits every original Add-On it carries: tools/release_credits.py
# reads packages/default-addons.json and the content's own addons/ folder,
# on Windows, Linux and Mac alike.
function Verify-ReleaseAddOns([string]$Root) {
    & $Python (Join-Path $PSScriptRoot 'release_credits.py') --content (Join-Path $Root 'content') --credits (Join-Path $Root 'CREDITS.md') --check
    if ($LASTEXITCODE -ne 0) { throw 'Add-On credits verification failed.' }
}

# The list entry and files of the Add-On in $Directory, carried to
# content/$Prefix/<id>. Keep the side in step with bri_package::library's
# side_for_package: server kinds only, client kinds (model, hud) only, else
# shared. Client code makes it shared (the host decides and joiners download
# it) unless its manifest marks it personal, which keeps it client.
function New-ModPackage([string]$Directory, [string]$Prefix) {
    $manifest = Get-Content -LiteralPath (Join-Path $Directory 'package.json') -Raw | ConvertFrom-Json
    $files = @(Get-PackageFiles $Directory)
    # Strict mode: a client-code-only Add-On has no provides at all.
    $provides = $manifest.PSObject.Properties['provides']
    $kinds = @($(if ($provides) { $provides.Value }) | Where-Object { $_ } | ForEach-Object { [string]$_.kind })
    # Client code follows the host (shared) unless it is personal.
    $code = $manifest.PSObject.Properties['client']
    $personal = $null -ne $code -and $null -ne $code.Value.PSObject.Properties['personal'] -and $code.Value.personal -eq $true
    $side = if ($kinds.Count -gt 0 -and @($kinds | Where-Object { $_ -notin @('behaviour','script','world','entity','mode','archetype') }).Count -eq 0) { 'server' }
        elseif (@($kinds | Where-Object { $_ -notin @('model','hud') }).Count -eq 0 -and ($personal -or ($null -eq $code -and $kinds.Count -gt 0))) { 'client' }
        else { 'shared' }
    return [pscustomobject]@{ id = [string]$manifest.id; version = [string]$manifest.version; side = $side; path = $Directory; dir = "$Prefix/$($manifest.id)"; files = $files.Count }
}

# The DirectX Shader Compiler the game ships beside bri-client.exe
# (tools/shader-compiler.json). With dxcompiler.dll there, wgpu compiles the
# world's shaders with DXC instead of the system's FXC: 3 s instead of about
# 20 s on an RTX 4070 SUPER, and minutes on a busy CPU. Without it the game
# still runs on FXC. dxcompiler.dll and dxil.dll ship with their licences
# (LLVM, MIT and Microsoft's, in tools/shader-compiler.json).
function Get-ShaderCompilerPin {
    $path = Join-Path $RepoRoot 'tools/shader-compiler.json'
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing shader compiler pin: $path" }
    $pin = Get-Content -LiteralPath $path -Raw | ConvertFrom-Json
    if ([int]$pin.schema_version -ne 1 -or [string]$pin.sha256 -notmatch '^[0-9a-f]{64}$' -or @($pin.ships).Count -eq 0) { throw "Invalid shader compiler pin: $path" }
    foreach ($file in @($pin.ships)) {
        $to = [string]$file.to
        if ([string]$file.sha256 -notmatch '^[0-9a-f]{64}$' -or [string]::IsNullOrWhiteSpace($to) -or $to.Contains('\') -or $to.Contains(':') -or
            @($to.Split('/') | Where-Object { $_ -in @('','.','..') }).Count -gt 0) { throw "Invalid shader compiler file in the pin: $to" }
    }
    return $pin
}
function Get-ShaderCompilerArchive($Pin) {
    $archive = $ShaderCompilerArchive
    if ([string]::IsNullOrWhiteSpace($archive)) {
        $name = [IO.Path]::GetFileName(([Uri][string]$Pin.url).AbsolutePath)
        $archive = Join-Path (Join-Path $RepoRoot 'dist/shader-compiler') $name
        if (-not (Test-Path -LiteralPath $archive -PathType Leaf)) {
            [IO.Directory]::CreateDirectory((Split-Path -Parent $archive)) | Out-Null
            Write-Host "Downloading $($Pin.name) $($Pin.version) from $($Pin.url)"
            $partial = "$archive.part"
            Invoke-WebRequest -Uri ([string]$Pin.url) -OutFile $partial -UseBasicParsing
            Move-Item -LiteralPath $partial -Destination $archive -Force
        }
    }
    if (-not (Test-Path -LiteralPath $archive -PathType Leaf)) { throw "Shader compiler archive is missing: $archive" }
    $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -cne [string]$Pin.sha256) { throw "Shader compiler archive $archive has sha256 $hash, not the pinned $($Pin.sha256)." }
    return $archive
}
# Copy the pinned files out of the verified archive into the release.
function Add-ShaderCompiler([string]$Release) {
    $pin = Get-ShaderCompilerPin
    $archive = Get-ShaderCompilerArchive $pin
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        foreach ($file in @($pin.ships)) {
            $entry = $zip.GetEntry([string]$file.from)
            if ($null -eq $entry) { throw "The shader compiler archive has no $($file.from)." }
            $destination = Join-Path $Release (([string]$file.to).Replace('/',[IO.Path]::DirectorySeparatorChar))
            [IO.Directory]::CreateDirectory((Split-Path -Parent $destination)) | Out-Null
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $destination, $true)
            $hash = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($hash -cne [string]$file.sha256) { throw "$($file.from) in the shader compiler archive has sha256 $hash, not the pinned $($file.sha256)." }
        }
    } finally { $zip.Dispose() }
    Write-Host "Added $($pin.name) $($pin.version) beside bri-client.exe."
}
# A release carries the pinned shader compiler files, unchanged.
function Verify-ShaderCompiler([string]$Root) {
    $pin = Get-ShaderCompilerPin
    foreach ($file in @($pin.ships)) {
        $path = Join-Path $Root (([string]$file.to).Replace('/',[IO.Path]::DirectorySeparatorChar))
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "The release lacks $($file.to) of $($pin.name) $($pin.version)." }
        $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($hash -cne [string]$file.sha256) { throw "The release's $($file.to) is not the pinned $($pin.name) $($pin.version) file." }
    }
}

function Verify-PlaytestPackage([string]$Path) {
    $root = (Resolve-Path -LiteralPath $Path).Path
    $manifestPath = Join-Path $root 'MANIFEST.json'
    if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) { throw "Missing package manifest: $manifestPath" }
    $manifestInfo = Get-Item -LiteralPath $manifestPath
    if ($manifestInfo.Length -gt 16MB) { throw 'Package manifest exceeds 16 MiB.' }
    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    if ([int]$manifest.schema_version -ne 1 -or @($manifest.files).Count -eq 0) { throw 'Invalid package manifest.' }
    $priorMarker = $manifest.PSObject.Properties['previous_imports_for_private_preview']
    $hasPriorImports = $null -ne $priorMarker -and $priorMarker.Value -ceq $true
    if ($PreviousImportsForPrivatePreview) {
        if (-not $hasPriorImports -or [string]$manifest.version -cne $Version) {
            throw 'Private preview verification requires a matching preview version and prior-imports manifest marker.'
        }
    } elseif ($hasPriorImports) {
        throw 'A private preview with prior imported Add-Ons is not a release-verified package.'
    }
    $listed = @{}
    $last = $null
    foreach ($entry in $manifest.files) {
        $relative = [string]$entry.path
        if ([string]::IsNullOrWhiteSpace($relative) -or $relative.Contains('\') -or $relative.Contains(':') -or
            @($relative.Split('/') | Where-Object { $_ -in @('','.', '..') }).Count -gt 0) { throw "Unsafe manifest path: $relative" }
        if ($null -ne $last -and [StringComparer]::Ordinal.Compare($last,$relative) -ge 0) { throw 'Manifest file entries are not uniquely sorted ordinally.' }
        $last = $relative
        $file = Join-Path $root ($relative.Replace('/',[IO.Path]::DirectorySeparatorChar))
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing package file: $relative" }
        $info = Get-Item -LiteralPath $file
        if (($info.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or $info.Length -ne [long]$entry.bytes) { throw "Package size/link mismatch: $relative" }
        $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($hash -cne [string]$entry.sha256) { throw "Package checksum mismatch: $relative" }
        $listed[$relative] = $true
    }
    $actual = @(Get-PackageFiles $root | Where-Object { $_.FullName -ne $manifestPath } | ForEach-Object { Get-RelativePackagePath $root $_.FullName } | Where-Object {
        -not $_.StartsWith('logs/',[StringComparison]::Ordinal)
    })
    if ($actual.Count -ne $listed.Count) { throw "Package contains unlisted or missing files (listed $($listed.Count), found $($actual.Count))." }
    foreach ($relative in $actual) { if (-not $listed.ContainsKey($relative)) { throw "Unlisted package file: $relative" } }
    Write-Host "Verified $($listed.Count) files for package version $($manifest.version)."
    Verify-ShaderCompiler $root
    Verify-ReleaseAddOns $root
    & $Python (Join-Path $PSScriptRoot 'content_packs.py') --verify-ui (Join-Path $root 'content') --repo $RepoRoot
    if ($LASTEXITCODE -ne 0) { throw 'Packaged menu image verification failed.' }
}

# Zip the release folder under its own name. Entries use forward slashes
# (ZipFile.CreateFromDirectory on Windows PowerShell writes backslashes).
function New-ReleaseZip([string]$Folder,[string]$Zip) {
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $top = Split-Path -Leaf $Folder
    $paths = @(Get-PackageFiles $Folder | ForEach-Object { Get-RelativePackagePath $Folder $_.FullName })
    [Array]::Sort($paths, [StringComparer]::Ordinal)
    $archive = [IO.Compression.ZipFile]::Open($Zip, [IO.Compression.ZipArchiveMode]::Create)
    try {
        $archive.CreateEntry("$top/") | Out-Null
        foreach ($relative in $paths) {
            $file = Join-Path $Folder ($relative.Replace('/',[IO.Path]::DirectorySeparatorChar))
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file, "$top/$relative", [IO.Compression.CompressionLevel]::Optimal) | Out-Null
        }
    } finally { $archive.Dispose() }
}

if (-not [string]::IsNullOrWhiteSpace($VerifyPackage)) {
    Verify-PlaytestPackage $VerifyPackage
    return
}

if (-not (Test-Path -LiteralPath $ExecutablePath -PathType Leaf)) { throw "Release executable is missing; root must build it first: $ExecutablePath" }
$exeInfo = Get-Item -LiteralPath $ExecutablePath
if (($exeInfo.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or $exeInfo.Length -lt 1) { throw 'Release executable is empty or linked.' }
$executableSha256 = (Get-FileHash -LiteralPath $ExecutablePath -Algorithm SHA256).Hash.ToLowerInvariant()
$companions = @(foreach ($name in $CompanionExecutables) {
    if ($name -notmatch '^[A-Za-z0-9._-]+\.exe$') { throw "Companion executable must be a bare .exe name: $name" }
    $path = Join-Path (Split-Path -Parent $ExecutablePath) $name
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Companion executable is missing; build it with the client: $path" }
    $info = Get-Item -LiteralPath $path
    if (($info.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or $info.Length -lt 1) { throw "Companion executable is empty or linked: $path" }
    [pscustomobject]@{ name = $name; path = $path; bytes = $info.Length }
})
function Find-SignTool {
    $onPath = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($null -ne $onPath) { return $onPath.Source }
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $found = @(Get-ChildItem -LiteralPath $kits -Recurse -Filter signtool.exe -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match '\\x64\\' } | Sort-Object FullName -Descending)
    if ($found.Count -eq 0) { throw 'signtool.exe was not found; install the Windows SDK (Signing Tools) or put signtool on PATH.' }
    return $found[0].FullName
}

function Invoke-CodeSigning([string]$Folder) {
    $signtool = Find-SignTool
    foreach ($exe in @(Get-ChildItem -LiteralPath $Folder -Filter *.exe -File)) {
        & $signtool sign /sha1 $SignCertificateThumbprint /fd SHA256 /tr $TimestampUrl /td SHA256 $exe.FullName
        if ($LASTEXITCODE -ne 0) { throw "Signing failed for $($exe.Name)." }
        & $signtool verify /pa $exe.FullName
        if ($LASTEXITCODE -ne 0) { throw "Signature did not verify for $($exe.Name)." }
    }
}

# The version the build carries (bri-client --version: "<name> (<hash>)").
# It must be the package's version, or the main menu, logs and update check
# would name another build. Build releases with $env:BRI_VERSION set.
function Get-BuildVersion([string]$Executable) {
    $out = [IO.Path]::GetTempFileName()
    try {
        $process = Start-Process -FilePath $Executable -ArgumentList '--version' -NoNewWindow -Wait -PassThru -RedirectStandardOutput $out
        if ($process.ExitCode -ne 0) { throw "$Executable --version failed." }
        return ((Get-Content -LiteralPath $out -Raw) -split '\s+')[0]
    } finally {
        Remove-Item -LiteralPath $out -ErrorAction SilentlyContinue
    }
}

$effective = Get-EffectivePackages $RepoRoot
$sourceContent = [IO.Path]::GetFullPath((Join-Path $RepoRoot 'content'))
$selected = @()
$contentBytes = 0L
$contentFiles = 0
foreach ($package in @($effective.list.packages)) {
    $field = [string]$package.id
    $name = [string]$package.dir
    if ($name.StartsWith('addons/', [StringComparison]::Ordinal)) {
        # Add-On folders travel whole below, listed or not, not entry by entry.
        continue
    }
    $directory = Join-Path $sourceContent $name
    if (-not (Test-Path -LiteralPath $directory -PathType Container)) { throw "Selected $field package is missing: $directory" }
    $directoryInfo = Get-Item -LiteralPath $directory
    if (($directoryInfo.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw "Selected package may not be a link: $directory" }
    $resolvedDirectory = (Resolve-Path -LiteralPath $directory).Path
    $contentPrefix = $sourceContent.TrimEnd([IO.Path]::DirectorySeparatorChar,[IO.Path]::AltDirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
    if (-not $resolvedDirectory.StartsWith($contentPrefix,[StringComparison]::OrdinalIgnoreCase)) { throw "Selected package escapes content root: $name" }
    $files = @(Get-PackageFiles $directory)
    if ($files.Count -eq 0) { throw "Selected $field package is empty: $directory" }
    $bytes = ($files | Measure-Object -Property Length -Sum).Sum
    $contentBytes += [long]$bytes; $contentFiles += $files.Count
    $selected += [pscustomobject]@{ field = $field; name = $name; path = $directory; files = $files.Count; bytes = [long]$bytes }
}

# Every Add-On folder the content carries travels whole (addons/<id>, listed
# in the content's packages.json or not: the game discovers the unlisted ones
# for a player to turn on), on or off as the content's own lists say. The
# Stress Lab ones join them with -StressLab, from packages/stresslab.
$addonsRoot = Join-Path $sourceContent 'addons'
$addonFolders = @(Get-ChildItem -LiteralPath $addonsRoot -Directory -ErrorAction SilentlyContinue | Sort-Object Name)
foreach ($folder in $addonFolders) {
    if (($folder.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw "Add-On folder may not be a link: $($folder.FullName)" }
}
$modPackages = @()
if ($StressLab) {
    # Not $stressLab: PowerShell names are case-insensitive, and that one is the -StressLab switch.
    $stressLabRoot = Join-Path $RepoRoot 'packages/stresslab'
    $found = @(Get-ChildItem -LiteralPath $stressLabRoot -Directory -ErrorAction SilentlyContinue | Sort-Object Name | Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'package.json') -PathType Leaf })
    if ($found.Count -eq 0) { throw "No Add-Ons found in $stressLabRoot" }
    foreach ($dir in $found) { $modPackages += New-ModPackage $dir.FullName 'stresslab' }
}
# The content's own list travels as it is — its Add-On entries name the
# folders above — with the Stress Lab ones appended when asked for.
$packages = @($effective.list.packages)
foreach ($mod in $modPackages) {
    if (@($packages | Where-Object { $_.id -eq $mod.id -or $_.dir -eq $mod.dir }).Count -gt 0) {
        throw "The package list already carries $($mod.id); it cannot ship twice."
    }
    $packages += [pscustomobject][ordered]@{ id = $mod.id; version = $mod.version; side = $mod.side; dir = $mod.dir }
}

$docInputs = @(
    @{ source = (Join-Path $RepoRoot 'vendor/winit/LICENSE'); destination = 'WINIT-LICENSE.txt' },
    @{ source = (Join-Path $RepoRoot 'vendor/winit/BRI-PATCH.md'); destination = 'WINIT-PATCH.md' },
    @{ source = (Join-Path $RepoRoot 'docs/PLAYTEST.md'); destination = 'PLAYTEST.md' },
    @{ source = (Join-Path $RepoRoot 'docs/KNOWN-ISSUES.md'); destination = 'KNOWN-ISSUES.md' },
    @{ source = (Join-Path $RepoRoot 'docs/TESTER-GUIDE.md'); destination = 'TESTER-GUIDE.md' },
    @{ source = (Join-Path $RepoRoot 'docs/FEATURES.md'); destination = 'FEATURES.md' },
    @{ source = (Join-Path $RepoRoot 'docs/DEDICATED-SERVER.md'); destination = 'DEDICATED-SERVER.md' },
    @{ source = (Join-Path $PSScriptRoot 'Launch-Playtest.ps1'); destination = 'Launch-Playtest.ps1' },
    @{ source = (Join-Path $PSScriptRoot 'Launch-Playtest.cmd'); destination = 'Launch.cmd' }
)
$docInputs += @{ source = (Join-Path $RepoRoot 'docs/rule-workshop/PLAYTEST.md'); destination = 'RULE-WORKSHOP-PLAYTEST.md' }
if ($StressLab) { $docInputs += @{ source = (Join-Path $RepoRoot 'docs/stress-lab/PLAYTEST-STRESS-LAB.md'); destination = 'PLAYTEST-STRESS-LAB.md' } }
foreach ($input in $docInputs) { if (-not (Test-Path -LiteralPath $input.source -PathType Leaf)) { throw "Required package file is missing: $($input.source)" } }
if ($ValidateOnly) {
    $configSource = $effective.source
    [pscustomobject]@{ selected_packages = $selected; addon_folders = $addonFolders.Count; content_files = $contentFiles; content_bytes = $contentBytes;
        executable_bytes = $exeInfo.Length; estimated_package_bytes = [long]$contentBytes + [long]$exeInfo.Length;
        executable_sha256 = $executableSha256; package_count = $selected.Count; content_config_source = $configSource; mod_packages = $modPackages; companion_executables = $companions } | ConvertTo-Json -Depth 6
    return
}
if ([string]::IsNullOrWhiteSpace($Version) -or $Version -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$') { throw 'Supply -Version using 1–64 letters, digits, dot, underscore or dash.' }
if ([string]::IsNullOrWhiteSpace($ExpectedExecutableSha256) -or $ExpectedExecutableSha256 -notmatch '^[0-9A-Fa-f]{64}$') { throw 'Supply the SHA-256 reported for the root-provided release executable using -ExpectedExecutableSha256.' }
if ($executableSha256 -cne $ExpectedExecutableSha256.ToLowerInvariant()) { throw "Release executable hash differs from root's expected build: $executableSha256" }
$buildVersion = if ($SkipVersionCheck) { $Version } else { Get-BuildVersion $ExecutablePath }
if ($buildVersion -cne $Version) { throw "The executable reports version '$buildVersion', not '$Version'. Rebuild with `$env:BRI_VERSION = '$Version' before cargo build --release." }
if (-not [string]::IsNullOrWhiteSpace($SignCertificateThumbprint) -and $SignCertificateThumbprint -notmatch '^[0-9A-Fa-f]{40}$') { throw 'Supply -SignCertificateThumbprint as the 40-hex-digit SHA-1 thumbprint.' }
[IO.Directory]::CreateDirectory($DestinationRoot) | Out-Null
$releasePath = Join-Path $DestinationRoot "BlocklandReImagined-$Version-windows"
# The download keeps one name across versions, so releases/latest/download/
# BlocklandReImagined-windows.zip always fetches the newest; the folder inside
# carries the version.
$zipPath = Join-Path $DestinationRoot 'BlocklandReImagined-windows.zip'
$occupied = @($releasePath)
if (-not $SkipArchive) { $occupied += $zipPath }
foreach ($existing in $occupied) {
    if (Test-Path -LiteralPath $existing) { throw "Refusing to overwrite an existing playtest release: $existing" }
}
[IO.Directory]::CreateDirectory($releasePath) | Out-Null
try {
    Copy-Item -LiteralPath $ExecutablePath -Destination (Join-Path $releasePath 'bri-client.exe')
    foreach ($companion in $companions) { Copy-Item -LiteralPath $companion.path -Destination (Join-Path $releasePath $companion.name) }
    Add-ShaderCompiler $releasePath
    if (-not [string]::IsNullOrWhiteSpace($SignCertificateThumbprint)) { Invoke-CodeSigning $releasePath }
    foreach ($packageInput in $docInputs) { Copy-Item -LiteralPath $packageInput.source -Destination (Join-Path $releasePath $packageInput.destination) }
    & python (Join-Path $PSScriptRoot 'package_guides.py') $releasePath $Version
    if ($LASTEXITCODE -ne 0) { throw 'Could not package the Rule Workshop guides.' }
    $packagedContent = Join-Path $releasePath 'content'
    [IO.Directory]::CreateDirectory($packagedContent) | Out-Null
    foreach ($package in $selected) {
        Copy-MergedDirectory $package.path (Join-Path $packagedContent $package.name)
    }
    # Every Add-On folder the content carries, then the Stress Lab ones.
    foreach ($folder in $addonFolders) {
        Copy-MergedDirectory $folder.FullName (Join-Path $packagedContent "addons/$($folder.Name)")
    }
    foreach ($mod in $modPackages) {
        Copy-MergedDirectory $mod.path (Join-Path $packagedContent $mod.dir)
    }
    # The content's own list travels as it is, with the Stress Lab entries
    # appended above, and its disabled list, so the on/off state survives.
    $list = [ordered]@{ schema_version = $effective.list.schema_version; packages = @($packages) }
    $configJson = ConvertTo-Json -InputObject $list -Depth 5
    [IO.File]::WriteAllText((Join-Path $packagedContent 'packages.json'), $configJson + "`n", [Text.UTF8Encoding]::new($false))
    $disabledSource = Join-Path $sourceContent 'packages-disabled.json'
    if (Test-Path -LiteralPath $disabledSource -PathType Leaf) { Copy-Item -LiteralPath $disabledSource -Destination (Join-Path $packagedContent 'packages-disabled.json') }
    # The credits name every Add-On the content carries; with no Add-Ons the
    # release carries no CREDITS.md at all.
    & $Python (Join-Path $PSScriptRoot 'release_credits.py') --content $packagedContent --out (Join-Path $releasePath 'CREDITS.md') --repo $RepoRoot
    if ($LASTEXITCODE -ne 0) { throw 'Could not write the release credits.' }
    & $Python (Join-Path $PSScriptRoot 'content_packs.py') --verify-ui $packagedContent --repo $RepoRoot
    if ($LASTEXITCODE -ne 0) { throw 'Packaged menu image verification failed.' }
    $entries = Get-ManifestEntries $releasePath
    $manifest = [ordered]@{ schema_version = 1; version = $Version; executable = 'bri-client.exe'; content_config = 'content/packages.json'; files = $entries }
    if ($PreviousImportsForPrivatePreview) {
        $manifest['previous_imports_for_private_preview'] = $true
        Write-Warning 'Private preview reuses verified prior imported Add-Ons; current importer generation has not been established.'
    }
    $manifestJson = ConvertTo-Json -InputObject $manifest -Depth 10
    [IO.File]::WriteAllText((Join-Path $releasePath 'MANIFEST.json'), $manifestJson + "`n", [Text.UTF8Encoding]::new($false))
    Write-Host "Created $releasePath"
    Write-Host "Copied $contentFiles native content files ($contentBytes bytes), $($addonFolders.Count) Add-On folders, release executable $($exeInfo.Length) bytes."
    Write-Host 'The manifest lists every package file except itself; verify with -VerifyPackage.'
    # The folder as one zip: what players download.
    if (-not $SkipArchive) {
        New-ReleaseZip $releasePath $zipPath
        Write-Host "Created $zipPath ($((Get-Item -LiteralPath $zipPath).Length) bytes)"
    }
} catch {
    if (-not $SkipArchive -and (Test-Path -LiteralPath $zipPath -PathType Leaf)) { Remove-Item -LiteralPath $zipPath -Force -ErrorAction SilentlyContinue }
    $safeRoot = [IO.Path]::GetFullPath($DestinationRoot).TrimEnd([IO.Path]::DirectorySeparatorChar,[IO.Path]::AltDirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
    $safeTarget = [IO.Path]::GetFullPath($releasePath)
    if ($safeTarget.StartsWith($safeRoot,[StringComparison]::OrdinalIgnoreCase) -and (Test-Path -LiteralPath $safeTarget -PathType Container)) {
        $targetInfo = Get-Item -LiteralPath $safeTarget
        if (($targetInfo.Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0) { Remove-Item -LiteralPath $safeTarget -Recurse -Force -ErrorAction SilentlyContinue }
    }
    throw
}
