# Translate for OpenIDEA

参照 [YiiGuxing/TranslationPlugin](https://github.com/YiiGuxing/TranslationPlugin)（JetBrains 官方商店的翻译插件）做的 OpenIDEA 翻译插件。

包：`suhaoran.translate-0.1.0.oiplugin` ｜ 插件 id：`suhaoran.translate` ｜ API：`^1.21`

## 总览

一个 Rust → WebAssembly 的 OpenIDEA 插件（SDK：`openidea-plugin` git tag `v0.1.62`），由三部分组成：

```
┌─ 编辑器 ─────────────────────────────────────────────────────┐
│  右键菜单 / 快捷键 / Tools 菜单 / 状态栏项                     │
│        │ run_command("translate" / "replace" / …)            │
│        ▼                                                     │
│  src/lib.rs  ── 状态机 + 消息协议（wasm 侧）                   │
│  src/engine.rs ── 4 个翻译引擎 + 有道词典（host::fetch）       │
│        │  host::reveal_view / post_view_message              │
│        ▼                          ▼                          │
│  web/index.html              web/translating.html            │
│  760×640 双栏翻译对话框       屏幕正中「翻译中」overlay 指示器   │
└──────────────────────────────────────────────────────────────┘
```

- **`src/lib.rs`（wasm 入口）**：7 个命令的处理逻辑；`Prefs`（引擎/语言/词典开关等）与 `State`（历史、收藏、待展示条目）持久化在插件 storage；对对话框页面维护一套 JSON 消息协议（`state` / `translate` / `setEngine` / `setSource` / `favorite` / `clearHistory` / `show` / `fill` / `toast` …），页面与插件全靠它双向通信
- **`src/engine.rs`**：MyMemory / 有道 / 微软 / Google 四个引擎的 HTTP 请求构造与响应解析，外加有道词典查询和驼峰/下划线断词；解析函数是纯函数，全部有单测
- **`web/index.html`**：JetBrains 风格双栏对话框——左栏原文（粘贴/清空/历史），右栏译文（收藏/复制/词典），顶部源语言 ⇄ 目标语言交换与引擎选择；原生 JS、无外部依赖，sandboxed iframe 里运行
- **`web/translating.html`**：`[[contributes.overlays]]` 声明的透明浮层（220×64，`anchor = "center"`，不可交互）。翻译开始时插件给它发 `{"type":"spinner","on":true}` 显示胶囊，结束发 `on:false` 隐藏；另以 `set_context`/`remove_context` 做兜底。常驻挂载、默认隐藏，不挡编辑器操作

一次「翻译选中文本」的完整路径：命令入口 → 取选区文本（无选区则只开窗口）→ `begin_task` + overlay 显示 → 断词 → `resolve_with_source` 决定目标语言 → 引擎请求（可选词典查询）→ 结果写入历史 → `reveal_view` 弹出对话框并 `show` 译文 → overlay 隐藏。替换选区（`replace`）则把每处选区独立翻译后一次 `apply_edits` 写回，一个 undo 步可整体撤销。

## 功能

- **翻译选区**：编辑器里选中文本 → 快捷键 / 右键菜单 → 弹出翻译窗口显示译文；没有选区时直接打开窗口
- **对话框翻译**：窗口里输入或粘贴文本，`⌘Enter`（Windows/Linux `Ctrl+Enter`）翻译；`剪贴板` 按钮优先用页面 Clipboard API，失败时回退到插件侧读取
- **替换选区**：用译文替换选中文本（支持多个选区，一次 undo 可撤销）
- **翻译剪贴板**：读取剪贴板文本，翻译并在窗口里展示
- **四个翻译引擎**：
  - **MyMemory**（默认）：欧洲公共翻译记忆库，免密钥、国内可直连；匿名每日约 5,000 字符
  - **有道翻译**：`dict.youdao.com/jsonapi_s` 网页接口，免密钥、国内可直连；词典数据最全
  - **微软翻译**：Edge `translatetext` 免密钥接口，整句翻译质量好、国内可直连
  - **Google 翻译**：`translate.googleapis.com` 公共接口，需要能访问 Google
- **目标语言**：自动（中文→英文、其它→简体中文）以及 zh-CN / en / ja / ko / fr / de / ru / es
- **有道词典**：单词/短语额外查询音标、释义、例句（`dict.youdao.com/jsonapi`）
- **标识符断词**：`getUserById` → `get User By Id`、`user_name` → `user name` 后再翻译

**有道智云官方 API（可选）**：在设置里同时填写 `youdaoAppKey` / `youdaoAppSecret`（[ai.youdao.com](https://ai.youdao.com) 创建应用获取）后，有道引擎改走官方 `openapi.youdao.com/api`（v3 sha256 签名，自动翻译质量与稳定性更好）；留空则继续用免费网页接口。注意：两个值以明文保存在插件设置里。
- **历史记录与收藏**：存在插件 storage 中；历史可搜索跳转、单条删除、清空（两段确认）；收藏独立保存
- **状态栏**：显示 `Translate · <当前引擎>`，点击打开翻译窗口；切换引擎会立即更新
- **设置**：默认引擎、目标语言、是否显示词典释义、是否断词、历史条数上限；设置变更后窗口与状态栏即时刷新

## 命令与快捷键

| 命令 | macOS | Windows / Linux |
| --- | --- | --- |
| `Translate: 翻译选中文本` | `Meta+Alt+T` | `Ctrl+Alt+T` |
| `Translate: 打开翻译窗口` | `Meta+Alt+O` | `Ctrl+Alt+O` |
| `Translate: 用译文替换选中文本` | `Meta+Alt+R` | `Ctrl+Alt+R` |
| `Translate: 翻译剪贴板内容` | `Meta+Alt+V` | `Ctrl+Alt+V` |
| `Translate: 切换翻译引擎` | — | — |
| `Translate: 切换目标语言` | — | — |
| `Translate: 打开设置` | — | — |

- 编辑器右键菜单：翻译选中文本、用译文替换选中文本；`Tools` 菜单：打开窗口、切换引擎/语言、剪贴板翻译、设置
- 对话框内：`Ctrl+Enter` 翻译、`Esc` 关闭、滑动/滚动查看历史与收藏

## 安装

- 已通过 `openidea-plugin link .` 链接本目录；在 OpenIDEA 里打开 `Settings › Plugins` 后生效（首次需刷新插件列表）
- 也可以安装打包好的 `suhaoran.translate-0.1.0.oiplugin`

## 权限

| 能力 | 级别 | 用途 |
| --- | --- | --- |
| `editor.read` | required | 读取选区/文档文本与版本 |
| `editor.write` | required | 把译文写回编辑器（替换选区） |
| `storage` | required | 历史记录、收藏与窗口状态 |
| `clipboard` | optional | 复制译文到剪贴板 |
| `clipboard.read` | optional | 命令里读取剪贴板文本 |
| `events` | optional | 订阅 `SettingsChanged` 使设置即时生效 |
| `net:api.mymemory.translated.net` | optional | MyMemory 翻译 |
| `net:dict.youdao.com` | optional | 有道翻译与词典释义 |
| `net:openapi.youdao.com` | optional | 有道智云官方 API（可选凭据模式） |
| `net:edge.microsoft.com` | optional | 微软翻译 |
| `net:translate.googleapis.com` | optional | Google 翻译 |

网络请求由插件 wasm 通过宿主 `host::fetch` 发出（不经页面，页面是 sandboxed iframe，没有网络权限）。除可选的有道智云凭据外没有其它 API key。所有网络能力都是 optional：拒权时仅对应功能报错，不阻塞插件加载；默认引擎 MyMemory，国内可直连。

## 设置项（`settings.schema.json`）

- `engine`：`mymemory`（默认）/ `youdao` / `microsoft` / `google`
- `targetLang`：`auto`（默认）/ `zh-CN` / `en` / `ja` / `ko` / `fr` / `de` / `ru` / `es`
- `showDictionary`：是否查询有道词典（默认 `true`）
- `youdaoAppKey` / `youdaoAppSecret`：有道智云官方 API 凭据（可选；两者都填才启用，启用后有道引擎走官方接口）
- `splitWords`：是否自动拆分驼峰/下划线标识符（默认 `true`）
- `maxHistory`：历史记录条数上限（10–500，默认 `100`）

在窗口/状态栏里切换过的引擎或目标语言会作为会话覆盖记住；在设置页修改 `engine` / `targetLang` 后覆盖会被清除，按新设置生效。

## 开发

```bash
export CARGO_HOME=/Users/suhaoran/projects/.cargo-home
export PATH="$HOME/.cargo/bin:$PATH"

cd openidea-translate
cargo test                        # 单元测试（纯逻辑 + 引擎载荷解析）
openidea-plugin build             # 编译 → dist/plugin.wasm
openidea-plugin check .           # 用 IDE 同样的规则校验清单/包结构
openidea-plugin pack              # → suhaoran.translate-0.1.0.oiplugin
openidea-plugin link .            # 在 IDE 中加载本目录（无需安装）
```

源码结构：

- `plugin.toml`：清单（7 个命令、4 个快捷键、1 个 dialog、1 个 overlay、1 个状态栏项、右键/Tools 菜单、1 个 settings schema）
- `settings.schema.json`：设置页 schema
- `src/engine.rs`：HTTP + MyMemory / Google / 有道词典的请求与响应解析（纯解析函数有单测）
- `src/lib.rs`：插件状态机、命令、事件、对话框消息协议（`state` / `translate` / `setEngine` / `favorite` / `clearHistory` …）
- `web/index.html`：760×640 的翻译对话框页面（原生 JS，无外部依赖；双栏主界面 + 历史 / 收藏两个子页）
- `web/translating.html`：「翻译中」overlay 指示器页面（屏幕正中，插件消息控制显隐）
- `icons/translate.svg`：插件图标

## 已知限制

- 翻译请求在 `begin_task` 的 60 秒预算内同步执行；网络较慢（尤其 Google）时对话框会等待响应，期间翻译按钮置灰
- 页面是 sandboxed iframe，`navigator.clipboard` 可能被拒；此时粘贴按钮会回退到插件侧 `read_clipboard`，若宿主也拒绝（web view 消息里读取剪贴板可能被拒），请直接 `Ctrl+V` 粘贴到输入框，或用 `Translate: 翻译剪贴板内容` 命令
- 语义/上下文级整句翻译质量由公共接口决定；MyMemory 匿名每日有请求额度，Google 需要网络可达
- 有道 `jsonapi_s` 与微软 `translatetext` 都是无官方 SLA 的网页接口：有道词条查询返回词典式多行释义（与词典面板互补）；微软接口无标记保留模式，纯文本输入输出。任一接口失效时换引擎即可
