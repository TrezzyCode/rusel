# Rusel guide

[简体中文](guide.zh-CN.md)

A lightweight Rust desktop app that runs the official Claude Code, with two views:

- **Chat** opens in Rusel's own interface, where Claude Code answers and chats are kept on this computer. That needs a paid plan, an API key or another provider. Free accounts can switch to the official claude.ai page, shown in the WebView2 that comes with Windows.
- **Code** is a pure Rust interface that runs the official Claude Code in the background. No Electron, and no graphics driver is loaded.

This is an unofficial project. It is not affiliated with or endorsed by Anthropic.

## Getting started (Windows 10/11)

1. Unzip and open `rusel.exe`. Keep `WebView2Loader.dll` in the same folder, or the program won't start.
2. Switch between Chat and Code at the top left.
3. Chat: pick a way to sign in. With a free account, click the link for the official page below the buttons and sign in there. "Use the official page" is also in the sidebar, and "Use the Rust interface" at the top right of the page. Your choice is remembered.
4. Code: pick a way to sign in. If Claude Code isn't on the computer, Rusel downloads the official build (a little over 300 MB, once, with its checksum verified) and continues by itself.
5. Start right away, or open a project folder you trust first.

Coming from Rlaude (v0.6 and earlier, before the new name): close it, then open Rusel. Settings, chats, the API key and the sign-in on the official page move over by themselves.

Free claude.ai accounts can't use Claude Code. Code and the Rust chat need one of these: a paid plan, an Anthropic API key, or another provider.

You can go in without any of them: choose "Go in without signing in". Your first message then asks how to connect, and what you wrote stays in the box. A small "!" next to the longer tasks opens a guide with pictures.

## Language

The interface is in English and Simplified Chinese. It follows the display language of your system and uses English for all others. To choose yourself, go to Settings > General > Language; it changes at once. The language Claude answers in is not affected.

To add a language, write files like `src/i18n/en.rs` and `src/i18n/personas_en.rs`, and add a line to `LANGS` in `src/i18n.rs`. `cargo test` reports any text that is missing. Right-to-left scripts (Arabic, Hebrew) and scripts whose letters join (such as Hindi) are not laid out correctly yet.

## Settings

Click your account at the bottom left, then Settings.

Menus, tabs and new messages move a little. Settings > General > Motion turns that off; by default it follows your system. Nothing moves for what you do with the keyboard.

All settings are in the Rust interface. Billing, data export, cloud tasks and adding connectors can only be changed on claude.ai, so those open in your browser.

Without a Claude account (another provider, an API key, or nothing connected yet) these are Rusel's own settings: Connection takes the place of Account, Usage counts the tokens each model used on this computer, and what only claude.ai offers is left out. Data and privacy shows who gets what you send and where conversations are, exports all of them as Markdown and deletes all chats.

## Several Claude accounts

Under Settings > Account, choose Add and sign in to another account on the official page. "Use" switches to it. Conversations, skills and settings are shared; only the sign-in and the limits are separate. Right-click a project folder to keep it on one account.

- Only you switch accounts. Rusel never changes them to get around a limit.
- Connectors need their own sign-in in each account.
- Rusel doesn't read or copy sign-ins. Claude Code keeps each account in a folder of its own.

## Tray, notifications and shortcut

- The first time you close the window, Rusel asks whether to stay in the tray or quit. In the tray, Claude goes on with its work. Change this under Settings > General.
- The dot on the tray icon shows when Claude is working or needs your OK. Click the icon to show or hide the window, right-click it for recent conversations.
- Windows notifies you when Claude is done or needs your OK, unless you are looking at the window. File changes, and commands short enough to be shown in full, can be allowed or declined there. Longer commands, questions and plans have to be opened.
- Ctrl+Alt+R shows or hides Rusel from any program. If another program has it, use Ctrl+Alt+Space or switch it off.

## Under each answer, and at the right

- Each answer has a line with copy, branch into a new conversation, take back, the tokens it used, and the date and time. It always shows under the newest answer, and under older ones when you point at them.
- Take back removes a message and everything after it, and puts the text back in the box. Hold Shift to restore the files changed since then too. What commands changed can't be restored.
- The same button next to the send button offers two ways. One step takes back the last message you sent and what came after it. One round takes back the whole last round, with agents and whatever you added while Claude was working. If you sent only one message, both do the same. You can go on further back; what you have typed in the meantime stays.
- A message added midway has no record of the files. To restore them, hold Shift and go back one round.
- Each short mark at the right edge is one of your messages. Point at it to read it, click to go there.

## Thinking

Choose under Settings > General > Thinking process, or press Ctrl+O:

- **Hidden**
- **Key points** (the default): the few sentences where the thinking turns or settles. Rusel picks them on your computer, at no extra cost. Select it to open the rest.
- **All**: as much as the model gives. DeepSeek and others give everything. Claude and GPT only give a summary, and OpenAI gives none to organizations it hasn't verified.

## Models

The model menu below the text box groups Opus, Fable, Sonnet and Haiku. In each group you can always use the latest, or stay on one version. The list has the 16 versions Anthropic supported on 2026-12-22, and you can type any other model ID. Your plan decides which of them you can use.

## Personas

A persona sets how Claude talks and works. Personas are Claude Code's official output styles, so the ones you make here also work in a terminal, and the other way round.

- **4 from Claude Code:** Concise, Explanatory, Learning and Proactive.
- **22 built in, over 8 fields:** Senior Engineer, Software Architect, Code Reviewer, Blunt Editor, Copywriter, Translator, Plain Explainer, Socratic Tutor, Language Partner, Data Analyst, Research Assistant, Interface Designer, Product Manager, Creative Partner, Business Advisor, Career Coach, Health Guide, Legal Guide, Money Guide, Life Organizer, Warm Listener and Roasting Buddy. You can't edit these, but you can copy one and change the copy. The health, legal and money ones are not professionals, and say when to see one.
- **Your own:** make, change and delete them under Settings > Persona. The files are in `~/.claude/output-styles/`.

The one in Settings is the default for new conversations. Each conversation can have its own, chosen below the text box.

## Providers (beta)

Rusel connects straight to Anthropic by default. You can also use OpenAI, DeepSeek, Kimi, Zhipu GLM, Qwen, MiniMax, Gemini, OpenRouter, Ollama on your own computer, or any address that speaks the Claude or OpenAI format.

- **A provider can see everything you send, including code and files.** Add only ones you trust.
- Anthropic doesn't support other companies' models in Claude Code. Editing files and running commands may be less reliable than with Claude.
- The list of models is fetched for you. Select Models next to a provider, or Choose models… in the model menu, to turn each one on or off, pick the default, or add one by name.
- Some services in Claude's format, such as some SenseNova models, know only the older way to ask for thinking and answer with error 400. Rusel notices, switches to the older form and sends the message again. From then on, requests on that line pass through Rusel on your computer, and Claude Code never gets the key
- DeepSeek has been tried by a user with a real account. The others have only been tested with stand-ins and the real Claude Code.
- Addresses must use https, except on your own computer. On Windows, keys are kept in Credential Manager.
- "Switch when one fails" is off by default. It only switches between providers you added, never away from the official one.
- To import from a relay, switch on its "CC Switch" button in Rusel's provider settings. A click on that button on the relay's page then comes to Rusel, which asks before it adds anything. You can also copy the import link, or the lines with `ANTHROPIC_BASE_URL` and the key, and import from the clipboard.
- Addresses or keys in the `env` part of `~/.claude/settings.json` win over the choice made here. The page tells you when that is the case.

## Models and tools set up for Claude Desktop

Some programs, such as cc-switch, connect Claude Desktop to other models. Rusel reads the same settings, in Claude Desktop's official format:

- Rusel asks before it uses them. After that, switching in the other program switches Rusel too, and removing the service there brings Rusel back to the official one.
- The model menu shows the real names from those settings, such as DeepSeek, instead of the Claude names that stand in for them.
- It reads Claude Desktop's own settings (`Claude-3p\configLibrary`) and those a company sets through the registry. Only the "gateway" kind works.
- The tools (MCP) in `claude_desktop_config.json` can be switched on in Settings > Skills & plugins. They are off by default, because they run programs on your computer.
- Rusel never changes these files and doesn't store the key.

Not supported: Amazon Bedrock, Google Vertex, Microsoft Foundry, company sign-in, programs that fetch the key, settings sent by a server, `.mcpb` and `.dxt` extensions, and `claude://` links. Some programs look for the official Claude Desktop first and write nothing without it. Rusel can't change that.

So far this has been tested with files written in the official format, stand-in services and the real Claude Code, not together with cc-switch or similar programs.

## Skills and plugins

- Type `/` in a chat or coding message to see your skills and plugins. Pick one and add what you want done. Claude also uses them by itself when they fit.
- "Settings > Skills & plugins" searches and installs plugins from Claude Code's directory, and turns them off or removes them. You see where a plugin comes from before you install it. Plugins may run programs on your computer, so install only what you trust.
- You can also paste a GitHub address, such as `https://github.com/example/example-plugin`. The repository may hold a plugin catalogue, a single plugin, or skills with a `SKILL.md`. Private repositories don't work.
- Before anything is installed, the files are fetched into a temporary folder and you see what is inside: skills, commands, hooks, connectors and program files. If the author changes the files after you looked, nothing is installed.
- "SkillSpector security check" looks through those files with NVIDIA's open source [SkillSpector](https://github.com/NVIDIA/SkillSpector). The first use downloads about 100 MB, which takes about 270 MB on disk. The check runs on your computer, never runs the plugin and sends no files to a model. To look up known vulnerabilities, it sends the names of the packages a plugin uses to osv.dev.
- The check raises false alarms and can miss things, so a pass is no promise. To install something with a known risk, you have to accept a disclaimer first.
- Installing plugins needs [Git](https://git-scm.com/downloads). When it is missing on Windows, "Install Git" gets it with winget, which is part of Windows.
- Import your own skills from a `.zip`, a `.skill` or a `SKILL.md`. They are kept in `~/.claude/skills`, so Claude Code in a terminal can use them too.
- When a skill in a chat wants to write a file or run a command, it asks you each time. Finished files go to the `Rusel` folder in your Documents.

## The list of conversations

- Point at a conversation and click "…" on its right, or right-click it: pin, reorder, mark as unread, rename, export as Markdown, archive, delete. While the menu is open, the key shown beside an entry does the same.
- Archived conversations are at the end of the list under "Archived" and can be brought back. Deleting asks first and can't be undone.
- The button at the top left, or Ctrl+Shift+B, hides and shows the sidebar.

## Importing your memory

Rusel asks once after the first sign-in. Later, go to Settings > Memory.

- Memory from claude.ai: on claude.ai go to Settings > Your Claude and select Export next to Export memory. You get a zip file. The option is missing when memory is off; then use the paste option below and ask Claude to write its memory out.
- Your claude.ai account data (Privacy > Export data, the one that comes by email): mostly chats. Project descriptions, instructions and memory in it can be brought in too. You choose what to bring.
- From ChatGPT, Gemini and others: copy a ready-made prompt, ask there, and paste the answer.
- From Codex, Gemini CLI, opencode and Windsurf on this computer: their instruction files.

It is stored in `~/.claude/rules/rusel/`, or in the project's `.claude/rules/rusel/` with its own .gitignore. claude.ai has no public way to read memory, so nothing stays in sync afterwards.

## Bringing chats over from claude.ai

1. On the official page, choose the export icon at the top right, then Export data. Anthropic emails you a link that works for 24 hours.
2. The email gives you a list whose name starts with `manifest`. Choose "Import chats…" on the left, pick the list, then "Download chats". Your browser has to be signed in to the same claude.ai account, and each link may work only once.
3. Choose the ZIP it downloaded, whose name starts with `conversations`. No need to unzip it. If there are several, choose them together.
4. Tick the chats you want and put them in the list. They appear under Chat on the left, in their old order. Open one to read it or go on with it.

- Where you edited a question or asked for a new answer, only the last version comes over, as claude.ai shows it.
- A chat is never brought in twice, and one you went on with isn't overwritten.
- To use a chat only as background for the current conversation, choose the icon at its right. It is saved in `.rusel-imports/` and attached.
- Images, other attachments and artifacts aren't in the export, so only their names are shown.
- Nothing syncs with claude.ai afterwards. Going on with a very long chat sends all of it to Claude again, so the first message uses more.

## How long conversations stay

Claude Code deletes conversations nobody touched for 30 days. Rusel keeps them forever unless you choose a number of days in Settings > Data and privacy > Keep conversations.

- Days count from the last use, for imported chats from the day of the import. Chats and code conversations both count.
- If some are already older, Rusel says how many and asks first. Claude Code then deletes them itself, for good.
- Pinned conversations stay, as long as Rusel is opened now and then.
- The number goes into Claude Code's own settings, `cleanupPeriodDays` in `~/.claude/settings.json`, so a Claude Code in a terminal follows it too. Rusel doesn't change that file before you choose. Until then Claude Code in a terminal still cleans code conversations after 30 days; the page says so, and "Keep there too" changes it.

The "!" next to it shows where the records are and opens the folders. Conversations over SSH and WSL are on that side and don't follow this setting.

## Folder and where it runs

A new conversation has two menus under the message box. They are fixed once you send the first message.

- No folder: start right away. Files go to `Rusel/Code` in your Documents, which is made with the first message.
- Folder: search, recent folders, "Start from scratch" (a new empty folder), clone a repository, open another folder.
- Where Claude Code reads files and runs commands:
  - Local: this computer.
  - Cloud: opens claude.ai/code in your browser with the task and the repository filled in. It needs a Claude plan and a folder that comes from GitHub, and the cloud sees only what you pushed. The official program has no way for other software to start a cloud task, so it can't be shown inside Rusel.
  - SSH: enter `user@example.com`, a name from `~/.ssh/config`, or `ssh -p 2222 -i keyfile user@host`. Sign-in works with keys, not with typed passwords. The first connection shows you the fingerprint. The other computer has to run Linux or macOS; Rusel can install Claude Code there.
  - WSL: under "Other machines", on Windows only. Providers with OpenAI's format don't work inside WSL.

A remote conversation uses the account signed in on that computer. With a provider or an API key, that computer gets the key while it runs. It isn't stored there, but connect only to computers you trust. The conversation is copied to your computer after each turn, so you can read it offline.

## Installing and removing

The first start from an unpacked folder asks whether to install Rusel. You can also do it later under Settings > About. The program goes to `%LOCALAPPDATA%\Programs\Rusel` and shows up in the Start menu and under "Programs and Features", without administrator rights. You can then delete the unpacked folder. Rusel also works without being installed.

To remove it, choose Uninstall under "Programs and Features" or Settings > About. Settings and chats stay unless you tick the box. Code conversations and Claude Code always stay, because they work without Rusel.

Settings > General can start Rusel with your computer, open or minimized. It can also put an icon on your desktop, or take it away. It doesn't recognize an icon you have renamed, so delete that one yourself.

## Usage

Click the ring in the message box to see what this conversation has used, how full its context is, and your 5-hour and weekly limits with the time they reset. With a line, its name and last known balance take the place of the limits. "See all" opens the full page.

Settings > Usage counts the tokens each model used on this computer. Under each model are the conversations that called it last, with their projects. Click one to see the time, new input, cache and output of every call.

With a relay or another provider, you can compare this with the provider's own log, call by call. If another model answered than the one you chose, it is marked. Keep in mind:

- The service itself reports the numbers and the model's name. The right name doesn't prove it is that model. This only helps you find what doesn't match.
- It comes from the conversations Claude Code keeps on this computer. Deleted conversations and other programs aren't included.
- Which model you asked for is noted since 0.11.7, not for earlier calls.

## Updates

Rusel looks for a new version on GitHub when it starts and every 12 hours, and sends nothing else. It downloads the new version in the background, compares it with the checksum from GitHub, tries it once, and waits for you to press "Restart". If you don't, the next start uses the new version. If Rusel sits in the tray, its window hasn't been open for 10 minutes and nothing is running, it changes to the new version by itself and goes back to the tray. Conversations and unsent text stay. After an update, the first start shows what changed.

In a folder that Rusel can't write to, you get the download address instead. To switch this off, open Settings > About.

## The official page in Chat

The official page is claude.ai itself, with its own account, plan, settings and conversations. Your sign-in, API keys, providers, personas and settings in Rusel don't reach it, and its own don't reach Rusel. To chat through an API, press "Use the Rust interface" at the top right.

Rusel adds no scripts to claude.ai and doesn't read the page. Google may refuse to sign you in inside an embedded page; use email then. The page sleeps while you are in Code and closes after 10 minutes, or sooner if you choose so in Settings > General. Closing it frees its memory and drops text you haven't sent. It needs the WebView2 Runtime, which Windows 11 has and most Windows 10 computers do too.

## Sign-in and safety

- Signing in happens in your browser through `claude auth login`. Rusel never reads your password or token.
- API keys are stored in Windows Credential Manager. On other systems they are kept only while Rusel runs.
- By default, Claude asks before it changes files or runs commands.

## Feedback

Settings > About > Feedback and contact opens an email to ruselqna@gmail.com, or copies the address. Tell which page you were on, what you did and what you saw, and hide API keys and other private details in pictures.

## Not there yet

Built-in terminal, web preview, file editor, voice, computer use, pull request monitoring, scheduled tasks, and side conversations.

## Memory use

Rusel's own window takes about 17 MB when idle and 36 to 51 MB while 1 to 16 long tasks run at once (resident memory, on Linux). On Windows, Task Manager shows about 9 MB when idle, and Rusel itself about 33 MB at the bottom left, because it also counts memory that all programs share. Claude Code takes another 100 MB or more while it works, and none once it stops after 3 idle minutes. See [Performance](performance.md).

## Build from source

Install Rust 1.92 or newer and run `cargo build --release`. With `x86_64-pc-windows-gnu`, put `WebView2Loader.dll` (from `target/.../build/webview2-com-sys-*/out/x64/`) next to the exe. Tests: `cargo test`.
