# Aether Lite 数据库演进策略

Lite 只支持 PostgreSQL，所有表都在 `public` schema。

## 基线与追加迁移

- `crates/aether-db/migrations/` 从 v0.5.0 的单一基线 `20261211000000_baseline.sql` 开始，记录在 `public._sqlx_migrations`。
- 基线是完整的最终 schema，按领域组织：用户与认证、钱包、供应商与路由、请求与用量、统计、Dashboard、系统，其后是函数与视图、外键和初始数据。
- 发布之后只追加新迁移，不修改已发布的文件。未知迁移版本或 checksum 不一致时拒绝启动。

## 从 v0.3.3 升级

v0.3.3 是基线之前的最后一个发布版本。它的数据库带有旧的迁移历史：85 个核心迁移、1 个 Lite 迁移（`aether_lite` schema）和 7 个数据回填（`schema_backfills`）。

启动时如果检测到完整的 v0.3.3 历史，迁移器会在一个事务内完成以下步骤，然后照常执行后续迁移：

1. 执行 `crates/aether-db/upgrades/v0_3_3.sql`：删除已下线功能的表，把 `admission_policies` 移入 `public`，删除 `aether_lite` schema 和回填记录表。
2. 把迁移历史改写为“已应用基线”。

历史不完整，说明数据库早于 v0.3.3，此时拒绝启动，要求先升级到 v0.3.3。

升级会删除已下线功能的表：支付订单与回调、兑换码、返利与邀请、退款、套餐与权益、代理节点、视频任务等。这些表的数据当前代码已无法读取，但删除不可逆，**升级前请用 `pg_dump` 备份**。

## 备份

Lite 不内置自动备份或恢复工具，生产环境应使用 `pg_dump` 或托管 PostgreSQL 快照。日常配置与用户迁移可使用后台交互式 JSON 导出/导入。

## Admission Policy

系统、用户组、用户及 API Key 的 RPM、并发、每日用量额度保存在 `admission_policies` 的版本化策略文档中。缺少规则表示继承；显式 `0` 表示无限制；多个用户组按授权语义合并，无限制优先，否则取较高额度。Provider 和 Provider Key 的容量保护仍由调度域处理。

## 验收

`crates/aether-db/src/postgres/migrations/tests.rs` 在真实 PostgreSQL 上验证：

- 全新安装与“v0.3.3 数据库升级”得到相同的 schema（表、列、约束、索引、触发器、函数、类型）；
- 升级保留原有数据；
- 不完整的旧历史会被拒绝；
- 重复执行迁移是幂等的。

v0.3.3 的数据库状态以测试固件 `v0_3_3_fixture.sql` 表示。
