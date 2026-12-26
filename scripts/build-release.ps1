param([ValidateSet('base', 'pin', 'ocr', 'pin+ocr', 'annotate', 'pin+annotate', 'ocr+annotate', 'pin+ocr+annotate')][string]$Variant = 'base')

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root "target\build-$Variant"
$dist = Join-Path $root "target\dist\$Variant"
$features = @('--no-default-features')
if ($Variant -ne 'base') { $features += @('--features', $Variant.ToLowerInvariant().Replace('+', ',')) }
$names = 'upchirp.exe', 'upchirp-bench.exe'
$previous = $env:CARGO_ENCODED_RUSTFLAGS

Push-Location -LiteralPath $root
try {
    foreach ($name in $names) {
        $file = Join-Path $dist $name
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
    }

    # Cargo gives encoded flags precedence. Keep paths with spaces in one argument.
    $separator = [char]31
    $flags = if ($null -ne $previous) { $previous } else { ($env:RUSTFLAGS -split ' ' -ne '') -join $separator }
    $paths = @($HOME, $env:USERPROFILE, $env:CARGO_HOME, $env:RUSTUP_HOME, $root) | Where-Object { $_ }
    foreach ($path in $paths) {
        if ($flags) { $flags += $separator }
        $flags += "--remap-path-prefix=$path=."
    }
    # GNU import symbols also encode the build directory with underscores.
    $env:CARGO_ENCODED_RUSTFLAGS = $flags + $separator + '-Cstrip=symbols'
    $triple = rustc --print host-tuple
    if ($LASTEXITCODE -ne 0 -or !$triple) { throw 'Cannot determine native Rust target.' }
    cargo build --offline --locked --release --bins @features --target $triple --target-dir $target
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }

    $files = foreach ($name in $names) {
        $file = Join-Path $target "$triple\release\$name"
        $bytes = [IO.File]::ReadAllBytes($file)
        $ocrEngine = $false
        # UTF-16LE strings can begin at either byte offset in a PE file.
        foreach ($text in @(
            [Text.Encoding]::UTF8.GetString($bytes)
            [Text.Encoding]::Unicode.GetString($bytes)
            [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1)
        )) {
            if ($text.Contains('Windows.Media.Ocr.OcrEngine')) { $ocrEngine = $true }
            $text = $text.Replace('/', '\')
            if ($text -match 'Upchrip|[a-z]:\\(?!\\)|\\Users\\') {
                throw "Private path or obsolete project name in $name."
            }
            foreach ($path in $paths) {
                $symbol = $path -replace '[^a-zA-Z0-9]', '_'
                if ($text.IndexOf($path.Replace('/', '\'), [StringComparison]::OrdinalIgnoreCase) -ge 0 -or
                    $text.IndexOf($symbol, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                    throw "Local path in $name."
                }
            }
        }
        if ($name -eq 'upchirp.exe' -and $ocrEngine -ne ($Variant.Split('+') -contains 'ocr')) {
            throw "Unexpected OCR engine linkage for $Variant."
        }
        $file
    }
    [void][IO.Directory]::CreateDirectory($dist)
    Copy-Item -LiteralPath $files -Destination $dist
    Get-ChildItem -LiteralPath $dist -Filter '*.exe' | Select-Object FullName, Length
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previous
    Pop-Location
}
