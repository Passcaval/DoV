# DocVault · 通用文档与影像知识库

面向 **2 vCPU / 2 GB RAM** 轻量服务器设计的私有文档与图片存储仓库：

- **与文档类型无关**：支持任意格式文件（PDF、Office、Markdown、代码、图片、音视频、压缩包、CAD/PSD 及未知二进制）流式上传、SHA-256 引用计数去重、在线预览与受控下载。
- **树形分类 + 多维标签**：多级分类目录（支持拖拽文档直接归类）、多维标签与快捷视图。
- **AI 辅助检索与多模态搜图**：基于 **PostgreSQL 16 + `pgvector` + `pg_trgm`** 与外部 OpenAI 兼容 API，支持关键词 + 语义向量 RRF 混合检索、图片 Vision 自动描述/OCR 搜图，以及带可点击引用来源的 SSE 流式问答。
- **全链路密码保护**：单密码保险箱模式（Argon2id 哈希 + HttpOnly Session Cookie + IP 防爆破限流 + 预览沙箱防 XSS + API Key 加密落盘）。
- **极简资源占用**：Rust (`Axum` + `SQLx`) 单体直接托管静态 React 前端 + PostgreSQL 一库多用（零 Elasticsearch / MinIO / Redis / Node.js 运行时）。

---

## 本地开发

### 1. 启动 PostgreSQL (`pgvector`)
```bash
docker compose up -d postgres
```

### 2. 启动 Rust 后端
```bash
cd backend
# Windows 中文路径使用 MinGW 工具链时建议指定纯 ASCII 目标目录:
# $env:CARGO_TARGET_DIR = "$env:TEMP\docvault-target"
cargo run
```

### 3. 启动前端开发服务器
```bash
cd frontend
npm install
npm run dev
```
访问 `http://localhost:5173`，首次打开会进入 **初始化访问密码** 界面。

---

## 2 vCPU / 2 GB RAM 服务器部署

> [!IMPORTANT]
> 请勿在 2 GB 内存服务器上直接执行 `cargo build --release`。推荐在本地电脑构建 Linux Docker 镜像后导入服务器，或通过镜像仓库拉取。

### 1. 建议先在服务器配置 2 GB Swap（安全垫）
```bash
if [ ! -f /swapfile ]; then
  fallocate -l 2G /swapfile
  chmod 600 /swapfile
  mkswap /swapfile
  swapon /swapfile
  echo '/swapfile none swap sw 0 0' >> /etc/fstab
fi
```

### 2. 本地打包镜像并传输到服务器
```bash
# 本地构建 linux/amd64 镜像
docker build --platform linux/amd64 -t docvault:latest .

# 导出压缩镜像
docker save docvault:latest | gzip > docvault-image.tar.gz

# 上传镜像与编排文件至服务器
ssh root@<YOUR_SERVER_IP> "mkdir -p /opt/docvault/deploy"
scp docvault-image.tar.gz docker-compose.yml .env.example root@<YOUR_SERVER_IP>:/opt/docvault/
scp deploy/postgres.conf deploy/Caddyfile root@<YOUR_SERVER_IP>:/opt/docvault/deploy/
```

### 3. 在服务器加载镜像并启动
```bash
cd /opt/docvault
gunzip -c docvault-image.tar.gz | docker load
cp .env.example .env
# 编辑 .env，务必修改 POSTGRES_PASSWORD 与 APP_SECRET_KEY
vi .env

# 启动 PostgreSQL + DocVault（HTTP 访问 http://<YOUR_SERVER_IP>:8080）
docker compose up -d --no-build

# 若已绑定域名需要自动 HTTPS，在 .env 设置 DOMAIN 与 COOKIE_SECURE=true 后执行：
# docker compose --profile https up -d --no-build
```

### 4. 数据备份
全部持久化数据均在 `/opt/docvault/data/`：
- `data/postgres/` — PostgreSQL 元数据、分类、标签与向量索引
- `data/storage/` — 原始文件 Blob 与 WebP 缩略图
