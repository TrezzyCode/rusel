<p align="center">
  <img src="docs/assets/logo.png" width="140" height="140" alt="Rusel, an R drawn in one line">
</p>

<h1 align="center">Rusel</h1>

<p align="center"><b>A native desktop app for Claude Code. About 40× less memory when idle.</b></p>

<p align="center">
<a href="https://github.com/TrezzyCode/rusel/releases/latest"><img src="https://img.shields.io/github/v/release/TrezzyCode/rusel?style=flat&colorA=111111&colorB=a3431f&label=release" alt="Latest release"></a>
<a href="#install"><img src="https://img.shields.io/badge/Windows-10%20%7C%2011-111111?style=flat&colorA=111111&colorB=a3431f" alt="Windows 10 and 11"></a>
<a href="https://github.com/TrezzyCode/rusel/stargazers"><img src="https://img.shields.io/github/stars/TrezzyCode/rusel?style=flat&colorA=111111&colorB=a3431f&label=stars" alt="GitHub stars"></a>
<a href="#license"><img src="https://img.shields.io/badge/license-Apache--2.0%20%2B%20Commons%20Clause-111111?style=flat&colorA=111111&colorB=a3431f" alt="License: Apache-2.0 with Commons Clause"></a>
</p>

<p align="center"><b>English</b> · <a href="README.zh-CN.md">简体中文</a></p>

Rusel is written in Rust and runs the official, unmodified Claude Code in the background. It draws its own window, so there is no Electron. A web page loads only when you use the official claude.ai page in Chat. No telemetry.

<p align="center">
  <img src="docs/assets/demo.gif" width="880" alt="The Claude desktop app and Rusel opened side by side: 1.30 seconds against 0.27, then 510 MB against 13 MB when idle">
</p>

<table>
<tr>
<td width="33%" valign="top">
<img src="docs/assets/code.svg" width="44" height="44" alt=""><br>
<b>Code</b><br>
Claude reads, edits and tests your project. You see each change as a diff and approve it.<br>
<a href="docs/guide.md">Read the guide</a>
</td>
<td width="33%" valign="top">
<img src="docs/assets/chat.svg" width="44" height="44" alt=""><br>
<b>Chat</b><br>
Chat with Claude in the same light window, or open the official claude.ai page inside it.<br>
<a href="docs/guide.md#getting-started-windows-1011">How to sign in</a>
</td>
<td width="33%" valign="top">
<img src="docs/assets/persona.svg" width="44" height="44" alt=""><br>
<b>Personas</b><br>
26 ways of working, from senior engineer to blunt editor. Or write your own.<br>
<a href="docs/guide.md#personas">See all of them</a>
</td>
</tr>
</table>

[What it does](#what-it-does) · [Install](#install) · [Performance](#performance) · [Not yet](#not-yet) · [Privacy](#privacy) · [Build](#build-from-source) · [Guide](docs/guide.md)

## What it does

<p align="center">
  <a href="docs/assets/code.webp"><img src="docs/assets/code.webp" alt="Rusel shows a change to a file as a diff and waits for an OK, while other conversations go on in the list at the left"></a>
</p>

**Code.** Claude reads, edits and tests your project. Changes, commands, plans and questions come as cards, answered with one click. Several conversations can work at the same time, and a dot in the list shows which one needs you.

<table>
<tr>
<td width="50%" valign="top">
<a href="docs/assets/chat.webp"><img src="docs/assets/chat.webp" alt="Chat"></a><br>
<b>Chat</b><br>
The same light window, for everything that isn't code. Each answer shows its tokens and can be copied, branched or taken back.
</td>
<td width="50%" valign="top">
<a href="docs/assets/personas.webp"><img src="docs/assets/personas.webp" alt="Personas"></a><br>
<b>Personas</b><br>
26 ways of working, for coding, writing, learning, business and everyday life. Copy one and change it, or write your own.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<a href="docs/assets/providers.webp"><img src="docs/assets/providers.webp" alt="Other providers (beta)"></a><br>
<b>Other providers (beta)</b><br>
OpenAI, DeepSeek, Kimi, Gemini, OpenRouter or a model on your own computer. Claude is the default. Anthropic doesn't support other models in Claude Code.
</td>
<td width="50%" valign="top">
<a href="docs/assets/usage.webp"><img src="docs/assets/usage.webp" alt="Usage you can check"></a><br>
<b>Usage you can check</b><br>
Which conversation used which model, and how much. If another model answered than the one you asked for, it is marked.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<a href="docs/assets/models.webp"><img src="docs/assets/models.webp" alt="Exact models"></a><br>
<b>Exact models</b><br>
Follow the latest Opus or Sonnet, or stay on one version.
</td>
<td width="50%" valign="top">
<a href="docs/assets/plugins.webp"><img src="docs/assets/plugins.webp" alt="Plugins, checked first"></a><br>
<b>Plugins, checked first</b><br>
Paste a GitHub address and see what is inside before you install it. NVIDIA SkillSpector looks for risks on your computer.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<a href="docs/assets/import.webp"><img src="docs/assets/import.webp" alt="Your memory comes along"></a><br>
<b>Your memory comes along</b><br>
Bring it from claude.ai, ChatGPT, Gemini, Codex and others. Chats from a claude.ai export can go on in Rusel too.
</td>
<td width="50%" valign="top">
<a href="docs/assets/places.webp"><img src="docs/assets/places.webp" alt="Runs where your code is"></a><br>
<b>Runs where your code is</b><br>
On this computer or on a server over SSH, with the same window. WSL is there too, but hasn't been tested yet.
</td>
</tr>
</table>

Also: git worktrees, search, files, images and PDFs, slash commands, skills, connectors, several Claude accounts, tray and notifications, English and Simplified Chinese, light and dark. The conversations in the pictures are made up.

## Install

1. Download the Windows zip from [Releases](https://github.com/TrezzyCode/rusel/releases/latest) and unzip it.
2. Open `rusel.exe`. Keep `WebView2Loader.dll` in the same folder.
3. Sign in. If Claude Code isn't on your computer, Rusel downloads the official build and checks it.

The program isn't signed yet, so Windows may show "Windows protected your PC". Choose **More info**, then **Run anyway**, or [build it yourself](#build-from-source).

You need one of these: a paid Claude plan, an Anthropic API key, or [another provider](docs/guide.md#providers-beta). Free Claude accounts can only use the official page in Chat.

## Performance

| | Claude desktop app | Rusel |
|---|---:|---:|
| Memory on Windows, 3 minutes after opening | 658 MB | **9 MB** |
| Memory on Linux, when idle | 510 MB | **13 MB** |
| Processes on Windows | 7 | **1** |
| Time to open, on Linux | 1.30 s | **0.27 s** |
| Size on disk, on Windows | 765 MB | **7 MB** |

**Windows:** one Windows 10 computer, version 19.56994.1 of the official app against Rusel 0.11.10, as Task Manager counts memory. Rusel showed an empty chat. The official app was signed in and running the conversation that started this measurement, so it wasn't idle. **Linux:** one computer without a graphics card, 19.39161.7 against 0.11.8, both signed out.

The official claude.ai page in Chat, which free accounts need, is a web page and takes the memory of one. That isn't in this table. It only loads when you choose it, sleeps while you work in Code, and closes after 10 minutes.

Claude Code is a separate program for both apps and isn't in this table. In Rusel it takes 100 MB or more while it works, and stops after 3 minutes without use. [How we measured, and what the numbers leave out](docs/performance.md)

## Not yet

A built-in terminal, web preview, file editor, voice and computer use are missing. macOS and Linux build from source but aren't tested or packaged.

## Privacy

Rusel has no server and no telemetry. It asks GitHub for new versions, which you can switch off. You sign in through Anthropic's own flow, and Rusel never reads your password or token. API keys are kept in the Windows Credential Manager. With another provider, that provider sees everything you send.

## Build from source

With Rust 1.92 or newer:

```sh
cargo build --release
cargo test
```

[Build notes](docs/guide.md#build-from-source)

## License

[Apache-2.0 with Commons Clause](LICENSE), copyright [@TrezzyCode](https://github.com/TrezzyCode). You may use it for free (at work too), change it and share it. Keep the author's credit (see [NOTICE](NOTICE)), and **don't sell it**.

Rusel is free and released only in this repository. Reselling it is not allowed. If you paid for it, ask the seller for a refund and download it from [Releases](https://github.com/TrezzyCode/rusel/releases/latest).

Rusel is an independent project. It is not made, endorsed or supported by Anthropic. Claude and Claude Code are trademarks of Anthropic.
