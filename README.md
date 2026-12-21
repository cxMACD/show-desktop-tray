# show-desktop-tray

常驻 Windows 任务栏托盘的"显示桌面"按钮。左键单击图标一键收起全部窗口，再点一次恢复；右键菜单支持开机自启与退出。纯 Rust + Win32 API 实现，无第三方运行库依赖，单文件产物约 110 KB。

## 背景

Windows 10/11 任务栏最右端的"显示桌面"热区只有 1~2 像素宽，窗口一多根本点不中。本项目把该功能做成一个**可见、可点击、常驻托盘**的独立图标，恢复 Windows 7 时代"快速启动栏"里那个经典按钮的使用体验。

## 功能

| 操作 | 效果 |
| --- | --- |
| 左键单击托盘图标 | 切换：收起全部窗口 ↔ 恢复全部窗口（与 Win+D 等效） |
| 右键图标 → 切换显示桌面 | 手动触发一次切换 |
| 右键图标 → 开机自启 | 勾选/取消，写入 `HKCU\...\Run`（当前用户级，无需管理员） |
| 右键图标 → 退出 | 结束程序 |

其他特性：

- **单实例保护**：重复启动直接退出，不会叠加多个托盘图标
- **explorer 重启自愈**：监听 `TaskbarCreated` 广播，任务栏重建后自动恢复托盘图标
- **无 GUI 弹窗、无托盘噪音**：`#![windows_subsystem = "windows"]`，启动即后台常驻

## 使用（直接运行）

1. 下载 [Releases](../../releases) 中的 `show-desktop-tray.exe`（或克隆后执行 `target/release/show-desktop-tray.exe`）
2. 双击运行，任务栏托盘出现深蓝底带白色横线的图标
   - Windows 11 默认将第三方图标折叠：点托盘区域的 `^` 展开箭头即可看到
3. 左键点一下 → 桌面露出；再点一下 → 窗口全部恢复
4. 需要开机自启：右键图标 → 勾选"开机自启"

## 从源码构建

前置：Windows + [Rust 工具链](https://www.rust-lang.org/tools/install)（本仓库开发于 rustc 1.100 验证通过，MSVC 工具链）。

```bat
git clone https://github.com/cxMACD/show-desktop-tray.git
cd show-desktop-tray
cargo build --release
```

产物：`target\release\show-desktop-tray.exe`（LTO + strip 后约 110 KB，无任何依赖 DLL）。

## 工作原理

切换桌面动作采用双路径策略，最大化兼容性：

1. **首选**：`ShellExecuteW` 调用官方 shell 动词
   `shell:::{3080F90D-D7AD-11D9-BD98-0000947B0257}`
   （即系统"显示桌面"命令，可逆切换）
2. **兜底**：向 `Progman` 窗口发送 `WM_COMMAND`（命令 ID 419），
   即 Explorer 内部处理任务栏"显示桌面"按钮的同一条通路

开机自启通过注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
实现，程序启动时若发现已有自启项但 exe 路径已变动会自动修正。

## 技术栈

- 语言：Rust（edition 2021）
- 系统接口：[`windows-sys` 0.59](https://crates.io/crates/windows-sys) 直调 Win32（user32 / gdi32 / shell32 / advapi32 / kernel32），未使用任何第三方 UI 框架
- 托盘图标：GDI 运行时绘制（`CreateCompatibleBitmap` + `CreateIconIndirect`），不内嵌图标资源

## 卸载

右键托盘图标 → 退出；如需取消开机自启 → 先取消勾选。彻底删除只需删掉 exe 与注册表项 `ShowDesktopTray`（取消勾选时程序会自动清理）。

## License

[MIT](LICENSE) — 可自由使用、修改、再分发。
