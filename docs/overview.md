# Translate

在编辑器里选中文本，按快捷键弹出翻译窗口；四个翻译引擎、有道词典、历史记录和收藏集中在一个对话框里。

翻译选中文本、输入或粘贴内容，或者直接把译文替换回编辑器。所有引擎都不需要配置 API key。

## 能做什么

- **翻译选区**：选中文本后按快捷键或使用右键菜单，弹出窗口显示译文；没有选区时直接打开窗口
- **替换选区**：把译文写回编辑器，支持多个选区；一次 undo 可整体撤销
- **翻译剪贴板**：读取剪贴板文本并在窗口中展示
- **输入 / 粘贴翻译**：窗口里输入文本，按 `⌘Enter`（macOS）/ `Ctrl+Enter`（Windows / Linux）翻译
- **有道词典**：查单词 / 短语时附带音标、释义、例句
- **标识符断词**：`getUserById` → `get User By Id`，`user_name` → `user name` 后再翻译
- **历史与收藏**：翻译记录可搜索、跳转、单条删除或清空；收藏单独保存
- **翻译中提示**：翻译进行时屏幕中央显示轻量的「翻译中」浮层，不挡编辑器操作

## 翻译引擎与语言

| 引擎 | 特点 |
| --- | --- |
| MyMemory（默认） | 免密钥公共翻译记忆库；匿名每日约 5,000 字符额度 |
| 有道 | 免密钥网页接口；词典数据最全 |
| 微软 | Edge 免密钥接口；整句翻译质量好 |
| Google | 公共接口；需要能访问 Google 的网络 |

- 目标语言支持自动、`zh-CN`、`en`、`ja`、`ko`、`fr`、`de`、`ru`、`es`
- 「自动」：中文译为英文，其它语言译为简体中文
- 在状态栏或窗口中切换过的引擎 / 目标语言作为本次会话覆盖记住；修改设置后会按新设置生效

## 怎么用

1. 在编辑器选中需要翻译的文本，按 `⌘⌥T`（macOS）/ `Ctrl+Alt+T`（Windows / Linux），或使用编辑器右键菜单的 **Translate: 翻译选中文本**
2. 在弹窗查看译文；也可以直接在窗口里输入 / 粘贴文本，按 `⌘Enter` 或 `Ctrl+Enter` 翻译
3. 要替换原文，按 `⌘⌥R` / `Ctrl+Alt+R`，或使用「用译文替换选中文本」命令
4. 状态栏显示当前引擎，点击状态栏可打开窗口；**Tools** 菜单里可以切换引擎 / 目标语言、翻译剪贴板内容和打开设置

| 命令 | macOS | Windows / Linux |
| --- | --- | --- |
| `Translate: 翻译选中文本` | `Meta+Alt+T`（`⌘⌥T`） | `Ctrl+Alt+T` |
| `Translate: 打开翻译窗口` | `Meta+Alt+O`（`⌘⌥O`） | `Ctrl+Alt+O` |
| `Translate: 用译文替换选中文本` | `Meta+Alt+R`（`⌘⌥R`） | `Ctrl+Alt+R` |
| `Translate: 翻译剪贴板内容` | `Meta+Alt+V`（`⌘⌥V`） | `Ctrl+Alt+V` |

快捷键可在 **Settings › Keymap** 中修改；弹窗内 `Esc` 关闭。

## 设置

在 **Settings › Plugins › Translate** 可配置：

- 默认引擎：MyMemory / 有道 / 微软 / Google
- 目标语言：自动 / `zh-CN` / `en` / `ja` / `ko` / `fr` / `de` / `ru` / `es`
- 是否显示有道词典释义
- 是否自动拆分驼峰 / 下划线标识符
- 历史记录条数上限：10–500，默认 100

## 权限与隐私

- 必需：`editor.read`（读取选区和文档）、`editor.write`（替换选区）、`storage`（保存历史、收藏与窗口状态）
- 可选：`clipboard`（复制译文）、`clipboard.read`（读取剪贴板文本）、`events`（设置即时生效）
- 可选网络：`net:api.mymemory.translated.net`、`net:dict.youdao.com`、`net:edge.microsoft.com`、`net:translate.googleapis.com`

网络权限都是可选的：拒绝某个权限时只有对应引擎 / 词典不可用，不影响其他功能。翻译文本会发送给所选引擎的公共接口；插件不需要 API key，也不保存翻译凭据。

> **0.1.1 起已移除有道智云凭据模式**：不再有 `youdaoAppKey` / `youdaoAppSecret` 设置和 `net:openapi.youdao.com` 权限，有道引擎固定使用免密钥网页接口。旧版本填过这两个字段的，请从 OpenIDEA 设置文件（包括项目级 `.openidea/settings.toml`）中删除，并轮换已暴露的密钥。

## 说明

- 有道 `jsonapi_s`、微软 `translatetext` 等属于无官方 SLA 的网页 / 公共接口，任一失效时可以切换引擎
- 翻译请求最长等待 60 秒；网络较慢时翻译按钮会置灰
- 页面处于 sandboxed iframe；若弹窗的粘贴按钮被拒绝，请在输入框按 `⌘V` / `Ctrl+V`，或使用「Translate: 翻译剪贴板内容」命令
- 需要 OpenIDEA 插件 API `^1.21`
