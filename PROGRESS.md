# PROGRESS

> 当前大阶段：M20 TOTP 与安全中心
> 发布版本：v0.5.1（不创建 v0.5.0 tag；M19 保持冻结）
> 大阶段出口：四个批次全部通过并完成 v0.5.1 发布验证
> 最后更新：2026-12-28

## 批次 A：后端安全内核与契约

- [x] A1 数据库迁移、配置语义与能力字段
- [x] A2 Challenge/验证码原子消费与失败限流
- [x] A3 Setup/Enable/Disable 与 128-bit 恢复码
- [x] A4 登录联合契约、break-glass 审计修复
- [x] A5 后端测试与 OpenAPI/TS 契约回填

## 批次 B：Web `/mfa` 与用户安全中心

- [x] B1 Actions 更新 Web lockfile 与本地二维码依赖
- [x] B2 `/mfa` 页面与登录/OIDC 适配
- [x] B3 `/settings/security` 启用、恢复码、关闭流程
- [x] B4 Web 组件测试、类型检查与构建

## 批次 C：管理员 TOTP 重置入口

- [x] C1 `/admin/security` 路由、导航与权限守卫
- [x] C2 用户搜索、原因校验与重置 API 接入
- [x] C3 管理员入口测试与文档

## 批次 D：部署、v0.5.1 发布与收尾

- [x] D1 生产 Compose TOTP 配置注入
- [x] D2 当前源码栈真实启动与密钥校验
- [x] D3 全链路安全回归
- [x] D4 版本文档与 v0.5.1 发布准备
- [x] D5 创建 v0.5.1 并完成发布后冒烟

## 完成记录

- 2026-12-28：批次 A（A1–A5）完成，PR #9（CI run `52259763520` 两个 job 通过）；后端 TOTP 安全内核、迁移 `0017`、128-bit 恢复码、能力字段、登录联合契约与 OpenAPI/TS schema 已落地，Web/部署待后续批次。
- 2026-12-28：批次 B（B1–B4）完成，PR #10/#11 提供 Actions lockfile 更新流程，PR #12 经 Actions 更新 `qrcode.react` 依赖与 lockfile；`/mfa`、`/settings/security`、本地二维码、一次性恢复码与 Web 组件测试通过（CI run `52265238236`）。
- 2026-12-28：批次 C（C1–C3）完成，PR #12 新增 `/admin/security` 平台管理员路由、用户搜索、原因校验、确认重置与组件测试；管理员/用户/Wiki 文档同步。
- 2026-12-28：D1–D3 完成，PR #13 将 TOTP 配置仅注入生产 API 服务，Release Compose 冒烟补充 TOTP 密钥与 capabilities 断言，增加缺失密钥 API 二进制启动失败测试和非管理员重置页越权测试；CI run `52267620946` 两个 job 通过。
- 2026-12-28：D4 完成，PR #14 同步全部 v0.5.1 版本文档、状态、API/部署/安全/Wiki 与发布说明，版本号统一为 0.5.1；CI run `52269397422` 两个 job 通过。
- 2026-12-28：D5 完成，创建并推送 `v0.5.1` tag；Release workflow run `52270783162` 成功，完成 CLI 三平台归档、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 个 assets）以及单实例 HTTP 与 HTTPS Caddy Compose 冒烟。未创建 `v0.5.0` tag。
<!-- 每完成一个小阶段并验证后，勾选对应复选框并追加一句完成记录；未验证不得勾选。 -->
