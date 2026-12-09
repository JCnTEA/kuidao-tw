param([Parameter(Mandatory=$true)][string]$WorkPath, [Parameter(Mandatory=$true)][string]$TargetExe, [int]$ParentProcessId)
$ErrorActionPreference = 'Stop'
# 免安裝開發版專用換版腳本：等主程序退出，把程式與素材一起換上去，再自動重開。
# 素材先換、程式最後換，中途失敗時至少還能用舊程式起得來。
$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')
$cacheRoot = [IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'Kuidao\DevUpdate')).TrimEnd('\')
$workRoot = [IO.Path]::GetFullPath($WorkPath).TrimEnd('\')
$target = [IO.Path]::GetFullPath($TargetExe)
$targetDir = Split-Path $target -Parent
$stage = Join-Path $workRoot 'stage'
$newExe = Join-Path $stage 'kuidao.exe'
$newAssets = Join-Path $stage 'assets'
$backup = Join-Path $workRoot 'previous.exe'
$oldAssets = Join-Path $targetDir ('.assets-old-' + [Guid]::NewGuid().ToString('N'))
$replacedAssets = $false
$replacedExe = $false
$exited = $false
try {
    if (-not $workRoot.StartsWith($cacheRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { throw '更新快取目錄無效。' }
    if (-not (Test-Path -LiteralPath $stage -PathType Container)) { throw '找不到解壓後的更新內容。' }
    if (-not (Test-Path -LiteralPath $newExe -PathType Leaf)) { throw '更新內容裡沒有主程式。' }
    if (-not (Test-Path -LiteralPath $target -PathType Leaf)) { throw '找不到目前程式。' }
    Set-Content -LiteralPath (Join-Path $workRoot 'ready') -Value 'ok'
    if ($ParentProcessId -gt 0) {
        $parent = Get-Process -Id $ParentProcessId -ErrorAction SilentlyContinue
        if ($parent -and -not $parent.WaitForExit(60000)) { throw '鬼島尚未退出，請稍後再試。' }
    }
    $exited = $true

    # 素材：先搬到旁邊，換完再刪；新內容沒有 assets 就保持原樣。
    $assetsDir = Join-Path $targetDir 'assets'
    if (Test-Path -LiteralPath $newAssets -PathType Container) {
        if (Test-Path -LiteralPath $assetsDir) {
            Move-Item -LiteralPath $assetsDir -Destination $oldAssets -Force
        }
        Copy-Item -LiteralPath $newAssets -Destination $assetsDir -Recurse -Force
        $replacedAssets = $true
    }

    # 程式：保留使用者原本的檔名，內容換成新版。
    [IO.File]::Copy($target, $backup, $true)
    [IO.File]::Copy($newExe, $target, $true)
    $replacedExe = $true

    if ($replacedAssets -and (Test-Path -LiteralPath $oldAssets)) {
        Remove-Item -LiteralPath $oldAssets -Recurse -Force -ErrorAction SilentlyContinue
    }
    Start-Process -FilePath $target -WorkingDirectory $targetDir -WindowStyle Hidden
    if ($workRoot.StartsWith($cacheRoot + '\', [StringComparison]::OrdinalIgnoreCase)) {
        try { Remove-Item -LiteralPath $workRoot -Recurse -Force } catch { }
    }
} catch {
    $message = $_.Exception.Message
    if ($replacedExe -and (Test-Path -LiteralPath $backup)) { [IO.File]::Copy($backup, $target, $true) }
    if ($replacedAssets) {
        $assetsDir = Join-Path $targetDir 'assets'
        if ((Test-Path -LiteralPath $oldAssets) -and -not (Test-Path -LiteralPath $assetsDir)) {
            Move-Item -LiteralPath $oldAssets -Destination $assetsDir -Force
        }
    }
    if (-not $exited) {
        [IO.File]::WriteAllText((Join-Path $workRoot 'error.txt'), $message)
        exit 1
    }
    Start-Process -FilePath $target -WorkingDirectory $targetDir -WindowStyle Hidden
    exit 1
}