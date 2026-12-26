# Sniplet

基于 **Tauri v2 + Rust + Vue 3 + TypeScript** 构建的 Windows 桌面截图工具（类似 Snipaste 与微信截图），支持常规截图与标注、无边框置顶贴图、滚动长截图自动拼接、可自定义偏好设置以及截图历史板。

## 功能特性

- **系统托盘与精简全局快捷键**：
  - 单实例运行、系统托盘常驻；右键托盘弹出**自定义 Apple Liquid Glass 磨砂菜单窗口**（原生 Win11 圆角、跟随浅色/深色/系统主题、失焦或 `Esc` 自动收起），提供 **截图 (`F1`) / 打开截图历史板 (`F2`) / 设置 / 退出 Sniplet** 4 项操作；退出时自动停止采集线程并完整释放资源。
  - 默认全局快捷键：
    - `F1`：截图（支持区域自由框选、窗口智能吸附与整屏捕获，工具栏内一键发起滚动长截图）
    - `F2`：打开截图历史板 / 主窗口
- **常规截图与可交互标注**：
  - 支持自由选区、窗口自动识别（基于 `EnumWindows` + `DWMWA_EXTENDED_FRAME_BOUNDS`，**唤起首帧即按光标位置自动高亮窗口，无需先移动鼠标**）与全屏截图，支持高 DPI（`PerMonitorV2`）。
  - **零闪烁唤起与防误触**：覆盖层在画布绘制完成后再显式呈现，避免黑屏闪烁；禁用隐藏主窗口时的 DWM 淡出残影；覆盖层可见时自动忽略重复 `F1` 触发；取消顶部提示条保持纯净截图画面。
  - **多显示器适配**：所有截图模式（区域 / 窗口 / 全屏 / 滚动）自动锁定当前光标所在显示器，跨不同 DPI 显示器切换采用两阶段 `SetWindowPos` 定位，并仅保留与目标显示器相交的窗口用于智能吸附；选区工具栏与信息条严格约束在目标显示器的可见工作区（`work_area`）内，避免落入异形副屏黑边死区。
  - **选区二次微调**：框选完成后可通过 8 个控制点拖拽调整选区尺寸或拖动选区整体移动。
  - **双层图标优先浮动工具栏与 6 种标注工具**（**矩形、箭头、画笔、文字、马赛克、模糊**）：
    - 采用克制对称的 Apple Liquid Glass 图标优先主工具栏（6 个绘制工具 | 撤销/重做 | 长截图/贴图/保存/格式 | Action Blue「复制」主按钮与柔和取消按钮）；进入标注后**默认选中「矩形」工具并展开其属性子栏**，点击当前工具可收起/展开子栏，靠近屏幕底部时自动向上翻转不裁切。
    - 6 种工具各自独立记忆配置并本地持久化（8 色 Apple 调色板、3 档视觉圆点线宽/画笔大小、矩形实心/空心切换、文字字号 14–64px、马赛克/模糊形状与强度滑块）。
    - **马赛克与模糊画笔笔头（3 种形状）**：**方形笔头 / 圆形笔头 / 椭圆笔头** 自由涂抹（3 档圆点笔头大小 16 / 28 / 46px + 颗粒/模糊度滑块），前端 Canvas 2D 与 Rust 后端光栅化完全一致；马赛克与模糊涂抹后不可拖动/缩放（支持 `Ctrl+Z` / `Ctrl+Y` 撤销与重做）。
    - **可编辑图形二次调整**：任意绘制工具下直接点击已有**矩形、箭头、画笔、文字**即可选中并移动、8 方向缩放、角度旋转、拖拽箭头端点、实时调节颜色/线宽/字号或按 `Delete` 删除，双击文字支持原地修改，所有操作均支持**撤销 / 重做**（`Ctrl+Z` / `Ctrl+Y`）。
    - **工具栏一键发起滚动长截图**：框选可滚动区域后直接点击主工具栏「长截图」按钮即可启动滚动捕获。
  - 支持导出到系统剪贴板或保存为本地图片（PNG / JPEG / BMP）。
- **贴图置顶**：将截图或选区作为独立无边框置顶（`WS_EX_TOPMOST`）悬浮窗口显示在屏幕最前端，支持拖拽移动、滚轮/角标缩放、透明度调节、复制/保存以及独立关闭（不影响托盘主进程）。
- **滚动截图 / 长截图**：在截图选区工具栏点击「长截图」即可启动连续捕获并基于重叠区域自动拼接生成长图；精简悬浮进度条（`380×150` 逻辑尺寸，按目标显示器 DPI 与 `work_area` 自适应定位并启用 `WDA_EXCLUDEFROMCAPTURE`）实时显示帧数与缩略预览，滚动到底部自动停止（或点击「结束并标注」手动结束）后自动写入历史并无缝跳转至独立预览与标注窗口直接二次标注；拼接引擎自动过滤静态侧边栏与光标闪烁噪声帧。
- **Apple Liquid Glass 设计语言与双主题切换**：
  - 全应用六窗口（历史板、标注浮层、置顶贴图、滚动控制栏、独立预览与标注、托盘右键菜单）统一采用克制优雅的 Apple Liquid Glass 材质（`backdrop-filter: blur(20px) saturate(180%)` + 顶部高光细线、同心圆角、8pt 网格、SF Symbols 风格线性图标与按压微缩放反馈），并在 Windows 11 上为无边框窗口启用原生 DWM 圆角与窗口阴影。
  - 完整支持 **跟随系统 / 浅色 / 深色**（`system` / `light` / `dark`）双主题模式，顶栏一键循环切换或在偏好设置中通过分段控件即时切换，设置持久化并在多窗口间实时同步；内置 `prefers-reduced-motion`、`prefers-reduced-transparency` 与 `prefers-contrast` 无障碍降级支持。
- **无边框主窗口与截图历史板**：
  - 采用无原生标题栏（`decorations: false`）的吸顶磨砂一体化顶栏（历史卡片滚动时在玻璃顶栏下方自然模糊），集成拖拽区域、分段筛选控件、Action Blue 主操作按钮、外观主题一键切换、双击最大化/还原、最小化与隐藏到托盘。
  - 顶栏快捷开关 **「截图时隐藏本窗口」**，可即时切换截图时是否自动隐藏 Sniplet 主窗口（与偏好设置实时同步）。
  - 自动保存最近截图记录，超限按 FIFO 自动淘汰旧记录与本地文件；支持按来源（区域/窗口/全屏/滚动）筛选，以及一键复制、保存、贴图与删除。
  - **独立可缩放预览与标注一体化窗口（`preview.html`）**：左键点击历史卡片缩略图或点击「标注」均在同一个独立无边框可自由拉伸的原生窗口中打开（支持 Win11 圆角与按显示器工作区智能适配尺寸），顶部提供 **`预览` | `标注`** Apple 分段控件一键无缝切换：
    - **预览模式**：支持按钮 / 滚轮缩放、`1:1` / 适应窗口、拖拽平移、`←` / `→` 切换上一张/下一张、一键复制/保存/贴图/删除，`Esc` 关闭窗口。
    - **标注模式**：内嵌完整双层工具栏与标注画布（全部 6 种工具独立配置、3 种画笔笔头马赛克/模糊、文字字号调节与图形直接移动/缩放/旋转），支持一键复制、保存或贴图并自动写入历史与同步历史板，`Esc` 或点击「返回预览」即时切回预览模式。
- **偏好设置中心**：
  - **多动作全局快捷键自定义与即时重注册**：支持交互式快捷键录制、清除解绑、冲突检测与 OS 注册状态实时反馈，保存后无需重启即刻生效。
  - **自定义路径与数据迁移**：支持自定义**默认图片保存目录**与**历史截图本地存储目录**（变更历史目录时自动完成已有截图与索引迁移）。
  - **Windows 开机自启动**：写入当前用户注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`（无需管理员权限）。
  - **外观主题与实用行为调节**：支持即时切换外观主题（跟随系统 / 浅色 / 深色），以及配置默认导出格式（PNG / JPEG / BMP）与 JPEG 质量（50–100）、免弹窗快速保存、截图时自动隐藏主窗口、历史记录保留上限（10–200 张）、贴图默认不透明度（30–100%）以及滚动截图帧间隔（100–1000 ms）与最大帧数（5–100 帧）。
- **性能与稳定性加固**：
  - 将剪贴板、历史读写、窗口控制等 Tauri 命令全面异步化并通过 `spawn_blocking` 卸载至后台线程池，避免阻塞 WebView2 UI 主线程。
  - 历史记录写入在锁外完成 PNG 压缩，历史板缩略图采用并发度受限的队列与低分辨率降采样，消除大量记录加载卡顿。
  - 前后端模糊（Blur）算法采用 `O(1)` 滑动窗口求和；选区遮罩支持 `requestAnimationFrame` 节流、`pointercancel`/`blur` 状态恢复与关闭后内存释放。
  - 滚动控制栏采用 `SWP_NOACTIVATE` 非抢焦展示与幂等停止机制，应用退出与关闭时确保后台滚动线程可靠 Join 回收。

## 技术栈

- **桌面框架与后端**：Tauri v2、Rust、Windows Win32 API（GDI / DWM / WIC / Clipboard / HotKey / Registry）
- **前端界面**：Vue 3（`<script setup lang="ts">`）、TypeScript、Vite 6（六窗口多页打包：历史板 / 选区标注 / 贴图 / 滚动控制栏 / 独立预览与标注 / 托盘菜单）、Vitest

## 目录结构

```text
Sniplet/
├── frontend/                  # Vue 3 + TypeScript 前端工程
│   ├── index.html             # 主窗口：截图历史板与设置入口
│   ├── overlay.html           # 截图选区与标注窗口
│   ├── pin.html               # 无边框置顶贴图窗口
│   ├── scroll.html            # 滚动长截图控制栏
│   ├── preview.html           # 独立可缩放历史预览与标注一体化窗口
│   ├── tray-menu.html         # 自定义 Apple Liquid Glass 系统托盘右键菜单窗口
│   ├── src/
│   │   ├── components/        # Vue 组件（AppleIcon.vue、AnnotationToolbars.vue、AnnotationCanvas.vue、SettingsPanel.vue）
│   │   ├── entries/           # 六窗口入口脚本（初始化双主题同步与样式令牌）
│   │   ├── views/             # Vue 3 页面组件 (HistoryView / OverlayView / PinView / ScrollView / PreviewView / TrayMenuView)
│   │   ├── lib/               # Tauri IPC 桥接、双主题同步、工具独立配置、标注状态机、历史板与设置模型
│   │   └── types/             # TypeScript 共享类型定义
│   ├── styles/                # Apple 双主题设计令牌 (apple-tokens.css) 与全局样式 (app.css)
│   └── tests/                 # Vitest 前端单元测试
├── src-tauri/                 # Tauri v2 + Rust 后端工程
│   ├── src/
│   │   ├── lifecycle.rs       # 单实例、系统托盘与多动作全局快捷键热更新生命周期
│   │   ├── settings.rs        # SettingsStore 持久化、快捷键解析校验与开机自启动管理
│   │   ├── capture.rs         # 全屏/窗口/区域捕获、WIC JPEG 质量编码、缩略图降采样与剪贴板
│   │   ├── annotate.rs        # 标注光栅化引擎（O(1) 滑动窗口模糊）与撤销/重做栈
│   │   ├── pin.rs             # 置顶贴图窗口管理（支持默认不透明度）
│   │   ├── scroll.rs          # 滚动捕获与长图自动拼接
│   │   ├── history.rs         # 历史板持久化存储（支持目录迁移与动态上限）
│   │   ├── commands.rs        # 异步 Tauri IPC 命令层
│   │   └── types.rs           # 共享数据结构与错误定义
│   └── tests/                 # Rust 集成测试与回归测试
└── scripts/
    ├── cargo-env.ps1          # 自动加载 MSVC 环境并执行 Cargo 命令
    └── package.ps1            # Windows 一键打包脚本（生成标准 NSIS 安装包并输出至 release/）
```

## 开发与构建

### 环境要求

- Windows 10 / 11 (x64)
- Rust 工具链与 Visual Studio Build Tools（MSVC）
- Node.js 20+ 与 pnpm

### 前端开发、测试与构建

```powershell
# 安装前端依赖
pnpm --dir frontend install

# TypeScript 类型检查
pnpm --dir frontend typecheck

# 运行前端单元测试（Vitest）
pnpm --dir frontend test

# 生产构建（输出至 frontend/dist）
pnpm --dir frontend build
```

### Rust 后端测试与 Release 构建

> 构建 Tauri 应用前请确保已执行 `pnpm --dir frontend build` 生成 `frontend/dist`。

```powershell
# 运行全部 Rust 单元测试与集成测试
powershell -ExecutionPolicy Bypass -File scripts/cargo-env.ps1 test --offline

# 构建 Windows Release 可执行文件
powershell -ExecutionPolicy Bypass -File scripts/cargo-env.ps1 build --release --offline
```

构建完成后，直接运行产物即可启动应用：

```powershell
.\src-tauri\target\release\sniplet.exe
```

### 一键打包 Windows 安装包（NSIS `.exe`）

使用根目录 [package.bat](package.bat) 或 [scripts/package.ps1](scripts/package.ps1) 自动完成前端构建、Tauri v2 NSIS 安装包构建与双项冒烟检查，并将标准 Windows `.exe` 安装包（`Sniplet_1.2.0_x64-setup.exe`，内置 `src-tauri/nsis/hooks.nsh` 安装/卸载前自动结束旧进程钩子与 `src-tauri/nsis/reinstall.nsh` 覆盖升级默认首选「请勿卸载」）直接输出至 `D:\Project\Sniplet\release\` 目录：

```powershell
# 方式一：直接在项目根目录双击或运行 package.bat（输出 release\Sniplet_1.2.0_x64-setup.exe）
.\package.bat

# 方式二：运行 PowerShell 打包脚本（-RunTests 会在打包前跑 typecheck + Vitest + cargo test）
powershell -ExecutionPolicy Bypass -File scripts/package.ps1 -RunTests
```

### 冒烟验证命令

```powershell
# 验证托盘创建、全局快捷键初始化与退出清理
.\src-tauri\target\release\sniplet.exe --smoke-test-exit --report-file smoke-exit.json

# 验证无边框置顶贴图窗口（topmost、移动、缩放、独立关闭）
.\src-tauri\target\release\sniplet.exe --smoke-pin-test --report-file smoke-pin.json
```
