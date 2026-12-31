# Luna Dimmer v1.0

Luna Dimmer 是 Windows 10/11 本地护眼调光工具的 Rust + Tauri 2 原生重构。桌面端与交互式官网共用 `@luna/ui`、`@luna/tokens` 与 `@luna/i18n`，配置统一存储在 `%APPDATA%\LunaDimmer\`。

## 已落地能力

- 双轨调光：物理背光、原生分层遮罩，以及 `0.80`/`0.82` 安全可视底限。
- 逐屏 ICC 基线 Gamma 缩放、普朗克色温、GDI 蓝通道 `0.35` 与绿通道 `0.65` 保护。
- 五层退出/崩溃必还原：进程内信号与 panic hook、会话快照、内置 `--crash-guard` 自守护模式、逐屏 Gamma 备份，以及更新重启前强制还原。
- 原生 Win32 分层穿透遮罩：99.5% 纯黑挂机、1.5 秒 OutCubic 苏醒、100px 微光聚光灯，不经 WebView。
- 11 锚点余弦昼夜节律、手动调整后 60 分钟让权、关闭节律后恢复手动配置。
- 20-20-20 护眼提醒、色准应用豁免、多屏作用域、全局热键与开机自启。
- 446×576 主面板、705×590 设置中心、无蓝线/无复制按钮的赞赏便签、SHA-256 PoW 反馈与安全更新器。
- 桌面端与官网共享三态主题、双语字典和全套 React 组件，官网额外提供实时光学遥测 Gamma Canvas。

## 环境

- Windows 10 22H2 或更新版本。
- Node.js 20+（本仓库在 Node.js 24 上校验）。
- Rust stable（Rust 2021，`windows 0.58`）。
- Microsoft Edge WebView2 Runtime。

未安装 Rust 时可使用 Windows 官方 `winget` 包管理器一次安装：

```powershell
winget install --id Rustlang.Rustup -Exact
rustup default stable
```

安装后重新打开终端，并确认：

```powershell
cargo --version
rustc --version
```

## 安装依赖（含目录移动/改名后修复）

```powershell
cd E:\LunaDimmer
npm install
```

> **若移动或重命名了仓库目录**：Windows 下 `node_modules\@luna\*` 的 Junction 软链接可能仍指向旧路径（会导致 `tsc` 报找不到 `@luna/ui` / `@luna/i18n`）。在仓库根目录重新执行一次即可修复：
>
> ```powershell
> npm install --prefer-offline --no-audit --no-fund
> ```

## 本地运行桌面端

方式一：直接双击 `start_dev.bat` 一键启动前端开发服务器与桌面宿主（退出时请正常关闭应用窗口/托盘，避免强关控制台窗口导致 1420 端口上的 Vite 子进程残留）。

方式二：使用两个终端手动启动。第一个终端启动 Tauri 前端开发服务器：

```powershell
npm run dev:desktop
```

第二个终端启动桌面宿主（单文件内置 `--crash-guard` 自守护，无需单独编译守护进程）：

```powershell
cargo run -p luna-app
```

## 本地运行官网模拟器

```powershell
npm run dev:web
```

官网使用独立的 `WebSimulatorBridge`，不会访问本机硬件或修改系统设置；下载按钮只跳转到 GitHub Releases。

## 本地静态校验步骤

```powershell
npm run typecheck
npm run build:desktop-ui
npm run build:web
cargo check --workspace
cargo clippy --workspace --all-targets
```

## 打包正式单文件便携 EXE 步骤

1. **先退出正在运行的 `LunaDimmer.exe`**（避免覆盖根目录 `LunaDimmer.exe` 时提示文件被占用）。
2. 双击 `build_exe.bat`，或在终端执行：
   ```powershell
   build_exe.bat nopause
   ```
   脚本会调用 `scripts/build_exe.ps1` 展示实时进度动画、自动开启 `+crt-static`、预检运行占用与工作区软链接，编译内嵌前端 UI 与 `--crash-guard` 自守护的单文件可执行文件并复制到仓库根目录 `LunaDimmer.exe`，最后打印体积与 `SHA256`。
3. 确认产物符合发布要求：
   - 位于仓库根目录 `LunaDimmer.exe`（由 `target\release\LunaDimmer.exe` 复制而来），无需任何伴生 `.exe` 或安装器。
   - 体积 `<= 12 MB`。
4. 将打印出的 `file_size`、`sha256`、`published_at` 与 `release_date` 同步写入 `version.json`（务必保存为 UTF-8 无 BOM JSON）。

GitHub Actions 的发布流程（`.github/workflows/release.yml`）在推送 `v*` 标签后会自动执行同样校验并上传便携 zip、裸 `LunaDimmer.exe`、`*.sha256` 与 `version.json`。

## 版本更新与 Git 提交流程

1. **同步全部版本真源**（当前为 `1.0.0`）：
   - `version.json`
   - `Cargo.toml`（`[workspace.package].version`）
   - `package.json`、`packages/*/package.json`、`apps/*/package.json`
   - `crates/luna-app/tauri.conf.json`
   - `crates/luna-app/src/updater.rs`（`CURRENT_VERSION`）
   - `apps/desktop/src/tauriBridge.ts`、`apps/web/src/webBridge.ts`、`apps/web/index.html`
2. **执行校验并重新打包**，把最新 `file_size`、`sha256` 与日期写入 `version.json`。
3. **核查暂存范围（严禁提交编译产物）**：
   - 运行 `git status` 确认不包含 `target/`、`dist/`、`apps/*/dist/`、`node_modules/`、`crates/luna-app/gen/schemas/`、`*.exe`、`*.zip`、`*.sha256`、`*.pdb`、日志与 `.env` 等文件。
   - 只暂存当前项目源码、资源、配置与文档，人工确认无误后再执行 `git commit` / `git tag` / `git push`。
4. **线上更新源提醒**：若仓库最新 GitHub Release 标签高于当前本地版本号，应用启动检查更新时会提示有新版本，发版时请确保 Release 标签与 `version.json` 一致。

## Antigravity CLI 与 AI 协作规范初始化

1. 在仓库根目录保留双文档分工：
   - `AGENTS.md`：跨代理唯一工程宪法（架构地图、安全铁律、CI 门禁、SOP）。
   - `GEMINI.md`：Antigravity CLI (`agy`) / Gemini 自动加载的精炼入口（指向 `AGENTS.md`，避免重复占用上下文预算）。
2. 如需在交互式 Antigravity CLI 中体验初始化，可在仓库根目录执行 `agy` 后输入 `/init`（`agy` 无非交互式 `init` 子命令）；更新规则时优先只改 `AGENTS.md`，保持 `GEMINI.md` 同步精炼。

## 远程仓库与在线服务

| 服务 | 地址 | 说明 |
| :--- | :--- | :--- |
| GitHub 仓库 | `https://github.com/Fugui-Dai/LunaDimmer` | 源码托管、`Releases` 发布与 `release.yml` 自动打包。 |
| Cloudflare Pages | `https://lunadimmer.pages.dev/` | 静态官网（`index.html`、`web/`、`assets/`）及更新检查第一源 `version.json`。**删仓重建 GitHub 仓库后，需在 Cloudflare Pages 后台重新绑定仓库并触发一次部署。** |
| Cloudflare Worker | `https://lunadimmer-feedback.daifg1015.workers.dev` | 独立邮件反馈转发服务（`/api/challenge`、`/api/feedback` → Resend）。不依赖 Pages 或 GitHub 仓库名，**无需改动或重部署**。 |

## 数据、日志与故障排查

- `%APPDATA%\LunaDimmer\config.json`：用户偏好与运行时覆盖（原子写入，自动维护 `.bak`）。
- `%APPDATA%\LunaDimmer\active_session.json`：活动会话硬件亮度和逐屏基线。
- `%APPDATA%\LunaDimmer\crash_gamma_backup.json`：逐屏原始 Gamma LUT 备份。
- `%APPDATA%\LunaDimmer\clean_exit.flag`：仅在还原确认成功后写入（含 PID）。
- `%APPDATA%\LunaDimmer\crash_guard.log`：崩溃守护恢复日志。
- `%APPDATA%\LunaDimmer\logs\luna_runtime.log`：宿主运行日志。
- `%APPDATA%\LunaDimmer\update_error.log`：更新校验或替换失败日志。

排查建议：
- 若退出/异常终止后屏幕未恢复，可重启一次 `LunaDimmer.exe` 或查看 `crash_guard.log` 与 `luna_runtime.log`；请勿在未恢复前手动删除 `active_session.json` 与 `crash_gamma_backup.json`。
- 若根目录 `LunaDimmer.exe` 打包失败提示无法复制，请先从系统托盘正常退出旧进程再重试。
- 若使用 `start_dev.bat` 后 1420 端口被占，结束残留的 `LunaDimmer-Vite` 窗口/进程树后再启动。

## 工程结构

```text
crates/luna-domain       纯领域算法、配置、节律、护眼与 Gamma 数学
crates/luna-win32        Win32 显示、Gamma、系统感知、热键与消息泵
crates/luna-session      调光引擎、会话快照与退出还原
crates/luna-overlay      原生分层遮罩与聚光灯
crates/luna-crash-guard  内置阻塞式崩溃守护库（编入 LunaDimmer.exe --crash-guard）
crates/luna-app          Tauri 2 状态、IPC、更新器与诊断
packages/luna-tokens     三态设计令牌唯一真源
packages/luna-i18n       中英文双语真源
packages/luna-ui         桌面与官网共享组件库
apps/desktop             Tauri 桌面桥接与独立预热窗口
apps/web                 官网模拟器与 Gamma 遥测
```

工程规范与 AI 协作准则见 [`AGENTS.md`](AGENTS.md) 与 [`GEMINI.md`](GEMINI.md)。
