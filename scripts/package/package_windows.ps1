# =============================================================================
# package_windows.ps1 — paquet portable Windows (moteur + launcher)
# =============================================================================
# Usage :
#   powershell -ExecutionPolicy Bypass -File scripts/package/package_windows.ps1
#   ... -Version 0.1.0 -Out dist -SkipBuild -NoMojangAssets
#   ... -WithMojangAssets   # développement local uniquement, jamais publier
#
# Le paquet contient minecraft_rs.exe, launcher.exe, launcher-ui.exe, assets/
# (vide par défaut), minecraft_data_json/ (données utiles seulement), run.bat,
# README.txt et README.md.
# Les assets Mojang sont EXCLUS par défaut (`-NoMojangAssets`, conservé pour
# compatibilité) : ils ne sont pas redistribuables. Le moteur les extrait de
# l'installation Minecraft de l'utilisateur au lancement. `-WithMojangAssets`
# est l'opt-in explicite réservé au développement local.
# Aucune dépendance à `zip` : l'archive est créée par Compress-Archive.
# =============================================================================
param(
    [string]$Version = "",
    [string]$Out = "dist",
    [switch]$SkipBuild,
    [switch]$NoMojangAssets,
    [switch]$WithMojangAssets
)
$ErrorActionPreference = "Stop"
$ExcludeMojangAssets = ((-not $WithMojangAssets) -or $NoMojangAssets)

$Root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
Set-Location $Root

function Get-CargoVersion {
    $line = Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1
    if (-not $line) { throw "version introuvable dans Cargo.toml" }
    return $line.Matches[0].Groups[1].Value
}

function Copy-AssetsWithoutSounds {
    param([string]$Source, [string]$Destination)
    $sounds = Join-Path $Source "minecraft\sounds"
    $robocopy = Get-Command robocopy -ErrorAction SilentlyContinue
    if ($robocopy) {
        $robocopyArgs = @($Source, $Destination, "/E", "/NFL", "/NDL", "/NJH", "/NJS", "/NP")
        if (Test-Path $sounds) { $robocopyArgs += @("/XD", $sounds) }
        & robocopy @robocopyArgs | Out-Null
        # 0..7 = succès (1 = fichiers copiés, etc.) ; >= 8 = erreur.
        if ($LASTEXITCODE -ge 8) { throw "robocopy a échoué (code $LASTEXITCODE)" }
    } else {
        Copy-Item -LiteralPath $Source -Destination $Destination -Recurse -Force
        $copiedSounds = Join-Path $Destination "minecraft\sounds"
        if (Test-Path $copiedSounds) { Remove-Item $copiedSounds -Recurse -Force }
    }
}

if ([string]::IsNullOrWhiteSpace($Version)) {
    $Version = Get-CargoVersion
}
$Version = $Version.Trim().TrimStart([char[]]@('v'))
if ($Version -notmatch '^\d+\.\d+(\.\d+)?([-+][0-9A-Za-z][0-9A-Za-z.+-]*)?$') {
    throw "version invalide : « $Version » (attendu : 1.2.3, 1.2.3-rc.1...)"
}

$osArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
if ($osArch -eq "Arm64") {
    $Arch = "aarch64"
} elseif ($osArch -eq "X86") {
    $Arch = "x86"
} else {
    $Arch = "x86_64"
}

if (-not $SkipBuild) {
    Write-Host "==> Compilation du moteur (release)..."
    cargo build --release --bin minecraft_rs
    if ($LASTEXITCODE -ne 0) { throw "cargo build moteur a échoué" }
    Write-Host "==> Compilation du launcher (release)..."
    Push-Location launcher
    try {
        cargo build --release --bin launcher --bin launcher-ui
        if ($LASTEXITCODE -ne 0) { throw "cargo build launcher a échoué" }
    } finally {
        Pop-Location
    }
}

foreach ($f in @(
    "target/release/minecraft_rs.exe",
    "launcher/target/release/launcher.exe",
    "launcher/target/release/launcher-ui.exe"
)) {
    if (-not (Test-Path $f)) { throw "binaire absent : $f" }
}

if (-not (Test-Path "minecraft_data_json/data/pc/1.20/blocks.json")) {
    throw "données Prismarine absentes : clonez PrismarineJS/minecraft-data dans minecraft_data_json/"
}

$Stage = Join-Path ([System.IO.Path]::GetTempPath()) ("mcrs-win-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $Stage | Out-Null
try {
    Copy-Item "target/release/minecraft_rs.exe" $Stage -Force
    Copy-Item "launcher/target/release/launcher.exe" $Stage -Force
    Copy-Item "launcher/target/release/launcher-ui.exe" $Stage -Force

    if ($ExcludeMojangAssets) {
        Write-Host "==> Assets Mojang exclus (defaut / -NoMojangAssets) : dossier assets/ vide..."
        New-Item -ItemType Directory -Force -Path (Join-Path $Stage "assets") | Out-Null
        $leftover = @(Get-ChildItem -LiteralPath (Join-Path $Stage "assets") -Force)
        if ($leftover.Count -ne 0) { throw "dossier assets/ non vide apres exclusion" }
    } else {
        $assetsSource = Join-Path $Root "assets"
        if (-not (Test-Path -LiteralPath $assetsSource)) {
            throw "assets/ absent : -WithMojangAssets exige des assets locaux (ou utilisez le defaut sans assets)"
        }
        Write-Host "==> Copie des assets (sans assets/minecraft/sounds)..."
        Copy-AssetsWithoutSounds -Source $assetsSource `
            -Destination (Join-Path $Stage "assets")
    }

    Write-Host "==> Copie des données Prismarine utiles..."
    $dataSource = Join-Path $Root "minecraft_data_json"
    foreach ($rel in @("data/pc/1.20", "vanilla", "worldgen", "loot_tables", "advancements")) {
        $src = Join-Path $dataSource $rel
        if (-not (Test-Path $src)) {
            Write-Warning "données absentes (ignorées) : minecraft_data_json/$rel"
            continue
        }
        $dst = Join-Path $Stage ("minecraft_data_json/" + $rel)
        New-Item -ItemType Directory -Force -Path (Split-Path $dst -Parent) | Out-Null
        Copy-Item -LiteralPath $src -Destination $dst -Recurse -Force
    }
    if (-not (Test-Path (Join-Path $Stage "minecraft_data_json/data/pc/1.20/blocks.json"))) {
        throw "données Prismarine absentes après copie"
    }

    Copy-Item "README.md" $Stage -Force
    # Icône multi-tailles (16..256) + raccourci Windows pointant dessus.
    Copy-Item "packaging/minecraft-rust.ico" (Join-Path $Stage "minecraft-rust.ico") -Force
    try {
        $ws = New-Object -ComObject WScript.Shell
        $lnk = $ws.CreateShortcut((Join-Path $Stage "Minecraft Rust.lnk"))
        $lnk.TargetPath = (Join-Path $Stage "launcher-ui.exe")
        $lnk.WorkingDirectory = $Stage
        $lnk.IconLocation = (Join-Path $Stage "minecraft-rust.ico") + ",0"
        $lnk.Description = "Minecraft Rust (MCRS) $Version"
        $lnk.Save()
    } catch {
        Write-Warning "raccourci avec icone non cree : $_"
    }

    @"
@echo off
setlocal
cd /d "%~dp0"
if exist minecraft_rs.exe goto engine
if exist launcher-ui.exe goto ui
echo aucun binaire executable dans ce dossier 1>&2
exit /b 1
:engine
minecraft_rs.exe %*
exit /b %errorlevel%
:ui
launcher-ui.exe %*
exit /b %errorlevel%
"@ | Set-Content -Encoding ASCII (Join-Path $Stage "run.bat")

    $assetsLine = if ($ExcludeMojangAssets) {
        "  assets\            dossier vide : assets Mojang non redistribues"
    } else {
        "  assets\            ressources (textures, modeles, langues)"
    }
    @"
MCRS - paquet portable $Version (windows-$Arch)
==========================================================================
Contenu :
  minecraft_rs.exe   moteur Rust (jeu autonome)
  launcher.exe       launcher en ligne de commande
  launcher-ui.exe    interface graphique
  run.bat            lance le moteur
  Minecraft Rust.lnk raccourci vers l'interface du launcher (icone MCRS)
  minecraft-rust.ico icone du projet (16 a 256 px)
$assetsLine
  minecraft_data_json\  donnees de jeu (blocs, recettes, butin, worldgen)

Lancement :
  run.bat            moteur
  launcher-ui.exe    interface graphique
  launcher.exe run   lance Minecraft 1.20.1 via le launcher

Prerequis : pilote Vulkan/OpenGL a jour. Les dossiers assets\ et
minecraft_data_json\ doivent rester a cote de l'executable. Les sons et, si
le paquet est publie sans assets Mojang, toutes les textures/modeles sont
extraits du .minecraft de l'utilisateur au lancement (ou via fetch_assets.py).
"@ | Set-Content -Encoding ASCII (Join-Path $Stage "README.txt")

    if ([System.IO.Path]::IsPathRooted($Out)) {
        $outDir = $Out
    } else {
        $outDir = Join-Path $Root $Out
    }
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
    $zip = Join-Path $outDir "minecraft_rs-portable-$Version-windows-$Arch.zip"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    Write-Host "==> Creation de $zip..."
    Compress-Archive -Path (Join-Path $Stage "*") -DestinationPath $zip -CompressionLevel Optimal

    if ($ExcludeMojangAssets) {
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
        try {
            $leaked = @($archive.Entries | Where-Object {
                $_.Name -ne "" -and $_.FullName -match '^assets[\\/].+'
            })
        } finally {
            $archive.Dispose()
        }
        if ($leaked.Count -gt 0) {
            throw "assets Mojang detectes dans l'archive : $($leaked[0].FullName)"
        }
    }

    $hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    $size = (Get-Item $zip).Length
    Write-Host "==> Paquet : $zip"
    Write-Host "    Taille : $([math]::Round($size / 1MB, 1)) MiB"
    Write-Host "    SHA-256 : $hash"
} finally {
    Remove-Item $Stage -Recurse -Force -ErrorAction SilentlyContinue
}
