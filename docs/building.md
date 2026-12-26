# 构建说明

[返回首页](../README.md)

## 环境

只支持 Windows x64。目前用 Rust 1.100.1 验证过以下两种工具链，更早的版本没有测试。

| 工具链 | 还需要 |
|---|---|
| `x86_64-pc-windows-msvc` | Visual Studio 的 C++ 生成工具和 Windows SDK |
| `x86_64-pc-windows-gnu` | MinGW-w64，并把其中的 `bin` 文件夹加入 `PATH`。验证时用的是 MSYS2 的 UCRT64 环境 |

使用 GNU 工具链时，如果提示找不到 `dlltool.exe`，说明 MinGW-w64 的 `bin` 文件夹不在 `PATH` 里。

## 选择模块

| 模块 | 功能 |
|---|---|
| 不加模块 | 截屏、复制、保存、设置和托盘 |
| `annotate` | 标注、纯色遮挡和马赛克 |
| `pin` | 贴图和挂绳 |
| `ocr` | 用 Windows 自带的引擎取字 |

模块可以任意组合：

```powershell
# 只有截屏
cargo build --release --locked

# 截屏和标注
cargo build --release --locked --features annotate

# 全部模块
cargo build --release --locked --features pin,ocr,annotate
```

生成的程序是 `target\release\upchirp.exe`。编入的模块还可以在设置里关闭。没有编入的模块会显示“未安装”，需要重新构建才能使用。

## 发布构建

发布脚本会移除符号，替换编译结果里的本机路径，并检查程序中是否还残留这些路径。脚本不联网，所以第一次使用前要先下载依赖：

```powershell
cargo fetch --locked
.\scripts\build-release.ps1 -Variant base
.\scripts\build-release.ps1 -Variant 'pin+ocr+annotate'
```

`-Variant` 可以是 `base`、`pin`、`ocr`、`annotate`、`pin+ocr`、`pin+annotate`、`ocr+annotate` 或 `pin+ocr+annotate`，要按这里的顺序写。结果放在 `target\dist\<组合>`。

如果系统不允许运行脚本，可以只对这一次放行：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 -Variant base
```

使用 `x86_64-pc-windows-gnu` 和 Rust 1.100.1，`upchirp.exe` 的大小如下。换用其他工具链或版本，结果会不同。

| 组合 | 大小 |
|---|---:|
| `base` | 1,896,960 字节 |
| `pin+ocr+annotate` | 2,532,352 字节 |

## 第三方许可证

分发编译好的程序时，需要附上依赖库和工具链的许可证。下面的脚本会从本机已下载的依赖和 GNU 工具链里收集许可证原文，需要 Python 3.11 或更高版本，以及 `PATH` 里的 MinGW-w64 `gcc`：

```powershell
cargo fetch --locked
python scripts\collect-notices.py
```

结果放在 `target\notices`。如果这个文件夹已经存在，请先移走再运行。

这个脚本只适用于 `x86_64-pc-windows-gnu` 工具链。它负责收集文件，不能代替对许可证要求的核对。

## 测试

```powershell
cargo test --locked --features pin,ocr,annotate
```

测试使用合成图片，部分测试会创建不可见的窗口。少数渲染和计时测试默认跳过。

构建时还会生成 `upchirp-bench.exe`，用来比较几种截屏方式的耗时。它会读取当前屏幕的画面，但不保存图片。
