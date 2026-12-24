# Checks and measurements

Everything here runs on Linux and uses only Python's standard library. `git`, `Xvfb`, `xdotool` and the Noto CJK fonts have to be installed:

```sh
sudo apt install git xvfb xdotool fonts-noto-cjk
```

`cargo test` runs the unit tests. The checks below draw the real program and need a little more time. They use a home folder of their own with made-up data, and `fake_claude.py` plays Claude Code, so each run does the same work. The program you ship runs the real Claude Code.

## Screens and behaviour

```sh
cargo test --no-run     # prints the path of the test program
python3 bench/ui.py target/debug/deps/rusel-<hash> bench/out
```

It clicks through the program like a person would: talking, allowing and refusing, choosing files, opening old conversations, plugins, updates, accounts, imports and more. Then it draws every page in four sizes, light and dark, in Chinese and English, and looks for problems. The pictures are in `bench/out`.

| Checked | Limit |
|---|---|
| Overflow | Text stays in its area, except in code |
| Overlap | No text over other text, no button outside the window |
| Contrast | 4.5:1, large text 3:1 (WCAG AA), against what is really behind each letter |
| Click targets | At least 22 × 22, except links in running text |
| Redraws | A screen that shows nothing new isn't painted again |
| Language | No text cut off, no Chinese left in the English interface |

Smaller windows than 860 × 560 aren't supported.

Rusel paints only what changed (`src/canvas.rs`). Five of the checks compare each picture with one that is painted as a whole. Set `RUSEL_COMPARE=1`, or a scale such as `1.25`, to do this in all of them. It is much slower.

## Pictures for the README

```sh
python3 bench/pictures.py target/debug/deps/rusel-<hash> docs/assets
```

They show the real interface with made-up conversations.

## Measurements

Nothing else should run at the same time.

| Script | Measures |
|---|---|
| `compare.py memory -- <program>` | Memory of a program and everything it starts, idle |
| `compare.py start -- <program>` | Time to the first and to the complete picture |
| `compare-windows.ps1` | Memory of the official app and Rusel on Windows, both already open (PowerShell 7) |
| `bench.py <rusel>` | Memory, CPU, size and start time of Rusel's window in fixed scenes |
| `stress.py <rusel>` | 1 to 16 hard tasks at once, very fast answers, 2,000 old conversations, broken output |
| `real_tasks.py <test program> <claude> 1 4 8` | The real Claude Code writes, tests and fixes programs at the same time. Only the model is a stand-in |

The same program can differ by a few MB between runs, because the system maps files differently. To compare two builds, measure both in turn.

## Other providers

The translation for OpenAI-style services is checked with the real Claude Code. Make a folder with a file `in.txt` that contains `in-file-content`, then:

```sh
python3 bench/fake_openai.py 8300 <folder> &
export RUSEL_OPENAI_DIR=<folder> RUSEL_CLAUDE=<path to claude>
RUSEL_OPENAI_URLS=http://127.0.0.1:8300/chat/v4,http://127.0.0.1:8300/resp/v1 cargo test openai
RUSEL_OLDER_URL=http://127.0.0.1:8300/older cargo test older
```

## Licences

`python3 bench/notices.py` writes `THIRD-PARTY-NOTICES.txt` from `Cargo.lock`. Run it after changing a dependency.
