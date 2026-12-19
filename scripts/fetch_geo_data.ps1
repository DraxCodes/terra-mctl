# Fetches real-world open geospatial datasets for TERRA-MCTL:
# - Natural Earth 50m (or 10m with -HighRes) continents, coastlines, and borders
# - TeleGeography Submarine Cable Map v3 (undersea internet fiber routes & landing points)
# - CelesTrak OMM/GP snapshot (offline fallback only; live app fetches fresh orbital elements)

param(
    [switch]$HighRes
)

$ErrorActionPreference = "Stop"
$scale = if ($HighRes) { "10m" } else { "50m" }
$rawDir = Join-Path $PSScriptRoot "..\assets\geo"
New-Item -ItemType Directory -Force -Path $rawDir | Out-Null

$downloads = @(
    @{
        Name = "land.geojson"
        Url  = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_${scale}_land.geojson"
    },
    @{
        Name = "coastline.geojson"
        Url  = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_${scale}_coastline.geojson"
    },
    @{
        Name = "borders.geojson"
        Url  = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_${scale}_admin_0_boundary_lines_land.geojson"
    },
    @{
        Name = "submarine_cables.geojson"
        Url  = "https://www.submarinecablemap.com/api/v3/cable/cable-geo.json"
    },
    @{
        Name = "landing_points.geojson"
        Url  = "https://www.submarinecablemap.com/api/v3/landing-point/landing-point-geo.json"
    },
    @{
        Name = "stations_fallback.json"
        Url  = "https://celestrak.org/NORAD/elements/gp.php?GROUP=stations&FORMAT=json"
    }
)

foreach ($item in $downloads) {
    $dest = Join-Path $rawDir $item.Name
    Write-Host "Downloading $($item.Name) from $($item.Url)..."
    Invoke-WebRequest -Uri $item.Url -OutFile $dest -UseBasicParsing -TimeoutSec 30
    $sizeKb = [Math]::Round((Get-Item $dest).Length / 1KB, 1)
    Write-Host "  Saved $dest ($sizeKb KB)"
}

Write-Host "All geospatial datasets downloaded successfully ($scale resolution)."
