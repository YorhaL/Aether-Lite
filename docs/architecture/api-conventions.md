# 管理端与用户端 HTTP API 约定

适用于前端与网关之间的 `/api/*` 接口。AI 代理接口（`/v1/*`、`/v1beta/*`）遵循各家协议，不在此列。

## 路径

| 前缀 | 调用方 | 认证 |
|---|---|---|
| `/api/admin/...` | 管理后台、管理令牌 | 管理员会话或管理令牌，按 `admin:<scope>:<read\|write\|admin>` 授权 |
| `/api/me/...` | 已登录用户自己的资源 | 用户会话 |
| `/api/public/...` | 未登录也可访问 | 无 |
| `/api/auth/...` | 登录、注册、刷新会话 | 按接口 |

资源用复数名词，例如 `/api/admin/announcements/{id}`。路径不带尾斜杠，也不提供带尾斜杠的别名。不属于增删改查的动作用子路径表示，例如 `POST /api/me/announcements/read-all`。

## 方法与响应

| 操作 | 方法 | 成功响应 |
|---|---|---|
| 列表 | `GET` | `200`，返回 `{ items, total, ... }` |
| 详情 | `GET` | `200`，返回资源 |
| 创建 | `POST` | `201`，返回创建后的资源 |
| 修改 | `PATCH` | `200`，返回修改后的资源；请求体里没有出现的字段保持不变 |
| 删除 | `DELETE` | `204`，无响应体 |
| 动作 | `POST` | `204`，或返回动作的结果 |

列表用 `?limit=&offset=` 分页：`limit` 为 1–200，默认 20；`offset` 不小于 0。网关侧统一使用 `api::http::Paging`。

响应不附带 `message` 之类的提示文案，界面文案由前端决定。

## 错误

所有错误都是 `{ "detail": "<说明>" }`，状态码表示类别：`400` 参数错误、`401` 未登录、`403` 无权限、`404` 不存在、`409` 冲突、`503` 依赖不可用。

## 类型

- 请求和响应的结构只在 Rust 中定义，并通过 `ts-rs` 生成 TypeScript 类型到 `frontend/src/api/types/`，前端不再手写这些类型。
- 时间统一为 RFC 3339 字符串。
- 可为空的字段输出 `null`，不省略。
- 生成文件和 Rust 定义不一致时，`cargo test` 会失败。重新生成的命令是 `AETHER_UPDATE_API_TYPES=1 cargo test -p aether-gateway api_types`。
