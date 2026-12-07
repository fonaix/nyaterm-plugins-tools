# MAC 地址查询（NyaTerm 插件）

纯离线的 NyaTerm 第三方 Rust/Wasm 插件：从终端右键菜单的当前选中内容（或显式 `mac` 参数）中提取 MAC 地址，按 IEEE OUI 数据查询厂商。

- 插件 ID：`mac-address-query`
- 版本：`0.1.0`
- 能力：`capabilities = ["ui"]`，只使用宿主工具面板 UI 能力；不申请网络、文件或终端权限
- 宿主要求：NyaTerm `>=2.0.8`，插件 API `2.0.0`

## 用途

在终端中选中一个或多个 MAC 地址，右键选择“查询 MAC 地址厂商”，结果会以表格工具面板显示。也可以直接填写动作参数 `mac`。

## 支持的输入格式

| 形式 | 示例 |
| --- | --- |
| 冒号分隔 | `AA:BB:CC:DD:EE:FF` |
| 连字符分隔 | `AA-BB-CC-DD-EE-FF` |
| 点分四段 | `aabb.ccdd.eeff` |
| 其他分隔组 | `AABB:CCDD:EEFF`、`AABB-CCDD-EEFF` |

- 多个地址可以用空格、逗号、分号或换行分隔；插件也会从任意选中文本中扫描 MAC，并自动去重。
- 不再支持 12 位连续十六进制（`AABBCCDDEEFF`），也不支持仅 6 位 OUI 前缀（`AABBCC`、`AA:BB:CC`）。
- 输入不合法或选中内容中不含 MAC 时会返回明确错误，并提示支持的格式，不会静默返回空结果。

## 输出

通过 `ui` 能力提交 `ShowPanel`，显示两列表格：

| MAC 地址 | 厂商 |
| --- | --- |
| `AA:BB:CC:DD:EE:FF` | 厂商名称 |

- 未收录的 OUI 在厂商列显示 `未收录`。
- 宿主表格按行交替绘制斑马纹，表格高度随结果行数自适应。
- 表格字号按 NyaTerm 系统 UI 字体大小缩放。
- 插件返回空文本结果，避免在面板之外重复显示一段文本预览；面板提交失败时返回明确错误。

## 能力与授权

- manifest 声明 `ui`，工具面板请求按该能力检查。UI 属于插件级能力，不涉及网站、目录或连接范围授权。
- 修改 manifest 或组件内容后，本地开发包的 revision/摘要会变化；若宿主提示插件已变更或旧面板失效，请重新启用插件后再执行。
- 不要移除 `ui` 声明，否则 `ShowPanel` 会被宿主拒绝。

## 数据来源

`src/oui.bin` 由 `src/oui.rs` 在编译期通过 `include_bytes!` 嵌入，运行时不读取磁盘。

- 数据来源：IEEE MA-L（OUI）注册表，共 40633 条记录（由 `oui.csv` 去重后生成）。（更新于2026-12-07）
- 解析代码与数据文件移植自 netools 的 `src-tauri/src/oui.rs` 与 `src-tauri/src/oui.bin`。
- netools 仓库当前没有 `LICENSE` 文件（仅有一份 Vue/Tauri 模板 README），因此这里无法转述其许可证；`oui.bin` 的原始数据来自 IEEE 公开 OUI 注册表，使用时请遵守 IEEE 的数据使用条款。

### 二进制格式

`oui.bin` 为小端序：

1. 4 字节魔数 `OUIB`。
2. 4 字节条目数 `count`。
3. `count` 个 8 字节条目：`u32 prefix`（24 位 OUI 数值）、`u32 offset`（厂商名在字符串区中的偏移）。
4. 字符串区：UTF-8 厂商名，末尾带 NUL；条目按 `prefix` 升序排列，厂商名长度由下一条目的 offset 决定。

### 更新方式

1. 从 IEEE 获取最新的 MA-L/OUIT 数据（CSV）。
2. 生成按 OUI 数值升序排列的条目表和 UTF-8 字符串区，写入上述 `OUIB` 格式，覆盖 `src/oui.bin`。
3. 运行 `cargo test`，确认 `src/oui.rs` 中的已知记录测试仍然通过；如官方记录发生变化，同步更新测试样例。
4. 重新构建并打包插件。

## 构建与验证

需要 Rust 工具链和 `wasm32-unknown-unknown` 目标：

```powershell
rustup target add wasm32-unknown-unknown
cargo test
cargo build --release --target wasm32-unknown-unknown
```

将核心模块转换为组件并校验：

```powershell
nyaterm-plugin-tool component target/wasm32-unknown-unknown/release/mac_address_query.wasm dist/plugin.wasm
nyaterm-plugin-tool inspect dist
nyaterm-plugin-tool pack dist mac-address-query.zip
```

也可以使用仓库内的 `build.ps1`：它会构建 Wasm、重建 `dist/`（仅包含 `plugin.toml` 和 `plugin.wasm`），并在提供 `-PluginTool` 时执行 component 转换。

`nyaterm-plugin-tool` 来自 nyaterm 工作区：

```powershell
cargo build -p nyaterm-plugin-host --bin nyaterm-plugin-tool
```
