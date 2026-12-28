param([Parameter(Mandatory=$true)][string]$Project)
$ErrorActionPreference='Stop'
$env:POWERSHELL_TELEMETRY_OPTOUT='1'
$env:PSModuleAnalysisCachePath='NUL'
$k=[IO.Path]::GetFullPath($PSScriptRoot)
$p=(Resolve-Path -LiteralPath $Project).ProviderPath
function Test-LocalFolder([string]$path){
 $volume=[IO.Path]::GetPathRoot($path)
 if($volume -notmatch '^[D-Z]:\\$' -or [IO.DriveInfo]::new($volume).DriveType -ne 'Fixed' -or (Get-PSDrive $volume[0]).DisplayRoot -or ((subst.exe) -match ('^'+$volume[0]+':'))){throw "Not an independent fixed volume: $path"}
 for($dir=[IO.DirectoryInfo]::new($path);$dir;$dir=$dir.Parent){if(!$dir.Exists -or $dir.Attributes -band [IO.FileAttributes]::ReparsePoint){throw "Invalid or linked path $dir"}}
}
Test-LocalFolder $k
Test-LocalFolder $p
if([IO.DriveInfo]::new([IO.Path]::GetPathRoot($k)).AvailableFreeSpace -lt 512MB){throw 'Insufficient free temporary space'}
$tmp=Join-Path $k ('check-'+[guid]::NewGuid().ToString('N'))
$null=New-Item -ItemType Directory -Path $tmp -ErrorAction Stop
$old=@{}
try{
 Test-LocalFolder $tmp
 foreach($n in 'TMP','TEMP','TMPDIR','APPDATA','LOCALAPPDATA','HOME','USERPROFILE','XDG_CACHE_HOME','PYTHONPYCACHEPREFIX'){
  $old[$n]=[Environment]::GetEnvironmentVariable($n,'Process')
  [Environment]::SetEnvironmentVariable($n,$tmp,'Process')
 }
 if([IO.Path]::GetTempPath().TrimEnd('\') -ine $tmp){throw 'Unexpected temp location'}
 $exe=(Get-Command python.exe -CommandType Application|Select-Object -First 1).Source
 if($exe -match '\\WindowsApps\\'){throw 'Install Python 3.12 first'}
 & $exe -I -S -B -X utf8 (Join-Path $k 'tools\e3d\mdb_showcase.py') inspect --project $p --bin (Join-Path $k 'bin') --schema (Join-Path $k 'schema\e3d31')
 if($LASTEXITCODE){throw "Readback failed: $LASTEXITCODE"}
}finally{
 foreach($n in $old.Keys){[Environment]::SetEnvironmentVariable($n,$old[$n],'Process')}
 Test-LocalFolder $tmp
 if([IO.Path]::GetDirectoryName($tmp) -eq $k -and [IO.Path]::GetFileName($tmp) -match '^check-[a-f0-9]{32}$' -and !(Get-ChildItem -LiteralPath $tmp -Force|select -First 1)){[IO.Directory]::Delete($tmp,$false)}
 if([IO.Directory]::Exists($tmp)){Write-Warning "Check temporary files in $tmp"}
}
