# Luna Dimmer 反馈转发服务部署指南（Cloudflare Worker + Resend → QQ 邮箱）

本目录是客户端反馈转发服务的部署说明与源码备份，使用 `/api/challenge`
和 `/api/feedback` 契约；桌面端后端发送 `snake_case` 诊断字段、真实 Windows 版本和
`LunaDimmer/<version> (Windows)` User-Agent。

客户端默认对接：`https://lunadimmer-feedback.daifg1015.workers.dev/api/feedback`。

## 5 分钟网页部署（无需命令行）

### 第 1 步：获取免费 Resend API Key
1. 打开 <https://resend.com/>，**务必使用 `1115406747@qq.com` 注册并验证邮箱**。
   > 重要：Resend 免费测试发件人 `onboarding@resend.dev` **只能发送给 Resend 注册账号本人邮箱**；如果你用别的邮箱注册，必须验证自己的域名并设置 `FROM_EMAIL`。
2. 登录后进入 **API Keys → Create API Key**，权限选 `Sending access`，复制生成的 `re_...` 密钥。

### 第 2 步：在 Cloudflare 创建 Worker
1. 登录 Cloudflare Dashboard → **Workers & Pages** → **Create application** → **Create Worker**。
2. 名称填写 **`lunadimmer-feedback`**（这样地址就会是 `https://lunadimmer-feedback.daifg1015.workers.dev`），点击 **Deploy**。
3. 点击 **Edit code**，全选清空默认代码，把本目录的 [`worker.js`](worker.js) 完整粘贴进去，点击右上角 **Deploy**。

### 第 3 步：配置密钥（Secret，不暴露在 exe 里）
1. 回到该 Worker 页面 → **Settings → Variables and Secrets**。
2. 点击 **Add** → 类型选 **Secret**：
   - Name: `RESEND_API_KEY`
   - Value: 粘贴第 1 步的 `re_...` 密钥
3. 点击 **Deploy / Save**（如想换收件邮箱，再添加一个变量 `TO_EMAIL`）。

### 第 4 步：验证是否生效
- 浏览器访问：`https://lunadimmer-feedback.daifg1015.workers.dev/health`
  - 返回 `{"ok":true,"service":"lunadimmer-feedback"}` 即部署成功。
- 之后在 Luna Dimmer 的「问题反馈」里提交一条消息，收件邮箱应收到排版后的邮件。

桌面端端点位于 `packages/luna-ui/src/dialogs/FeedbackDialog.tsx` 与
`crates/luna-app/src/commands.rs`，部署域名变化时需同步更新两处。
