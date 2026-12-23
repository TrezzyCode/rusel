# Performance

The numbers in the README come from one comparison on 2026-12-23. They show how the two programs differ before you do anything with them. They don't show how much memory a working day takes.

## Results

| Signed out, first screen | Claude desktop app 19.39161.7 | Rusel 0.11.8 |
|---|---:|---:|
| Memory when idle (PSS) | 510 MB | 13 MB |
| Memory shortly after opening (PSS) | 576 MB | 13 MB |
| Resident memory, added up | 970 MB | 17 MB |
| Processes | 9 | 1 |
| First picture | 0.70 to 0.80 s | 0.03 to 0.07 s |
| Complete picture, median | 1.30 s | 0.27 s |
| All launches | 1.20, 1.23, 1.30, 1.30 and 1.37 s | once 0.23, five times 0.27 s |
| Size on disk, unpacked | 694 MB | 8 MB |

In its first picture, Rusel says that it is asking Claude Code whether you are signed in. Then the sign-in card fades in, which is part of its 0.27 seconds. Rusel 0.11.0 had no such motion and took 0.13 seconds.

We use PSS because the official app has nine processes that share memory. PSS counts shared memory once. Adding up resident memory counts it several times and would make the difference look larger.

## How

- One Linux virtual machine with 4 processors and no graphics card, screen 1280 × 860.
- The official Linux package from Anthropic, checked against its published checksum, and a release build of Rusel.
- One program at a time, each with a new home folder. Rusel showed its own interface, which is how it starts. Both showed the screen where you sign in.
- The machine has no free access to the internet, so some requests of the official app got no answer.
- Both programs had been started before, so their files were already in the system's cache. In the animation in the README, we blurred the logo of the official app.
- **Memory:** every process the program started, read from `/proc/<pid>/smaps_rollup` every 2 seconds. The official app was read for 60 seconds and settled after 44. Rusel was read for 20 seconds and didn't change.
- **Opening:** a 30 frames per second screen recording. The background turns green right before the launch, and we count the frames until the picture stops changing. One frame is 0.03 seconds.

To repeat it on Linux, with one program at a time:

```sh
python3 bench/compare.py memory -- /path/to/program
python3 bench/compare.py start -- /path/to/program

# Rusel with its own interface
mkdir -p home/.rusel && echo '{"rust_chat": true, "code_view": true}' > home/.rusel/state.json
python3 bench/compare.py memory --home home -- /path/to/rusel
```

## Under load

Measured on 2026-12-23 with Rusel 0.11.8 on the same kind of machine. Each task is a long one: thinking, long answers, 1,200-line files, edits, test runs and task lists, with new text every 16 milliseconds and somebody typing at the same time. A stand-in plays Claude Code here, so the numbers are for Rusel's window alone.

| Tasks at once | Memory, highest (RSS) | CPU, one core | CPU in 0.11.7 | Time to draw a picture, typical, 95% and slowest |
|---|---:|---:|---:|---:|
| 1 | 35 MB | 16% | 37% | 2, 8 and 14 ms |
| 4 | 42 MB | 18% | 40% | 2, 9 and 19 ms |
| 8 | 41 MB | 20% | 41% | 2, 9 and 16 ms |
| 16 | 54 MB | 20% | 40% | 2, 9 and 29 ms |

Since 0.11.8 Rusel paints only the places that differ from the last picture. Most of the time that is the line being written and a spinner. When the text moves up, the whole conversation is painted again. That happens far more often in this test than with a real model, which writes more slowly.

Motion is on in this test and takes 4 to 6% of it. A change of page takes about 0.2 seconds, at 4 to 5 ms a picture. Pictures are only drawn while something moves.

When they are done, the CPU goes back to 0%.

We also ran the real Claude Code 2.1.357 in Rusel's own code, with only the model replaced: each conversation writes a 400-function program with a mistake in it, runs its tests, reads the failure, fixes it and runs them again. All 8 programs passed their tests in the end, and no text turned up in the wrong conversation. Claude Code took 94 MB for one conversation, 204 MB for four and 357 MB for eight (PSS). That is where the memory goes when many tasks run, and no window around it can change that.

To repeat it: `python3 bench/stress.py /path/to/rusel` and `python3 bench/real_tasks.py <test program> /path/to/claude 1 4 8`.

## What the numbers leave out

- **Windows.** It hasn't been measured, and the difference will not be the same there.
- **Claude Code.** It is a separate program for both apps. In Rusel it takes 100 MB or more while it works, and stops after 3 minutes without use. On disk it takes a little over 300 MB.
- **Working conversations.** Neither app was signed in. We have no such number for the official app.
- **The official claude.ai page in Chat.** It loads only when you choose it. It runs in WebView2, which uses memory of its own, as any web page does.
- **A graphics card.** With one, the official app may open faster.
