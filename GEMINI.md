# GEMINI.md — Luna Dimmer (Antigravity / Gemini CLI Workspace Entry)

> 本文件供 **Google Antigravity CLI (`agy`)** 与 Gemini 系列代理在进入 `E:\LunaDimmer` 时自动加载。
> 完整、跨代理唯一的工程宪法与铁律见根目录 [`AGENTS.md`](./AGENTS.md)；本文件仅保留高频速查与 Antigravity 专属约定，避免重复膨胀上下文预算。

---

## 快速定位

- **产品**：Luna Dimmer `v1.0.2`（Windows 10 22H2+ / Windows 11，免安装单文件便携版，根目录 `LunaDimmer.exe`）
- **技术栈**：Rust (2021, `windows 0.58`) + Tauri 2 + React 19 + TypeScript + Vite 6 + Win32 原生 API
- **数据目录**：`%APPDATA%\LunaDimmer\`（配置、会话快照、Gamma 备份、`clean_exit.flag` 与日志）
- **命名规范**：统一使用 `LunaDimmer` / `Luna Dimmer` / `luna-dimmer`，不要重新引入 `LunaDimmerV2`

## 必读规范入口

在修改任何代码、脚本或配置前，请先遵循 [`AGENTS.md`](./AGENTS.md) 中的全部条款，核心底线如下：

1. **五层退出必还原**：任何异常/崩溃/关机/强杀/更新场景，屏幕亮度与 Gamma LUT 必须可还原；还原顺序为「`<1ms` Gamma 快速归位 → 有界等待遮罩退出 → 按设备身份还原背光 → Gamma 兜底重试」。
2. **60fps 零卡顿**：GUI / WebView 主线程禁止同步磁盘、网络或 DDC/CI I/O；硬件与 Gamma 写入走 `40ms` 合并节流；窗口常驻预热仅 `show()` / `hide()`。
3. **IPC 与静态门禁**：`commands.rs`、`main.rs`、`apps/desktop/src/tauriBridge.ts` 保持 1:1 一致；中英文 `packages/luna-i18n/src/locales/*.json` 键集严格对称；禁止遗留 `todo!()` / `unimplemented!()` / `TO DO` / `FIX ME`。
4. **单文件与兼容性**：使用 `RtlGetVersion`（不用 `GetVersionExW`）、禁用 `wmic`、保留 `+crt-static` 与 `@supports not (backdrop-filter: blur(1px))` 实底降级；`.bat` 保持纯 ASCII + CRLF。
5. **版本真源一致**：`version.json`、`Cargo.toml`、`package.json`、`packages/*/package.json`、`apps/*/package.json`、`tauri.conf.json`、`updater.rs`、`tauriBridge.ts`、`webBridge.ts` 与 `apps/web/index.html` 必须同步为 `1.0.0`（发版时更新 `version.json` 的真实 `file_size` 与 `sha256`）。
6. **路径保护**：保持根目录 `index.html`、`web/`、`assets/` 的相对路径不变。

## 关键目录速查

- `crates/`：`luna-domain`、`luna-win32`、`luna-session`、`luna-overlay`、`luna-crash-guard`、`luna-app`
- `packages/`：`luna-tokens`、`luna-i18n`、`luna-ui`
- `apps/`：`desktop`（Tauri 壳）、`web`（交互式官网模拟器）
- `scripts/feedback_worker/`：Cloudflare Worker + Resend 反馈转发服务

## Antigravity 工作流与安全纪律

- **Git**：未经用户明确要求，严禁执行 `git commit`、`git push`、`git tag` 或创建 PR；禁止暂存 `target/`、`dist/`、`node_modules/`、`crates/luna-app/gen/schemas/`、`*.exe`、`*.zip`、`*.sha256`、`*.log` 等产物。
- **测试与屏幕隐私**：未经用户明确要求，不新建或保留测试文件，不自动运行测试套件；**严禁主动打开浏览器或启动 GUI 应用**（含 `LunaDimmer.exe`），仅使用无界面终端命令做静态校验。
- **常用无界面命令**：
  - `npm run typecheck`
  - `npm run build:desktop-ui` / `npm run build:web`
  - `cargo check --workspace` / `cargo clippy --workspace --all-targets`
  - `build_exe.bat nopause`（输出根目录 `LunaDimmer.exe`）
