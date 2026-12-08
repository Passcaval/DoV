# DocVault 一键本地构建并发布到 Linux 服务器 (2 vCPU / 2 GB RAM)
# 用法: .\deploy\deploy.ps1 -ServerIp "<YOUR_SERVER_IP>" -User "root"

param(
    [Parameter(Mandatory=$true)]
    [string]$ServerIp,
    [string]$User = "root",
    [string]$RemoteDir = "/opt/docvault"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot

Write-Host "[1/4] 正在本地构建 linux/amd64 Docker 镜像 (避免在 2GB 服务器上编译 Rust)..." -ForegroundColor Cyan
docker build --platform linux/amd64 -t docvault:latest .

$ArchivePath = Join-Path $env:TEMP "docvault-image.tar.gz"
Write-Host "[2/4] 正在导出并压缩镜像到 $ArchivePath ..." -ForegroundColor Cyan
docker save docvault:latest | gzip > $ArchivePath

Write-Host "[3/4] 正在上传镜像与部署配置到 ${User}@${ServerIp}:${RemoteDir} ..." -ForegroundColor Cyan
ssh "${User}@${ServerIp}" "mkdir -p ${RemoteDir}/deploy"
scp $ArchivePath docker-compose.yml .env.example "${User}@${ServerIp}:${RemoteDir}/"
scp deploy/postgres.conf deploy/Caddyfile "${User}@${ServerIp}:${RemoteDir}/deploy/"

Write-Host "[4/4] 镜像与配置已上传完成！请在服务器执行以下命令启动：" -ForegroundColor Green
Write-Host "  ssh ${User}@${ServerIp}"
Write-Host "  cd ${RemoteDir}"
Write-Host "  gunzip -c docvault-image.tar.gz | docker load"
Write-Host "  cp -n .env.example .env && vi .env"
Write-Host "  docker compose up -d --no-build"
