<p align="center">
  <img src="docs/assets/logo.png" width="140" height="140" alt="Rusel，一笔写成的 R">
</p>

<h1 align="center">Rusel</h1>

<p align="center"><b>Claude Code 的原生桌面软件，空闲时内存约为官方桌面版的 1/40。</b></p>

<p align="center">
<a href="https://github.com/TrezzyCode/rusel/releases/latest"><img src="https://img.shields.io/github/v/release/TrezzyCode/rusel?style=flat&colorA=111111&colorB=a3431f&label=release" alt="最新版本"></a>
<a href="#安装"><img src="https://img.shields.io/badge/Windows-10%20%7C%2011-111111?style=flat&colorA=111111&colorB=a3431f" alt="Windows 10 和 11"></a>
<a href="https://github.com/TrezzyCode/rusel/stargazers"><img src="https://img.shields.io/github/stars/TrezzyCode/rusel?style=flat&colorA=111111&colorB=a3431f&label=stars" alt="GitHub 星标"></a>
<a href="#许可证"><img src="https://img.shields.io/badge/license-Apache--2.0%20%2B%20Commons%20Clause-111111?style=flat&colorA=111111&colorB=a3431f" alt="许可证：Apache-2.0 加 Commons Clause"></a>
</p>

<p align="center"><a href="README.md">English</a> · <b>简体中文</b></p>

Rusel 用 Rust 写成，在后台运行官方的、没有改动过的 Claude Code。界面自己画，没有 Electron。只有在聊天里用官方 claude.ai 时才会加载网页。不收集使用数据。

<p align="center">
  <img src="docs/assets/demo.gif" width="880" alt="同时打开 Claude 桌面版和 Rusel：1.30 秒对 0.27 秒；空闲时 510 MB 对 13 MB">
</p>

<table>
<tr>
<td width="33%" valign="top">
<img src="docs/assets/code.svg" width="44" height="44" alt=""><br>
<b>代码</b><br>
Claude 读、改、测试你的项目。每处改动都先给你看对比，由你批准。<br>
<a href="docs/guide.zh-CN.md">看使用说明</a>
</td>
<td width="33%" valign="top">
<img src="docs/assets/chat.svg" width="44" height="44" alt=""><br>
<b>聊天</b><br>
在同一个轻量窗口里和 Claude 聊天，也可以在里面打开官方的 claude.ai。<br>
<a href="docs/guide.zh-CN.md#使用windows-1011">怎么登录</a>
</td>
<td width="33%" valign="top">
<img src="docs/assets/persona.svg" width="44" height="44" alt=""><br>
<b>人格</b><br>
26 种做事方式，从资深工程师到直言审稿人。也可以自己写。<br>
<a href="docs/guide.zh-CN.md#人格">看全部人格</a>
</td>
</tr>
</table>

[功能](#功能) · [安装](#安装) · [性能](#性能) · [还没有](#还没有) · [隐私](#隐私) · [从源码构建](#从源码构建) · [使用说明](docs/guide.zh-CN.md)

## 功能

<p align="center">
  <a href="docs/assets/code-zh.webp"><img src="docs/assets/code-zh.webp" alt="Rusel 把一处文件改动显示成对比，等你确认；左边列表里的其他对话同时在进行"></a>
</p>

**代码。** Claude 读、改、测试你的项目。改动、命令、计划和提问都是卡片，点一下就能回答。多个对话可以同时进行，列表里的圆点告诉你哪个在等你。

<table>
<tr>
<td width="50%" valign="top">
<a href="docs/assets/chat-zh.webp"><img src="docs/assets/chat-zh.webp" alt="聊天"></a><br>
<b>聊天</b><br>
同一个轻量窗口，写代码以外的事也能做。每个回答都显示用量，可以复制、开分支或撤回。
</td>
<td width="50%" valign="top">
<a href="docs/assets/personas-zh.webp"><img src="docs/assets/personas-zh.webp" alt="人格"></a><br>
<b>人格</b><br>
26 种做事方式，覆盖编程、写作、学习、工作和生活。可以复制一个来改，也可以自己写。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<a href="docs/assets/providers-zh.webp"><img src="docs/assets/providers-zh.webp" alt="其他线路（实验）"></a><br>
<b>其他线路（实验）</b><br>
OpenAI、DeepSeek、Kimi、Gemini、OpenRouter，或者本机的模型。默认是 Claude；Anthropic 不支持在 Claude Code 里用别家的模型。
</td>
<td width="50%" valign="top">
<a href="docs/assets/usage-zh.webp"><img src="docs/assets/usage-zh.webp" alt="看得清的用量"></a><br>
<b>看得清的用量</b><br>
哪个对话用了哪个模型、用了多少，都列出来。要的是这个模型，回答的却是另一个，会标出来。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<a href="docs/assets/models-zh.webp"><img src="docs/assets/models-zh.webp" alt="固定模型版本"></a><br>
<b>固定模型版本</b><br>
可以一直用最新的 Opus 或 Sonnet，也可以停在某个版本。
</td>
<td width="50%" valign="top">
<a href="docs/assets/plugins-zh.webp"><img src="docs/assets/plugins-zh.webp" alt="插件先检查再安装"></a><br>
<b>插件先检查再安装</b><br>
粘贴 GitHub 地址，先看里面有什么，再决定装不装。NVIDIA SkillSpector 在你的电脑上检查风险。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<a href="docs/assets/import-zh.webp"><img src="docs/assets/import-zh.webp" alt="记忆带过来"></a><br>
<b>记忆带过来</b><br>
从 claude.ai、ChatGPT、Gemini、Codex 等导入。claude.ai 导出的聊天记录也能放进来接着聊。
</td>
<td width="50%" valign="top">
<a href="docs/assets/places-zh.webp"><img src="docs/assets/places-zh.webp" alt="代码在哪里，就在哪里运行"></a><br>
<b>代码在哪里，就在哪里运行</b><br>
本机，或者通过 SSH 连到服务器，用的都是这一个窗口。也能选 WSL，但还没有实测过。
</td>
</tr>
</table>

还有：git worktree、搜索、文件、图片和 PDF、斜杠命令、技能、连接器、多个 Claude 账号、托盘和通知、简体中文和英文、浅色和深色。图里的对话都是编的。

## 安装

1. 从 [Releases](https://github.com/TrezzyCode/rusel/releases/latest) 下载 Windows 压缩包并解压。
2. 打开 `rusel.exe`。`WebView2Loader.dll` 要和它放在同一个文件夹。
3. 登录。电脑上没有 Claude Code 时，Rusel 会下载官方版本并核对校验码。

程序还没有签名，Windows 可能提示“Windows 已保护你的电脑”。点**更多信息**，再点**仍要运行**，或者[自己构建](#从源码构建)。

要三样里有一样：Claude 付费套餐、Anthropic 的 API Key，或者[其他线路](docs/guide.zh-CN.md#线路实验)。免费账号只能用聊天里的官方网页。

## 性能

| | Claude 桌面版 | Rusel |
|---|---:|---:|
| Windows 内存，打开 3 分钟后 | 658 MB | **9 MB** |
| Linux 内存，空闲时 | 510 MB | **13 MB** |
| Windows 上的进程 | 7 个 | **1 个** |
| Linux 上打开用时 | 1.30 秒 | **0.27 秒** |
| Windows 上硬盘占用 | 765 MB | **7 MB** |

**Windows：** 一台 Windows 10 电脑，官方版 19.56994.1 对比 Rusel 0.11.10，内存按任务管理器的算法。Rusel 停在空的新对话；官方版已登录，正在运行发起这次测量的对话，不算空闲。**Linux：** 一台没有显卡的电脑，19.39161.7 对比 0.11.8，两边都没登录。

免费账号要用聊天里的官方 claude.ai。它是网页，占的内存也是网页的水平，没有算进这张表。只有你选了它才会加载，去“代码”页以后会休眠，10 分钟后关掉。

Claude Code 对两边都是另一个程序，没有算进表里。在 Rusel 里它工作时占 100 MB 以上，3 分钟不用就停掉。[怎么量的，哪些没算进去](docs/performance.md)

## 还没有

没有内置终端、网页预览、文件编辑器、语音和电脑操控。macOS 和 Linux 可以从源码构建，但没有测试过，也没有安装包。

## 隐私

Rusel 没有服务器，也不收集使用数据。它会到 GitHub 看有没有新版，可以关掉。登录走 Anthropic 自己的流程，Rusel 不读取密码或令牌。API Key 存在 Windows 凭据管理器里。用其他线路时，对方能看到你发送的全部内容。

## 从源码构建

需要 Rust 1.92 或更新的版本：

```sh
cargo build --release
cargo test
```

[构建说明](docs/guide.zh-CN.md#从源码构建)

## 许可证

[Apache-2.0 加 Commons Clause](LICENSE)，版权归 [@TrezzyCode](https://github.com/TrezzyCode) 所有。可以免费使用（包括在工作中）、修改和分享，但要保留作者署名（见 [NOTICE](NOTICE)），**不能出售**。

Rusel 免费，只在这个仓库发布，不允许倒卖。如果你是花钱买来的，请找卖家退款，再从 [Releases](https://github.com/TrezzyCode/rusel/releases/latest) 下载。

Rusel 是独立项目，不由 Anthropic 制作、认可或支持。Claude 和 Claude Code 是 Anthropic 的商标。
