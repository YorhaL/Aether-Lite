# 2026-11-05 上游同步任务

## 基线与授权

- Lite 基线：`7116af3b3`；上游目标：`0eb3233903ec74806a7046669115d69eea54bce8`（origin/upstream）。
- 用户确认：SQLite 尚未使用，随上游删除；保留 Lite 产品边界，吸收通用修复；数据库历史迁移、统计和调度按功能拆分处理。
- 工作分支：`codex/merge-upstream-20261105`。不推送、不发布、不访问生产数据库。
- 目标包含 453 个上游提交（323 个非合并提交）。合并前模拟报告 1,051 个冲突路径。

## 合并原则

保留内部 API 分发、自定义 Provider、同格式透传、独立 Admission Policy、标准 Realtime/Responses WebSocket、内部额度管理、用户统计增强、Lite 品牌和发布流程。保留未签名身份头拒绝、持久化重试风暴防护、流式故障转移等已有修复的行为及回归测试。

排除商业支付/套餐/返利、Provider OAuth/号池、供应商伪装、跨格式转换、Tunnel/代理编排、视频/Gemini Files、外部推送、VSCodex。数据库兼容结构不等于恢复对应业务。

## 执行清单

- [x] 检查干净工作区、固定目标提交、建立工作分支及任务文档。
- [x] 更新产品和数据库策略：仅 PostgreSQL，删除 SQLite 驱动、迁移、配置、部署入口及测试。
- [x] 同步 PostgreSQL 核心迁移和 schema。审查 baseline 与 routing repair 两份历史文件差异；只兼容明确核验的旧 checksum，不笼统忽略未知差异；新增迁移原样同步。保留 Lite 扩展迁移链及 Admission Policy。
- [x] 吸收安全、日志脱敏、流式预读/首字节/取消结算、HTTP/WS 传输、并发和高负载改进，剥离删除领域依赖。
- [x] 吸收路由作用域、模型名称隔离、固定顺序修复；调度组与复合商业计费拆分。
- [x] 吸收审计体限制、完整捕获、递归保护、清理优化；健康时间轴和历史统计修复。
- [x] 吸收内部额度批量调整幂等、扣减下限及跨标签页协调。
- [x] 融合统计聚合优化与 Lite 排行榜联动、用户组展示、模型占比、用户对比；保留流控策略视图。
- [x] 同步保留页面所需前端组件重构和国际化，剔除删除领域入口和文案。
- [x] 检查部署、依赖与 Lite 发布身份，完成正式合并提交。

## 验收

- [x] 无合并标记或未解决索引项；上游目标为最终提交祖先。
- [x] `cargo fmt --all --check`。
- [x] Rust workspace 编译、clippy 和相关测试；数据库升级测试覆盖既有 checksum、新数据库及 Lite 扩展链。
- [x] 前端类型检查、lint、测试及生产构建。
- [x] 静态检查不存在 SQLite 支持、删除领域路由/模块或依赖回流。
- [x] 核心迁移逐字节核对；未知历史 checksum 拒绝；新旧数据库升级语义明确。
- [x] 回归 Admission Policy、Realtime/Responses WebSocket、鉴权、流式故障转移、统计和额度幂等。

## 执行记录

实施与验收完成。合并目标固定为上文的上游提交；详细验证如下。

### 取舍与补充修复

- PostgreSQL：删除 SQLite 运行时、适配器、迁移和部署入口。核心迁移共 84 份与目标上游逐字节一致；只接受两份已核验历史迁移的指定旧 checksum，未知修改仍拒绝。Lite Admission Policy 及额度批量幂等数据保留独立 schema/迁移链。Cargo.lock 中 SQLx 元数据仍列出可选 SQLite 包，实际依赖图没有启用 SQLite 驱动。
- 通用修复：吸收鉴权及密钥绑定、日志脱敏、HTTP/WS 传输、流式预读与取消结算、调度顺序、审计和统计聚合优化；保持同格式透传和标准 Realtime/Responses WebSocket。
- 流控与导入：导入回滚采用独立策略的条件恢复，避免覆盖并发修改；用户密钥的锁定检查、基本字段、分组选择与策略更新进入同一 PostgreSQL 事务。修正用户/独立密钥更新和钱包筛选 SQL 的参数错位。
- 内部额度：批量扣减不低于零，按实际扣减记账，同一幂等请求并发或重试不会重复扣减；终态不能被迟到失败覆盖。统计只展示内部余额，删除充值、赠送余额、支付明细和相关查询。
- 前端：保留 Lite 国际化、用户组标识、模型占比和排行榜对比；接入保留功能所需组件重构，删除号池、返利、视频、VSCodex 等界面和接口残留。
- 部署：保留 `ghcr.io/yorhal/aether-lite` 与原有标签规则；吸收基础镜像与 GitHub Actions 的不可变引用。更新脚本仅重建 app（`--no-deps`）。上游二进制/Tunnel 安装器专用测试不适用于 Lite，替换为实际 Compose 安装/更新测试。

### 已核验

- 84 份核心 SQL 字节比较通过。
- Lite 部署测试通过：两种 PostgreSQL 模式、私密配置权限、不覆盖既有配置、prepare 不重启、只更新 app、启动失败向上传递、镜像与 Actions 固定引用。
- 前端：1,576 项测试通过；`npm run type-check`、`npm run lint` 和 `npm run build` 通过。构建仍有既有的大 bundle 提示，无构建错误。
- Rust：`cargo test --workspace --no-fail-fast -- --test-threads=4` 通过，2,642 项成功、0 失败（含 987 项网关单元测试、61 项架构检查、174 项数据运行时测试）。运行时迁移测试启用了本机 PostgreSQL 工具及 `AETHER_REQUIRE_LOCAL_POSTGRES_TESTS=true`。
- `cargo fmt --all --check` 和 `cargo clippy --workspace --all-targets -- -D warnings` 通过。
- 20 项标记为 ignored 的 PostgreSQL 适配器集成测试在临时数据库中单独执行并通过，覆盖统计、用量结算、事务超时、候选元数据及审计保留。
- 工作区默认跳过 24 项专用测试；上述 20 项已补跑，导入凭证保留/失效回归亦单独执行通过，额外真实数据库回归合计 21 项。两项测试数据库进程生命周期探针及 Redis 大窗口性能基线不作为本次业务合并验收项。
- 无未解决索引项、无合并标记。三个上游生成的 schema 文件保留了原样的文件末尾空行（`git diff --check` 的 blank-at-eof 提示），不修改生成结果。

### 环境与限制

验证使用本机临时 PostgreSQL 17 测试实例，不连接生产库。本机没有 Docker daemon，因此容器镜像启动和多架构镜像构建留给 CI；安装/更新行为通过隔离目录和 Docker 命令替身验证。未推送、未发布。

### 合并交付

在 `codex/merge-upstream-20261105` 创建正式双亲合并提交，上游目标作为父提交保留完整祖先关系。仅在本地提交，不推送、不部署。
