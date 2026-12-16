function Assert-ProjectWriteRuntime([string]$InstallDir) {
    $required = @('des.exe', 'core.dll')
    foreach ($name in $required + @('Startup.dll', 'E3DNativeFixup.dll')) {
        $path = Join-Path $InstallDir $name
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            if ($name -in $required) { throw "Missing E3D runtime file $path" }
            continue
        }
        $signature = Get-AuthenticodeSignature -LiteralPath $path
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(?i)\b(?:CN|O)=AVEVA\b') {
            throw "Live E3D requires verified AVEVA binaries. Check $path ($($signature.Status)) or run the offline checks."
        }
    }
}
