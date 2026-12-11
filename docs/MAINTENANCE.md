# Aether Lite 维护规则

## 定位

Aether Lite 是独立项目。它源自 [fawney19/Aether](https://github.com/fawney19/Aether)，但已在路由、数据层、用量运行时与前端结构上完全分叉。上游只作参考，永不 `git merge`。

## 上游审阅

- **时机：** 上游发版时，或每月一次。
- **方法：** 本地远端 `upstream` 指向上游仓库，用 `git fetch upstream` 后逐个审阅新提交。
- **记录：** 审阅到的位置和每个相关提交的处理结果，记在 [`upstream-sync.md`](./upstream-sync.md)，结果取“已移植 / 不适用 / 不采纳”之一并写明原因。
- **范围：**
  - 安全修复：必须评估，适用即移植。
  - 协议转换、供应商适配、SSE 解析、token 与费用计算等核心逻辑的缺陷修复：适用即移植。
  - 新功能：默认不跟，逐个决定。
- **方式：** 只按意图移植。先弄清上游修复的问题（什么输入出错、正确行为是什么），再在本项目架构内重新实现。不复制上游代码，也不为便于移植而迁就上游的模块结构。
- **测试：** 每个移植必须附带覆盖该场景的行为测试；上游的抓包样本、协议示例等测试数据可直接借用。

## 版本与数据库

- 版本号独立于上游。v0.3.3 之后的下一个发布版本是 v0.5.0，跳过 v0.4。
- 已发布版本的迁移只追加、不修改。
- 每个版本都必须能从上一个已发布版本（目前为 v0.3.3）无损升级；更早的版本需先升级到 v0.3.3。

## 开发与发布

- 每个版本：本地门禁全绿 → 推送 `master` → Rust CI（真实 PostgreSQL）全绿 → 打 tag。
- Rust 门禁：
  - `cargo fmt --all -- --check`
  - `cargo metadata --locked`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`（需启用 PostgreSQL 测试）
- 前端门禁：
  - `vue-tsc -b --force`
  - `eslint . --max-warnings=0`
  - `npm run test:run`
  - `npm run build`
- 不在生产代码中新增 `unwrap` / `expect` / `panic!`；不降级计费幂等、认证与权限边界、审计、脱敏。
- 结构性改动串行进行，不开并行工作树；完成后清理构建缓存与临时文件。
