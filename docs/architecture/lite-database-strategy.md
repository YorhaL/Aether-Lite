# Aether Lite 数据库演进策略

Lite 仅支持 PostgreSQL（当前已同步至上游 `ae2b9c9a2`，上游同样已移除 SQLite）。不保留 SQLite、MySQL/MariaDB 驱动、迁移、配置或旧 Python/Alembic 运行时，也不提供 SQLite 数据迁移工具。

## 两条迁移链

核心迁移来自主版本，使用原目录（`crates/aether-data/adapters/postgres/migrations/`，当前共 84 份 SQL）和 `public._sqlx_migrations`，新增 SQL 与选定上游逐字节一致。被删除业务的历史表结构可以保留，业务代码不得重新暴露或依赖其功能。Lite 私有数据使用 `aether_lite` schema、独立迁移目录（`crates/aether-data/runtime/migrations/lite/postgres/`）和 `aether_lite._aether_lite_migrations` 记录，不修改核心表，不复用核心迁移版本。

应用先完成核心迁移，再执行 Lite 迁移；任一阶段失败都中止启动。Lite 不内置 S3 自动备份或恢复工具，生产环境应直接使用 `pg_dump` 或托管 PostgreSQL 快照，并确保同时覆盖核心 `public` schema 与 `aether_lite` schema；日常配置与用户迁移可使用后台交互式 JSON 导出/导入。

## 历史 checksum 的例外

原则上已发布迁移不可改写。本次上游改写了两份已有文件：`20260403000000_baseline.sql`（保留迁移器超时、扩大 proxy_password 类型）和 `20260528010000_repair_missing_routing_profiles.sql`（仅增加末尾换行）。为保持上游当前 SQL 一致并让已有 Lite 数据库可升级，迁移器只接受 Lite 基线 `7116af3b3` 对应的两组 SHA-384 旧值；记录仍保留原 checksum，不重新执行已应用迁移，不笼统忽略 checksum 差异。

旧 baseline 的字段类型变更由上游新增的 `20260827040000_expand_proxy_password_ciphertext.sql` 补齐。超时设置是执行期行为，由新版迁移器控制。未知 checksum 或未知迁移版本必须拒绝启动。其他历史版本需先核验 SQL 与迁移语义，再显式增加别名和回归测试，禁止通过更改数据库迁移记录绕过校验。

## Lite Admission Policy

系统、用户组、用户及 API Key 的 RPM、并发、每日用量额度保存在 `aether_lite.admission_policies` 的版本化策略文档中。核心流控字段只作为兼容结构保留，Lite 不读取、写入、迁移或回退到这些值。

缺少规则表示继承；显式 `0` 表示无限制；多个用户组按授权语义合并，无限制优先，否则取较高额度。Provider 和 Provider Key 的容量保护仍由调度域处理。

## 验收

每次升级验证：新库初始化、旧库逐版本升级、已知/未知 checksum、迁移超时与失败恢复、Lite 独立记录和备份恢复。核心 SQL 与固定上游逐字节核对。任何 Lite 私有表结构变更进入 Lite 独立迁移链。
