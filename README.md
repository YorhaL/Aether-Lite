<p align="center">
  <img src="frontend/public/aether_adaptive.svg" width="120" height="120" alt="Aether Lite Logo">
</p>

<h1 align="center">Aether Lite</h1>

<p align="center">
  <strong>面向团队内部 API 分发的自托管 AI 网关</strong><br>
  提供自定义上游接入、用户与 API Key 管理、额度控制、流控和运行状态监控
</p>

<p align="center">
  <a href="https://github.com/YorhaL/Aether-Lite/actions/workflows/lite-docker.yml">
    <img src="https://github.com/YorhaL/Aether-Lite/actions/workflows/lite-docker.yml/badge.svg?branch=master" alt="Lite Docker Build">
  </a>
</p>

## 功能

- **自定义上游与同格式透传**：自定义 Provider、Endpoint、凭据与模型路由；支持 OpenAI（Chat / Responses / Compact / Realtime WS / Responses WS / Images / Embeddings / Search / Rerank）、Claude Messages、Gemini（GenerateContent / Interactions / Embedding）等同格式请求与响应透传，另提供可选的模型指令（Model Directives）和 `/codex/models` 快照入口。
- **高可用调度与监控**：多上游优先级/权重负载均衡、熔断冷却与流式故障转移、健康监控（含只读 Health V2 `/probe` 探针，可直接对接 Uptime Kuma）、公开 `/status` 状态页与用量看板。
- **用户、权限与认证**：用户、用户组、API Key、独立余额 Key 与管理令牌（Management Tokens）；支持后台建号、可选自助注册（含邮箱验证与隐私协议）以及标准 OAuth / OIDC 登录（如 LinuxDo、GitLab 等）。
- **流控、安全与计费**：基于 Lite 独立 Admission Policy 的系统/用户组/用户/Key 四级流控，支持 IP 安全规则、对话 PII 敏感信息脱敏、阶梯计价、Prompt Cache 计费与内部额度控制。
- **运维与邮件**：Web 管理后台、站内公告、SMTP 邮件配置与模板（用于注册验证和密码重置）、请求日志压缩与自动清理，以及交互式 JSON 配置/用户导出导入。
- **单一数据库架构**：仅依赖 PostgreSQL 持久化（支持单节点内存协调，或配合 Redis 进行多实例运行时协调）。

Lite 定位与裁剪边界见 [Lite 版本策略](docs/architecture/lite-edition-strategy.md)，数据库与迁移约束见 [Lite 数据库演进策略](docs/architecture/lite-database-strategy.md)。

## 快速部署

要求 Docker Engine 和 Docker Compose Plugin。

```bash
git clone --branch master --single-branch https://github.com/YorhaL/Aether-Lite.git
cd Aether-Lite
./install.sh
```

安装器使用 PostgreSQL，可选择内存协调的单节点或 Redis 协调，生成 `.env` 和随机密钥，设置管理员密码并启动容器。

也可以手动初始化：

```bash
cp .env.example .env
./generate_keys.sh
```

在 `.env` 中至少设置以下内容：

```dotenv
APP_IMAGE=ghcr.io/yorhal/aether-lite:latest
ADMIN_PASSWORD=replace-with-a-strong-password
DB_PASSWORD=replace-with-a-database-password
REDIS_PASSWORD=replace-with-a-redis-password
```

`latest` 对应最新稳定版。也可以固定为 `1.2.3` 等具体版本，或使用持续跟踪 `master` 分支的 `edge`。

### PostgreSQL + Redis

适合服务器和团队部署：

```bash
docker compose pull
docker compose up -d
```

### PostgreSQL 单节点

适合个人或轻量部署，PostgreSQL 数据保存在命名卷，运行时协调使用进程内存：

```bash
docker compose -f docker-compose.single-node.yml pull
docker compose -f docker-compose.single-node.yml up -d
```

部署完成后访问 `http://服务器地址:8084`。查看日志：

```bash
docker compose logs -f app
```

单节点部署需要同时指定 Compose 文件：

```bash
docker compose -f docker-compose.single-node.yml logs -f app
```

### 更新

`APP_IMAGE` 使用 `latest`、`edge` 或其他可变标签时，可以直接拉取并重建应用容器：

```bash
./update.sh
```

单节点部署使用：

```bash
./update.sh --mode single-node
```

固定具体版本时，先修改 `.env` 中的 `APP_IMAGE`，再执行更新命令。持久化数据库数据不会随应用容器重建而删除；生产环境更新前仍应先备份数据库。

## 发布镜像

推送 `vX.Y.Z` 标签会自动构建 `linux/amd64` 和 `linux/arm64` 镜像、创建对应的 GitHub Release，并发布到：

```text
ghcr.io/yorhal/aether-lite
```

创建稳定版本：

```bash
git switch master
git pull --ff-only origin master
git tag v1.0.0
git push origin v1.0.0
```

对应镜像标签：

```text
ghcr.io/yorhal/aether-lite:1.0.0
ghcr.io/yorhal/aether-lite:1.0
ghcr.io/yorhal/aether-lite:latest
```

预发布标签支持 `v1.0.0-beta.1` 和 `v1.0.0-rc.1`。每次推送 `master` 分支也会更新 `edge` 和对应的 `sha-*` 镜像。

## 本地开发

需要 Rust toolchain、Node.js、npm、Docker 和 Make：

```bash
cp .env.example .env
make dev
```

`make dev` 会启动 Rust 网关和前端开发服务器。也可以分别运行：

```bash
make dev-backend
make dev-frontend
```

常用检查：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cd frontend
npm ci
npm run type-check
npm run lint
npm run test:run
npm run build
```

## API、架构与运维文档

Provider 使用管理员配置的 API 格式。运行时按原请求和响应格式透传，因此客户端格式应与目标 Endpoint 的格式一致。

### 架构与数据

- [Lite 版本策略与裁剪边界](docs/architecture/lite-edition-strategy.md)
- [Lite 数据库演进策略](docs/architecture/lite-database-strategy.md)
- [数据访问层说明（`aether-data`）](crates/aether-data/runtime/README.md)

### 接口文档

- [Provider 接口定义](docs/api/provider-interface-definitions.md)
- [OpenAI WebSocket 模式](docs/api/websocket.md)
- [Embeddings API](docs/api/embeddings.md)
- [Rerank API](docs/api/rerank.md)
- [Codex 官方模型目录（`/codex/models`）](docs/operations/codex-model-catalog.md)

### 运维文档

- [Runtime Redis 运维手册](docs/operations/redis-runtime-runbook.md)
- [TLS 指纹透传说明](docs/operations/tls-fingerprint-capture.md)

数据库与备份说明：

- **PostgreSQL 单节点**：运行时协调使用进程内存，适合个人或小团队部署。
- **PostgreSQL + Redis**：支持多实例运行时状态协调、限流同步与缓存共享。
- **迁移与备份**：Lite 专有表使用 `aether_lite` 独立迁移链，核心 PostgreSQL 迁移与上游保持逐字节一致。Lite 不内置 S3 自动备份或二进制自更新，生产环境建议直接使用 `pg_dump` / 托管数据库快照进行灾备，配置迁移可使用后台交互式 JSON 导出/导入，升级统一通过容器镜像与 `./update.sh` 完成。详情见 [Lite 数据库演进策略](docs/architecture/lite-database-strategy.md)。

## 常用环境变量

| 变量 | 用途 |
| --- | --- |
| `APP_IMAGE` | Docker 镜像及版本，推荐固定到正式版本 |
| `APP_PORT` | HTTP 监听端口，默认 `8084` |
| `JWT_SECRET_KEY` | 登录令牌签名密钥 |
| `ENCRYPTION_KEY` | Provider 凭据等敏感数据的加密密钥 |
| `ADMIN_USERNAME` | 首次启动时创建的管理员用户名 |
| `ADMIN_PASSWORD` | 首次启动时创建的管理员密码 |
| `DB_NAME` / `DB_USER` / `DB_PASSWORD` | PostgreSQL Compose 数据库配置 |
| `REDIS_PASSWORD` | Redis Compose 认证密码 |
| `RUST_LOG` | Rust 日志过滤规则 |
| `CORS_ORIGINS` | 允许访问网关的跨域来源 |

完整配置及说明见 [.env.example](.env.example)。

## 许可证

本项目采用 [Aether 非商业开源许可证](LICENSE)。使用、修改和分发前请阅读许可证全文。
