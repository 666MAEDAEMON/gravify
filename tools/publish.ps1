# Makes everything a release consists of, in target\dist\<version>. It uploads nothing and makes no tag: at the end it
# says which commands would do that.
#   pwsh -File tools\publish.ps1 stable
#   pwsh -File tools\publish.ps1 nightly
# The systems build on GitHub from the commit that is checked out, so that commit has to be pushed. The files are signed
# here with the key in %USERPROFILE%\gravify-release-keys, see docs\updates.md.
#   -System windows  builds only this one. The notes say which systems have files and that the others are coming.
#   -From <folder>   takes files that are there already, laid out as GitHub returns them: gravify-windows\, gravify-linux\ ...
#   -Version <v>     with -From: the version they were built as
#   -Cargo <command> what takes the arguments of cargo
param(
    [Parameter(Mandatory)][ValidateSet('stable', 'nightly')][string]$Channel,
    [ValidateSet('all', 'windows', 'linux', 'macos')][string]$System = 'all',
    [string]$From, [string]$Version, [string]$Cargo = 'cargo', [string]$Out
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
Push-Location $root
try {
    $numbers = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
    if (-not $Version) {
        $Version = $Channel -eq 'stable' ? $numbers : "$numbers-nightly.$([DateTime]::UtcNow.ToString('yyyyMMddHHmm'))"
    }
    if (($Version -like '*-nightly.*') -ne ($Channel -eq 'nightly')) { throw "$Version is not a $Channel version" }
    $commit = git rev-parse HEAD
    $dist = $Out ? $Out : "$root\target\dist\$Version"
    New-Item -ItemType Directory -Force $dist | Out-Null

    if (-not $From) {
        if (git status --porcelain) { throw 'There are changes that are not committed.' }
        $branch = git branch --show-current
        if (-not $branch -or (git ls-remote origin "refs/heads/$branch") -notlike "$commit*") { throw 'Push this commit first: GitHub builds it.' }
        gh workflow run release.yml --ref $branch -f "version=$Version" -f "system=$System"
        if ($LASTEXITCODE) { throw 'GitHub did not start the builds.' }
        $run = foreach ($i in 1..20) {
            Start-Sleep 3
            $id = gh run list --workflow release.yml --commit $commit --event workflow_dispatch --limit 1 --json databaseId,status --jq '.[] | select(.status != "completed") | .databaseId'
            if ($id) { $id; break }
        }
        if (-not $run) { throw 'The builds did not show up.' }
        gh run watch $run --exit-status --interval 30
        if ($LASTEXITCODE) { throw "A build failed: gh run view $run --log-failed" }
        $From = "$dist\from-github"
        Remove-Item $From -Recurse -Force -ErrorAction SilentlyContinue
        gh run download $run --dir $From
        if ($LASTEXITCODE) { throw 'The files could not be loaded.' }
    }

    # What people load themselves.
    Get-ChildItem "$From\gravify-*" -Directory | Get-ChildItem -File |
        Where-Object { $_.Name -notin 'SHA256SUMS.txt', 'gravify' } | Copy-Item -Destination $dist -Force
    # What the updater loads.
    $programs = @{
        'windows-x86_64' = "$From\gravify-windows\gravify-setup.exe"
        'linux-x86_64' = "$From\gravify-linux\gravify"
        'linux-x86_64-appimage' = "$From\gravify-linux\*.AppImage"
    }
    $tool = @('run', '--release', '--locked', '-q', '-p', 'gravify-release', '--')
    foreach ($platform in $programs.Keys | Sort-Object) {
        $program = Get-Item $programs[$platform] -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $program) { Write-Warning "No program for $platform. Its copies stay as they are."; continue }
        $pack = $tool + @('pack', $Version, $commit, $platform, $program.FullName, $dist)
        if ($Cargo -like '*.ps1') { & pwsh -NoProfile -File $Cargo @pack } else { & $Cargo @pack }
        if ($LASTEXITCODE) { throw "The package for $platform could not be made." }
    }

    $files = Get-ChildItem $dist -File | Where-Object { $_.Name -notin 'SHA256SUMS.txt', 'NOTES.md' } | Sort-Object Name
    Set-Content "$dist\SHA256SUMS.txt" ($files | ForEach-Object { "$((Get-FileHash $_ -Algorithm SHA256).Hash.ToLower())  $($_.Name)" })

    # docs\releases\<version>.md says what is new. Without it the titles of the commits since the release before stand
    # there. They are a start: read them and put them into words for people.
    $written = "$root\docs\releases\$Version.md"
    $before = git describe --tags --abbrev=0 --match 'v*' 2>$null
    $changes = (Test-Path $written) ? (Get-Content $written) : (git log --no-merges --format='- %s' ($before ? "$before..HEAD" : '-30'))
    $names = @($files.Name)
    $on = @(
        if ($names -contains 'gravify-setup.exe') { 'Windows' }
        if ($names -like '*.AppImage') { 'Linux' }
        if ($names -like '*.dmg') { 'macOS' }
    )
    if (-not $on) { throw 'There is no program in this release.' }
    # Files of an earlier try may lie in the folder, and all that is there is published.
    $other = @($on | Where-Object { $System -ne 'all' -and $_ -ne $System })
    if ($other) { throw "This is a release for $System, but there are files for $($other -join ' and ') in $dist." }
    $systems = $on.Count -eq 1 ? $on[0] : "$($on[0..($on.Count - 2)] -join ', ') and $($on[-1])"
    $later = @('Windows', 'Linux', 'macOS' | Where-Object { $_ -notin $on }) -join ' and '
    $updates = @($on | Where-Object { $_ -ne 'macOS' })
    $about = if ($Channel -eq 'nightly') {
        "This is the newest state of gravify, built from ``$($commit.Substring(0, 8))``. It gets every change first and can have more faults than a stable version. This page is replaced by each new nightly build."
    } else { "gravify $Version. There are files for $systems$($later ? "; those for $later are coming" : '')." }
    $notes = @(
        '[![Support on Patreon](https://img.shields.io/badge/Support_on-Patreon-f96854?style=for-the-badge&logo=patreon&logoColor=white)](https://www.patreon.com/loreanxavier)', '',
        $about, '',
        '## Changes', ''
        $changes
        '', '## Download', ''
        if ('Windows' -in $on) { '- **Windows:** `gravify-setup.exe` installs gravify for your user. `gravify-portable.zip` keeps its settings, cache and sign-in in its own folder. The sign-in only works for the same Windows user on the same PC.' }
        if ('Linux' -in $on) { '- **Linux:** the `.AppImage`, or the `.tar.gz` with `install.sh`.' }
        if ('macOS' -in $on) { '- **macOS:** the `.dmg`. It is not signed by Apple, and you download new versions yourself.' }
        if ($later) { "- **$($later):** the downloads are coming. Until then you are welcome to [build gravify there yourself](https://github.com/LoreanXavier/gravify#build-it-yourself)." }
        ''
        if ($updates) { "gravify updates itself$($updates.Count -lt $on.Count ? " on $($updates -join ' and ')" : ''). The ``.update`` files are for that."; '' }
        '## Something is wrong?', '',
        "Open an [issue](https://github.com/LoreanXavier/gravify/issues/new) and say which version you use$($on.Count -gt 1 ? ', which system,' : '') and what you did. After a crash also add the end of ``crash.txt``: it is in $(@(
            if ('Windows' -in $on) { '`%LOCALAPPDATA%\gravify`' + ($on.Count -gt 1 ? ' on Windows' : '') }
            if ('macOS' -in $on) { '`~/Library/Caches/gravify`' + ($on.Count -gt 1 ? ' on macOS' : '') }
            if ('Linux' -in $on) { '`~/.cache/gravify`' + ($on.Count -gt 1 ? ' on Linux' : '') }
        ) -join ', '), and beside a portable copy in ``data\cache``.", ''
        'I make gravify in my spare time. You can support me on [Patreon](https://www.patreon.com/loreanxavier).'
    )
    Set-Content "$dist\NOTES.md" $notes

    "`ngravify $Version is in $dist"
    Get-ChildItem $dist -File | ForEach-Object { '{0,-44} {1,8:n1} MB' -f $_.Name, ($_.Length / 1MB) }
    "`nNothing is published. Read NOTES.md first. Then, in that folder:"
    $all = 'Get-ChildItem -File | Where-Object Name -ne NOTES.md | ForEach-Object Name'
    if ($Channel -eq 'stable') {
        "  gh release create v$Version ($all) --target $commit --title 'gravify $Version' --notes-file NOTES.md"
    } else {
        "  gh release create nightly-next ($all) --draft --prerelease --target $commit --title 'gravify $Version' --notes-file NOTES.md"
        '  gh release delete nightly --cleanup-tag --yes      # not the first time'
        '  gh release edit nightly-next --tag nightly --draft=false'
    }
} finally { Pop-Location }
