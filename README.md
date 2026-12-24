# 财易开 CaiYiKai

威森科技出品的跨平台进销存应用：原生壳只编译一次，界面走云端热更新；本地 SQLite 离线可用，断网照常开单。

面向批发零售门店：大字号、高易读性，桌面端与手机端双比例适配。

## 功能

- **快速开单**：选货、数量直输、组合套餐、AI 语音开单（OpenAI 兼容接口，如火山方舟 DeepSeek；解析结果先确认再入账，绝不直接写库）
- **商品库**：新增/详情/修改弹窗、多规格商品（各规格独立价格与库存）、搜索、批量修改/删除、批量导入（粘贴文本 / CSV / XLSX，预览去重）、货号与条码顺序自动生成、行内快速改价
- **客户管理**：客户档案、桌面端多标签页
- **单据与分析**：销售单列表（时间/客户/收款状态筛选）、收款方式与已收/未收/结清状态、补收款、审核、作废（红冲）、删除；分析图条形/折线/扇形切换，按今天/昨天/本月/今年统计分类与细项排行
- **库存盘点、组合套餐**
- **打印中心**：免驱打印模板、自由标签设计器（ESC/P、ESC/POS、TSPL）、箱面标签
- **桌面端**：左侧导航 + 顶部多标签页；**手机端**：底部导航、侧滑返回
- **设置密码门**：AI 出单配置与云端热更新配置藏在「我的 → 设置」后，默认密码 `123456`，进设置后请立即改掉
- **危险操作二次确认**：删除/作废/回滚等统一确认，高危操作需输入文字确认

## 架构

```
apps/desktop-mobile/src-tauri/   Tauri 2.0 原生壳（Windows / Android）
shell/index.html                 壳引导页：启动时拉云端界面，失败回退内置界面
shell/fallback_ui.html           内置界面（必须与 ui/index.html 字节一致）
ui/index.html                    界面源文件（云端热更新发布的就是它）
crates/erp-core/                 Rust 核心：SQLite WAL、打印指令、标签编译、ESP32 队列
crates/erp-server/               Rust Axum 服务：进销存 API + 热更新接口（:8787）
agent_sdk/                       零依赖 Python SDK
firmware/esp32_dotmatrix/        ESP32 远程针式打印机固件
.github/workflows/release.yml    GitHub Actions 双端云编译
```

## 构建

### 方式一：GitHub Actions 云编译（推荐）

推送 `v*` 标签（如 `v1.0.0`）或在 Actions 页手动运行「自动打包 Windows 安装包与安卓 APK」，产出 Windows NSIS 安装包与 Android APK。图标在流水线里现场生成。

> Android APK 为未签名产物，发布前请用自己的签名密钥签名；后续升级必须使用同一把密钥。

### 方式二：本地构建

需要 Rust 工具链与 Tauri 2.0 依赖（见 Tauri 官方文档）。Windows 版须在 Windows 上构建。

```bash
cargo build --release            # 核心库与服务端
# 桌面/移动壳：进入 apps/desktop-mobile 后用 cargo tauri build
```

### 服务端（可选，热更新与云端 API）

```bash
cp .env.example .env             # 填入你自己的配置，切勿提交 .env
docker compose up -d             # 8787 端口
```

## 云端热更新

壳启动时请求 `<云端地址>/api/v1/ui/version`，有新版则下载 `<云端地址>/` 的界面 HTML 并缓存，失败自动回退内置界面（`shell/fallback_ui.html`）。改界面不用重新编译壳子：

1. 修改 `ui/index.html`，并同步复制到 `shell/fallback_ui.html`（两者必须字节一致，下次编译壳子时内置界面才是最新的）；
2. 把新界面 POST 到服务端的 `/api/v1/ui/hot-update`（或在 App「我的 → 设置 → 全云端热更新」里选文件上传）；
3. 客户端重启即拉新界面。「我的」页顶部横幅显示当前界面版本号。

**部署你自己的热更新服务时注意：**

- 源码里的云端地址是占位符 `http://your-cloud-server.example.com/YOUR_CLOUD_SECRET`，请换成你自己的服务器地址与密钥路径；占位符状态下不会发起任何请求，App 使用内置界面。
- 热更新接口能覆盖客户端界面，务必做鉴权（例如把密钥放在路径前缀里、或加请求头校验），不要把无鉴权的上传接口暴露在公网。
- 客户端到服务器建议走 HTTPS；若用 HTTP 明文，Android 壳需放行 cleartext（`gen/android/app/build.gradle.kts` 的 `manifestPlaceholders["usesCleartextTraffic"]` 设为 `"true"`），且 AI 接口密钥等敏感信息会明文经过这一段，生产环境请用域名 + HTTPS 反代。

## AI 语音开单配置

「我的 → 设置（输密码）→ AI 出单配置」填 OpenAI 兼容接口地址、模型名与密钥，密钥只存本机。注意：部分上游（如火山方舟）响应不带 CORS 头，WebView 直连会被拦，需要经自己的服务端转发（`POST /api/v1/ai/chat`）。

## 许可

[MIT](LICENSE) © 威森科技
