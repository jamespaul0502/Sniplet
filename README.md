<div align="center">
  <img src="src-tauri/icons/icon.png" alt="Sniplet Logo" width="88" height="88" />
  <h1>Sniplet</h1>
  <p>
    <strong>轻量、高颜值、原生级体验的 Windows 桌面截图工具</strong><br />
    基于 Tauri v2 · Rust · Vue 3 · TypeScript 构建，集区域截图、交互标注、滚动长截图、置顶贴图与历史管理于一体
  </p>

  <p>
    <strong>简体中文</strong> · <a href="./README.en.md">English</a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20(x64)-0078D6?style=flat-square&logo=windows&logoColor=white" alt="Windows 10/11" />
    <img src="https://img.shields.io/badge/Tauri-v2-24C8DB?style=flat-square&logo=tauri&logoColor=white" alt="Tauri v2" />
    <img src="https://img.shields.io/badge/Rust-2021-DEA584?style=flat-square&logo=rust&logoColor=black" alt="Rust" />
    <img src="https://img.shields.io/badge/Vue-3.5-4FC08D?style=flat-square&logo=vuedotjs&logoColor=white" alt="Vue 3" />
    <img src="https://img.shields.io/badge/TypeScript-5.7-3178C6?style=flat-square&logo=typescript&logoColor=white" alt="TypeScript" />
    <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-green?style=flat-square" alt="MIT License" /></a>
  </p>
</div>

---

## 简介

**Sniplet** 是一款面向 Windows 10 / 11 的现代化桌面截图与标注工具（体验类似 Snipaste 与微信截图）。它采用 **Rust + Win32 原生能力** 保证低内存占用与毫秒级响应，并在前端以 **Apple Liquid Glass（液态玻璃）** 视觉语言打造全应用一致的深浅双主题交互体验。

无论是日常快速框选标注、屏幕置顶贴图对照、长网页/文档自动滚动拼接，还是从历史板批量复制与二次编辑，Sniplet 都能以克制、顺手的方式一步到位。

---

## 界面预览

### 截图选区与双层标注工具栏

支持自由选区、智能窗口吸附与 8 向控制点微调；集成矩形、箭头、画笔、文字、马赛克与模糊 6 种标注工具，搭配 Apple Liquid Glass 图标优先双层悬浮工具栏。

<p align="center">
  <img src="docs/screenshots/overlay-annotate.png" alt="截图选区与双层标注工具栏" width="100%" />
</p>

### 历史记录板（浅色 / 深色双主题）

一体化吸顶磨砂单行顶栏，支持按截图来源筛选、原地批量复制/删除，以及跟随系统 / 浅色 / 深色主题跨窗口实时同步。

| 浅色主题（Light Mode） | 深色主题（Dark Mode） |
| :---: | :---: |
| ![历史记录板浅色模式](docs/screenshots/history-light.png) | ![历史记录板深色模式](docs/screenshots/history-dark.png) |

### 独立预览标注一体窗 & 偏好设置中心

| 独立预览与标注窗口（支持画布缩放与抓手拖动） | 偏好设置中心（快捷键录制、目录迁移与主题切换） |
| :---: | :---: |
| ![独立预览与标注窗口](docs/screenshots/preview-annotate.png) | ![偏好设置中心](docs/screenshots/settings.png) |

---

## 核心特性

### 1. 极速捕获与多屏高分适配
- **全模式捕获**：支持自由选区、智能窗口吸附（基于 `EnumWindows` + `DWMWA_EXTENDED_FRAME_BOUNDS`，唤起首帧即按光标位置自动高亮窗口）以及整屏捕获。
- **零闪烁唤起**：画布绘制完成后再显式呈现覆盖层，消除黑屏闪烁与隐藏主窗口时的 DWM 残影。
- **多显示器与高 DPI 友好**：原生支持 `PerMonitorV2` 与混合 DPI 多屏环境；所有截图模式自动锁定当前光标所在显示器，工具栏与信息条严格约束在可见工作区（`work_area`）内，避免落入副屏死区。
- **选区二次微调**：框选后支持 8 个控制点拖拽微调尺寸或拖动选区整体平移。

### 2. 交互式标注工具栏
- **6 种核心标注工具**：矩形、箭头、画笔、文字、马赛克、模糊，各工具配置独立记忆并本地持久化。
- **双层图标优先工具栏**：默认选中 `2px` 红色空心矩形并展开属性子栏，贴近屏幕边缘时自动向上翻转防裁切；内置 8 色调色板与 3 档线宽/画笔尺寸。
- **3 种笔头马赛克 / 模糊**：提供方形、圆形、椭圆笔头自由涂抹及强度滑块，前端 Canvas 2D 预览与 Rust 后端光栅化渲染效果完全一致。
- **图形二次编辑**：任意工具状态下点击已有矩形、箭头、画笔或文字即可移动、8 向缩放、旋转或拖拽端点，双击文字原地修改，全程支持无限步撤销/重做（`Ctrl+Z` / `Ctrl+Y`）。
- **多格式导出**：一键复制到系统剪贴板，或保存为 `PNG` / `JPEG`（可调质量）/ `BMP`。

### 3. 自动滚动长截图
- 在截图选区工具栏点击 **「长截图」** 即可无弹窗启动后台连续滚动捕获与自动拼接。
- 自动激活光标下目标窗口、根据选区高度自适应滚轮步长，并过滤静态侧边栏与光标闪烁干扰帧。
- 滚动到底部自动结束，也可随时按 `Esc` 提前停止并保留已拼接内容；完成后自动写入历史记录并弹出独立预览与标注窗口，方便直接二次编辑。

### 4. 无边框置顶贴图
- 将任意截图或历史记录生成独立无边框置顶（`WS_EX_TOPMOST`）悬浮窗口。
- 支持自由拖拽移动、滚轮/边角缩放、不透明度调节、一键复制/保存以及独立关闭，不影响托盘主进程。

### 5. 历史记录板与独立预览标注窗
- **一体化无边框主窗口**：吸顶磨砂单行菜单栏，支持按来源（区域 / 窗口 / 全屏 / 滚动）筛选、窄窗渐进折叠以及「截图时自动隐藏本窗口」快捷开关。
- **批量操作与自动淘汰**：支持历史记录原地进入批量选择模式，一键批量复制或删除；超限时按 FIFO 自动清理旧记录与本地文件。
- **独立预览 & 标注一体窗**：点击历史缩略图即可在可自由拉伸的独立窗口中打开，顶部提供 `预览 | 标注` 分段控件无缝切换；支持画布缩放、抓手拖动平移、`1:1` / 适应窗口以及 `←` / `→` 切换上下张。

### 6. 液态玻璃界面与偏好设置中心
- **五窗口统一视觉**：历史板、截图遮罩、置顶贴图、独立预览标注窗与自定义系统托盘右键菜单均采用 Apple Liquid Glass 质感与 Windows 11 原生 DWM 圆角阴影。
- **双主题实时同步**：支持 **跟随系统 / 浅色 / 深色** 模式，一键切换并跨窗口即时同步；内置减少动态效果、降低透明度与高对比度无障碍降级支持。
- **灵活的偏好设置**：
  - 全局快捷键录制、解绑、冲突检测与免重启热更新；
  - 自定义默认保存目录与历史存储目录（切换历史目录自动迁移已有数据）；
  - Windows 开机自启动（写入 `HKCU` 注册表，无需管理员权限）；
  - 默认导出格式、JPEG 质量、免弹窗快速保存、历史保留上限、贴图默认不透明度、滚动帧间隔与最大帧数等可精细配置。

---

## 默认快捷键

> 全局快捷键均可在 **设置 → 快捷键** 中自由录制和修改，保存后即时生效。

| 快捷键 | 作用范围 | 说明 |
| :--- | :--- | :--- |
| `F1` | 全局 | 启动截图（区域框选 / 窗口吸附 / 整屏 / 滚动长截图） |
| `F2` | 全局 | 打开或唤起截图历史板主窗口 |
| `Ctrl + Z` / `Ctrl + Y` | 标注模式 | 撤销 / 重做标注操作 |
| `Delete` | 标注模式 | 删除当前选中的标注图形 |
| `←` / `→` | 历史预览窗 | 切换上一张 / 下一张历史截图 |
| `Esc` | 截图 / 滚动 / 预览 | 取消选区、提前结束滚动长截图并保留结果，或关闭当前窗口 |

---

## 开发与构建

### 环境要求

- **操作系统**：Windows 10 / 11 (x64)
- **Rust 工具链**：Rust (Edition 2021) + Visual Studio Build Tools (MSVC x64)
- **Node.js 环境**：Node.js 20+ 与 `pnpm`

### 1. 前端开发、检查与构建

```powershell
# 安装前端依赖
pnpm --dir frontend install

# TypeScript 类型检查
pnpm --dir frontend typecheck

# 运行前端单元测试（Vitest）
pnpm --dir frontend test

# 构建前端静态资源（输出至 frontend/dist）
pnpm --dir frontend build
```

### 2. Rust 后端测试与 Release 构建

> 构建或运行 Rust 后端前，请先执行 `pnpm --dir frontend build` 生成 `frontend/dist`。

```powershell
# 运行全部 Rust 单元测试与集成测试
powershell -ExecutionPolicy Bypass -File scripts/cargo-env.ps1 test

# 构建 Windows Release 可执行文件
powershell -ExecutionPolicy Bypass -File scripts/cargo-env.ps1 build --release
```

> 若本地 Cargo 缓存已完整，可在上述命令后追加 `--offline` 离线执行。

构建完成后可直接运行可执行文件：

```powershell
.\src-tauri\target\release\sniplet.exe
```

### 3. 一键打包 Windows 安装包（NSIS `.exe`）

项目内置 [package.bat](./package.bat) 与 [scripts/package.ps1](./scripts/package.ps1)，可自动完成前端构建、Tauri v2 NSIS 打包、图标校验与二进制冒烟测试，并将安装包输出至 `release/` 目录（默认命名为 `Sniplet_<version>_x64-setup.exe`）：

```powershell
# 方式一：直接运行根目录批处理脚本
.\package.bat

# 方式二：运行 PowerShell 打包脚本（-RunTests 会在打包前执行完整前后端测试，-Online 允许联网拉取依赖）
powershell -ExecutionPolicy Bypass -File scripts/package.ps1 -RunTests -Online
```

### 4. 二进制冒烟验证

```powershell
# 验证托盘创建、全局快捷键初始化与退出资源清理
.\src-tauri\target\release\sniplet.exe --smoke-test-exit --report-file smoke-exit.json

# 验证无边框置顶贴图窗口（置顶、移动、缩放与独立关闭）
.\src-tauri\target\release\sniplet.exe --smoke-pin-test --report-file smoke-pin.json
```

---

## 技术栈与项目结构

- **后端与桌面外壳**：Tauri v2、Rust、Windows Win32 API（GDI / DWM / WIC / Clipboard / HotKey / Registry）
- **前端与测试**：Vue 3 (`<script setup lang="ts">`)、TypeScript、Vite 6（五窗口多页构建）、Vitest

<details>
<summary>查看完整目录结构</summary>

```text
Sniplet/
├── frontend/                  # Vue 3 + TypeScript 前端工程
│   ├── index.html             # 主窗口：截图历史板与设置入口
│   ├── overlay.html           # 截图选区与标注浮层窗口
│   ├── pin.html               # 无边框置顶贴图窗口
│   ├── preview.html           # 独立可缩放历史预览与标注一体窗
│   ├── tray-menu.html         # 自定义 Apple Liquid Glass 托盘菜单窗口
│   ├── src/
│   │   ├── assets/            # 应用图标与静态资源
│   │   ├── components/        # 核心组件（AnnotationCanvas / AnnotationToolbars / SettingsPanel / AppleIcon）
│   │   ├── entries/           # 五窗口入口脚本（初始化主题同步与设计令牌）
│   │   ├── views/             # 页面视图（HistoryView / OverlayView / PinView / PreviewView / TrayMenuView）
│   │   ├── lib/               # Tauri IPC 桥接、主题同步、标注状态机、工具配置与数据模型
│   │   └── types/             # 共享 TypeScript 类型定义
│   ├── styles/                # 双主题设计令牌 (apple-tokens.css) 与全局样式 (app.css)
│   └── tests/                 # Vitest 前端单元测试
├── src-tauri/                 # Tauri v2 + Rust 后端工程
│   ├── src/
│   │   ├── lifecycle.rs       # 单实例、系统托盘与全局快捷键热更新
│   │   ├── settings.rs        # 偏好设置持久化、快捷键校验与开机自启
│   │   ├── capture.rs         # 全屏/窗口/区域捕获、WIC 编码、缩略图降采样与剪贴板
│   │   ├── annotate.rs        # 标注光栅化引擎（O(1) 滑动窗口模糊）与撤销/重做栈
│   │   ├── pin.rs             # 置顶贴图窗口生命周期与透明度管理
│   │   ├── scroll.rs          # 后台滚动捕获与长图拼接引擎
│   │   ├── history.rs         # 历史板存储、目录迁移、批量操作与 FIFO 淘汰
│   │   ├── commands.rs        # 异步 Tauri IPC 命令层
│   │   └── types.rs           # 共享数据结构与错误类型
│   ├── nsis/                  # NSIS 安装/卸载钩子与覆盖升级配置
│   ├── icons/                 # 应用图标资源
│   └── tests/                 # Rust 集成与回归测试
├── scripts/
│   ├── cargo-env.ps1          # 自动加载 MSVC 环境并执行 Cargo 命令
│   └── package.ps1            # Windows NSIS 一键打包与校验脚本
├── docs/
│   └── screenshots/           # README 界面预览截图
├── package.bat                # 快捷打包入口
├── LICENSE                    # MIT 开源协议
├── README.md                  # 中文说明文档
└── README.en.md               # 英文说明文档
```

</details>

<details>
<summary>性能与稳定性设计细节</summary>

- **全链路异步化**：剪贴板写入、历史读写、图片编码与窗口控制等 IPC 命令均通过 `spawn_blocking` 卸载至后台线程池，不阻塞 WebView2 UI 主线程。
- **低开销历史加载**：历史记录写入在锁外完成 PNG 压缩，历史板缩略图采用并发度受限队列与低分辨率降采样，大量历史记录仍保持流畅滚动。
- **高效光栅化与内存回收**：前后端模糊算法采用 `O(1)` 滑动窗口求和；选区遮罩启用 `requestAnimationFrame` 节流、异常状态恢复与关闭后画布释放。
- **可靠线程与安装升级体验**：滚动捕获线程支持 `Esc` 中断并在应用退出时可靠回收；NSIS 安装包内置升级前自动结束旧进程钩子、图标缓存刷新与默认保留覆盖安装选项。

</details>

---

## 开源协议

本项目基于 [MIT License](./LICENSE) 开源，你可以自由使用、修改与分发，只需保留原始版权与许可声明。
