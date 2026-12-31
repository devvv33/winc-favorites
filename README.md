# Winc 收藏夹

在 [Winc](https://github.com/DEEIX-AI/Winc) 中收藏常用的本地文件和文件夹。切换项目后，点侧栏顶部的星标，仍能打开同一份收藏。

[中文使用说明](plugins/favorites/README.zh-CN.md) · [English guide](plugins/favorites/README.md) · [MIT 许可证](LICENSE)

## 快速使用

- 右键文件、文件夹、标签或项目名称，选择「收藏 / 取消收藏」。
- 点星标查看列表。悬停查看完整路径，点行尾 **⋮** 添加备注、上移、下移或移除收藏。
- 按 `Ctrl+Alt+O` 搜索名称、备注或目录。按 `Ctrl+Alt+Shift+O` 切换当前文件的收藏状态。

收藏和备注保存在 Winc 配置目录的 `plugin-data/favorites/favorites.json`，不写入项目目录。暂不支持 SSH 和 WSL 远程路径。

## 安装

[v0.1.0 发布包](https://github.com/devvv33/winc-favorites/releases/tag/v0.1.0) 由 Winc 按系统和架构选择。每个 ZIP 仅包含可执行程序，插件清单、图标和翻译随源码提供。

### 从源码安装

需要 Winc 0.4.0 或更高版本，以及 Rust 稳定版工具链。在仓库根目录运行以下命令。

#### Windows（PowerShell）

```powershell
cargo build --release --locked
New-Item -ItemType Directory -Force plugins/favorites/.winc-bin
Copy-Item target/release/winc-favorites.exe plugins/favorites/.winc-bin/
```

#### macOS 和 Linux

```bash
cargo build --release --locked
mkdir -p plugins/favorites/.winc-bin
cp target/release/winc-favorites plugins/favorites/.winc-bin/
```

在 Winc 的「设置 → 插件 → 添加插件」中选择 `plugins/favorites`，安装并启用「收藏夹」。插件需要运行本地程序并访问全部文件，以便打开当前工作区之外的收藏。

## 开发

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

## 发布

1. 更新 `Cargo.toml` 和 `plugin.json` 中的版本号，推送标签 `v<版本>`。CI 构建六个平台的 ZIP 并创建 Release。
2. 运行 `python scripts/binaries.py <owner>/<repo> v<版本>`，把下载地址和摘要写入 `plugin.json`，提交推送。
3. 向 [winc-registry](https://github.com/DEEIX-AI/winc-registry) 提 PR，登记上一步的提交。
