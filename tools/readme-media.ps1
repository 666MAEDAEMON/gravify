# Makes every picture of the README in docs\media. No window, no account, no sound.
#   pwsh -File tools\readme-media.ps1 -Content <folder> [-Only home,demo] [-Cargo <command that takes cargo's arguments>] [-NoBuild]
# The folder has real songs and covers, see crates\gravify-lab\src\content.rs. They are not part of the repository. Without it
# the music is invented and the covers are drawn, which is for trying the walks and not for the README.
# Needs ffmpeg. The walks are the .json files in tools\readme-media. It fails when a file gets too large.
param([string]$Only, [string]$Cargo = 'cargo', [switch]$NoBuild, [string]$Content, [string]$Lab)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
$out, $walks = "$root\docs\media", "$PSScriptRoot\readme-media"
$box = Join-Path ([IO.Path]::GetTempPath()) "gravify-readme-$PID"
$target = $env:CARGO_TARGET_DIR ? $env:CARGO_TARGET_DIR : "$root\target"
$lab = $Lab ? (Resolve-Path $Lab).Path : "$target\debug\gravify-lab$($IsWindows ? '.exe' : '')"
$music, $album, $list, $sung = @('--showcase'), 'showcase', 'showcase', @()
if ($Content) {
    $Content = (Resolve-Path $Content).Path
    $of = Get-Content "$Content\content.json" -Raw | ConvertFrom-Json
    if (-not $of.lyrics) { throw 'no song with lyrics in the folder' }
    # The album that Home shows first, and the list that plays.
    $music, $album, $list = @('--content', $Content), $of.shelves[0].items[0], $of.now.list
    $sung = '--play', "$($of.lyrics[0].song -join '/')@$($of.lyrics[0].lines[-1][0] - 500)"
}

$film = 'split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle'
# What a new installation shows.
$own = '--theme', 'gravify', '--heard'
$large = $own + '--scale', '2', '--size', '2560x1600'
$column = '--scale', '2', '--size', '1560x1300', '--page', "/album/$album", '--theme'
$jobs = @(
    @{ Name = 'home.webp'; Shots = , ($large + '--page', '/') }
    @{ Name = 'playlist.webp'; Shots = , ($large + '--page', "/playlist/$list", '--right', 'playing') }
    @{ Name = 'album.webp'; Shots = , ($large + '--page', "/album/$album") }
    @{ Name = 'lyrics.webp'; Shots = , ($large + $sung + '--page', '/', '--cinema-lyrics', '--steps', "$walks\lyrics.json") }
    @{ Name = 'extensions.webp'
        Shots = , ($large + '--page', '/extensions', '--extension', 'key-tempo', '--extension', 'sleep-timer', '--extension', 'queue-time') }
    @{ Name = 'miniplayer.webp'
        Shots = , ($own + '--scale', '2', '--size', '680x800', '--page', '/miniplayer', '--steps', "$walks\miniplayer.json") }
    @{ Name = 'themes.webp'; Filter = 'hstack=3'; Shots = ($column + 'ember'), ($column + 'nord/Snow Storm'), ($column + 'rose-pine') }
    @{ Name = 'demo.gif'; Filter = $film
        Shots = , ($own + '--page', '/', '--size', '1200x780', '--film', "$box\demo.gif", '--steps', "$walks\demo.json") }
    # The song and the buttons of the player. 30 frames a second: some of his movements take a tenth of a second.
    @{ Name = 'grave.gif'; Rate = 30; Filter = "crop=1904:160:0:1080,scale=1400:-1:flags=lanczos,$film"
        Shots = , ($own + '--page', '/', '--scale', '2', '--size', '2480x1240', '--film', "$box\grave.gif", '--steps', "$walks\grave.json") }
) | Where-Object { -not $Only -or ($_.Name -replace '\..*') -in ($Only -split ',') }

if (-not $NoBuild -and -not $Lab) {
    $build = 'build', '-p', 'gravify-lab', '--bin', 'gravify-lab'
    Push-Location $root
    try { if ($Cargo -like '*.ps1') { & pwsh -NoProfile -File $Cargo @build } else { & $Cargo @build } } finally { Pop-Location }
    if ($LASTEXITCODE) { throw 'the build failed' }
}
New-Item -ItemType Directory -Force $out, $box | Out-Null
try {
    $jobs | ForEach-Object -ThrottleLimit 4 -Parallel {
        $ErrorActionPreference = 'Stop'
        $here = New-Item -ItemType Directory -Force (Join-Path $using:box $_.Name)
        $in = @()
        foreach ($shot in $_.Shots) {
            # Not in the folder of a film, which only has its frames.
            $png = "$here-$($in.Count).png"
            & $using:lab @using:music --open-fonts @shot --png $png
            if ($LASTEXITCODE) { throw "gravify-lab $shot" }
            $in += '-i', $png
        }
        if ($_.Name -like '*.gif') { $in = '-framerate', ($_.Rate ?? 20), '-i', "$here\%04d.png" }
        if ($_.Filter) { $in += '-filter_complex', $_.Filter }
        # WebP: a PNG this sharp is 2 MB, and with 256 colors the covers get dots.
        if ($_.Name -like '*.webp') { $in += '-c:v', 'libwebp', '-quality', '90', '-preset', 'text', '-compression_level', '6' }
        & ffmpeg -v error -y @in (Join-Path $using:out $_.Name)
        if ($LASTEXITCODE) { throw "ffmpeg $($_.Name)" }
    }
} finally {
    if ($env:GRAVIFY_KEEP_SHOTS) { "The pictures as they were drawn: $box" } else { Remove-Item $box -Recurse -Force -ErrorAction SilentlyContinue }
}
$over = foreach ($job in $jobs) {
    $file = Get-Item "$out\$($job.Name)"
    Write-Host ('{0,-16} {1,8:n0} KB' -f $file.Name, ($file.Length / 1KB))
    if ($file.Length -gt ($file.Extension -eq '.gif' ? 6MB : 500KB)) { $file.Name }
}
if ($over) { throw "too large: $($over -join ', ')" }
