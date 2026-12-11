<p align="center"><img src="ui/icon.svg" width="112" alt="Fleet-51 alien logo"></p>

<h1 align="center">Fleet-51</h1>

<p align="center">
  <a href="https://github.com/noisyloop/Fleet-51/actions/workflows/build.yml"><img src="https://github.com/noisyloop/Fleet-51/actions/workflows/build.yml/badge.svg?branch=main" alt="Build status"></a>
  <a href="https://github.com/noisyloop/Fleet-51/releases/latest"><img src="https://img.shields.io/github/v/release/noisyloop/Fleet-51?label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-blue" alt="macOS and Windows">
  <img src="https://img.shields.io/badge/runs-100%25%20local-brightgreen" alt="Runs 100% local">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/push-%2351-8a2be2" alt="Push #51">
</p>

<p align="center"><b>Your own fleet of alien AI bots, running privately on your computer.</b><br>
Create a bot, give it a name and a face, pick a free model, and chat. Run as many as you like at once.</p>

<p align="center"><a href="https://github.com/noisyloop/Fleet-51/releases/latest/download/Fleet-51-macos.dmg"><b>Download for Mac</b></a> · <a href="https://github.com/noisyloop/Fleet-51/releases/latest/download/Fleet-51-windows-setup.exe"><b>Download for Windows</b></a> · free and open source</p>

**Why local bots?** Your chats, files and automations never leave your computer. There's no account,
no subscription, no usage limit, and it keeps working on a plane.

![Demo: creating an alien bot, chatting with its reasoning shown, a second bot, and a weekday automation](docs/screenshots/demo.gif)

![Chatting with a Fleet-51 bot, its reasoning shown above the answer](docs/screenshots/bots.png)

| Create a bot | On a phone |
|---|---|
| ![Create New Bot: name, alien shape and colour](docs/screenshots/new-bot.png) | ![Bot list on a phone](docs/screenshots/phone-bots.png) |

## What's new in 0.6.0

- **Know before you download whether a model fits.** Models shows what this computer has
  (memory, and on Linux NVIDIA or AMD graphics cards) and gives every model, suggestion and
  Hugging Face size a verdict: *fits on graphics card*, *fits in memory*, *tight: close other
  apps* or *too big for this computer*, with how much it needs and roughly how fast it will be.
  A bot on a model that is too big says so next to its model menu.
- **Replies show what the bot is doing.** While a reply is on its way you see whether the model is
  loading, reading the conversation, thinking or writing, with the text as it arrives, so a big
  slow model no longer looks stuck. A new **Stop** button (■) ends a reply at once; the bot keeps
  the conversation.
- **Think on/off fixed.** Switching Think no longer restarts the bot (which used to interrupt a
  reply, or a team's turn); it applies from your next message. Think is only asked of models that
  have a thinking mode (others used to fail or ignore it) and shows *n/a* for those that don't;
  reasoning that some Hugging Face models write inline is kept out of the answer.
- **Teams don't get stuck on big models.** Stop interrupts the bot that is speaking straight away
  (Continue gives it its turn again), long conversations are trimmed to fit the model instead of
  slowing every turn down, models stay loaded between turns, and a model that goes silent for
  5 minutes is given up on and tried once more. Creating a team warns when its models are too big
  or too many to share memory.
- **Better at code.** Bots are told how the sandbox works (no internet, no typed input, a 60-second
  limit) and how to test a server they wrote in one command on the sandbox's own loopback. Tool
  calls with broken JSON (common with small models writing code) are repaired, or the bot is told
  what was wrong instead of the file silently not being written; other names for the tools
  (`bash`, `create_file`…) work; a bot repeating the same call is stopped; models with limited
  tool use are flagged. Python output is unbuffered, so a script stopped at the time limit still
  shows what it printed.
- **Downloads and deleting models.** Downloads show overall progress, speed and time left (also
  under the bot list), and a dropped connection is retried by itself. **Delete** works for any
  model, including one in use: its bots move to another downloaded model. **Test** shows its result
  in the list, next to Delete.
- **Ports.** If another program has Fleet-51's port (7451) or its Ollama port (11435), Fleet-51
  picks a free one instead of failing to start.

## What's new in 0.5.9

- **Linux release.** Download [`fleet51-0.5.9-linux-x86_64.tar.gz`](https://github.com/noisyloop/Fleet-51/releases/latest)
  (one self-contained program, any x86-64 distro), run `./install.sh`, and open **Fleet-51** from
  your app menu. It opens the usual chat in its own window (any Chromium-family browser) or your
  default browser. Arch: `fleet51-bin` and `fleet51` PKGBUILDs in `packaging/linux`. See
  [Linux](#linux-arch-and-others).

## What's new in 0.5.8

- **Teams: bots that work together by themselves.** Put 2 to 6 bots in a team (**Teams › New**, or a
  bot's **⋯ › New team…**), give them a goal, and they take turns in a shared chat: each one is sent
  what the others said since its last turn and adds its part, until one says the goal is done or
  the turn limit is reached. Join in any time (your message goes to the next bot), stop it, or
  press **Continue** for more turns. See [Teams](#teams).
- **Models from Hugging Face.** In **Models**, search Hugging Face for GGUF models, pick a size
  (quantization) and download it, or paste a Hugging Face link. Ollama runs it like any other
  model (`hf.co/<owner>/<repo>:<quant>`); sizes are checked against your free disk space first.
  No Hugging Face account or login needed: only public, ungated models are offered.
- **The VirtualBox ISO stays at 0.5.7.** Releases now carry the Mac and Windows apps only; the
  [0.5.7 ISO](#run-in-a-virtual-machine-virtualbox) is still available to download.

## What's new in 0.5.7

- **Fleet-51 as a bootable ISO**, to run in a VirtualBox (or other) virtual machine, apart from your
  computer: see [Run in a virtual machine](#run-in-a-virtual-machine-virtualbox). Run code there
  uses the Linux sandbox, inside the VM's own walls.

## What's new in 0.5.6

- **Setup no longer gets stuck on "Starting Ollama…".** If the model engine became ready at the
  moment the window opened, the setup screen could miss it and wait forever. It now checks again
  when it connects, and every few seconds while it's showing.
  *On 0.5.5 or earlier and stuck there?* Reload the window (Mac: **⌘R**; Windows: **F5**) and it
  carries on.

## What's new in 0.5.5

- **Updates take over properly, even with Fleet-51 still running.** Installing a new version over a
  running one used to leave the old version in charge, showing its old screens (on Windows the
  setup screen couldn't be clicked). Now the running service notices it has been replaced and
  hands over to the new version within seconds, and an open window reloads onto it.
  *Updating from 0.5.4 or earlier:* quit Fleet-51 first (**Quit and Stop Bots**), as those versions
  can't hand over by themselves yet.
- **Skip is always on the setup screen**, and a model download can be cancelled, in setup and in
  **Models**.

## What's new in 0.5.4

- **You choose the first model.** Setup lists a few small models with their sizes and your free
  disk space (qwen3:1.7b is recommended; qwen3:0.6b is only 0.5 GB). Nothing is downloaded until
  you pick one, and **Skip for now** goes straight to the app and its **Models** list.
- **Downloads never fill your disk.** Fleet-51 checks a model's size against your free space before
  downloading and always keeps 2 GB free; models that don't fit are marked "too big".
- The first bot switches to whichever model you download first.

## What's new in 0.5.3

- **Windows: the app opens right after installing.** Before, the first launch started Fleet-51 in
  the background but never showed its window.
- **Windows: Run code can be switched on.** Windows has no sandbox in Fleet-51 yet, so code a bot
  runs there is not sandboxed: Fleet-51 says so before you switch it on, and it stays off unless
  you do.

## What's new in 0.5.2

- **A much smaller first setup on Windows:** Fleet-51 now downloads about 40 MB of Ollama instead
  of 1.4 GB. It leaves out NVIDIA's CUDA libraries and runs models on the graphics card through
  Vulkan instead (NVIDIA, AMD and Intel). If you already have Ollama, Fleet-51 uses yours.
- **Replies finish properly:** bots get a full-size context window, so long answers no longer stop
  part way and the chat doesn't get stuck.
- **Windows app:** its own window, an installer and an automated build, now passing every check.
- **Files and code stay put:** what a bot writes goes into its own folder (named after the bot), and
  nothing it makes is run automatically.

## What it does

- **Create a bot in seconds:** a name, one of 13 alien shapes and a colour. That's it.
- **Many bots at once:** each bot keeps working while you chat with another. Open a bot in its own
  window (⋯ › Open in new window) to have several conversations side by side.
- **Pick a model per bot:** choose from the menu at the top of the chat, and download more free models
  from **Models**. Bots on different models run at the same time.
- **Add files:** drop files on a chat (or press +). They're copied into the bot's folder, your
  originals are never touched. PDFs and Word documents are read inside the sandbox and their text is
  given to the bot; images go to models that can see, such as gemma4. Files a bot writes are marked
  like downloads, so macOS asks before opening a script or app it made.
- **Teams:** bots on different models work on one goal together, taking turns by themselves, while
  you watch, join in or stop them.
- **Hugging Face models:** search and download GGUF models from Hugging Face in **Models**, or
  paste a model's link; `fleet51 models pull hf.co/<owner>/<repo>:Q4_K_M` works too.
- **Automations:** give a bot a job on a schedule: once, hourly, daily, weekdays, weekly, monthly,
  annually, or your own days and times. Name it, write the instructions, and get a notification when
  it's done. The run and its reply land in the bot's chat.
- **Works offline:** after the first setup, bots and automations run with no internet at all. An
  **Offline** badge shows when you're disconnected; only downloading new models needs a connection.
- **See the thinking:** models that reason show it in a collapsible **Reasoning** section. Turn
  **Think** off for faster replies.
- **Private:** everything runs on your computer through [Ollama](https://ollama.com). No account, no
  cloud, no telemetry. (Ollama also offers "cloud" models, such as the newest DeepSeek, that run on
  Ollama's servers; Fleet-51 marks them ☁ so you know those chats leave your computer.)
- **Safe by design:** each bot has its own folder (`~/Fleet-51/<bot name>`, private to you) and can
  only read and write files there.
- **Runs its own code, only if you allow it:** running code is off for every bot until you switch on
  **Run code** in its chat. Then it can run what it writes to check it works. The code runs
  in the operating system's sandbox (built into macOS; bubblewrap on Linux) with no internet, the
  rest of your home folder hidden, only its own folder writable, and a 60-second limit. On Windows
  there's no sandbox yet: code runs in the bot's folder with the same time limit but could reach
  anything your account can, and Fleet-51 warns you before you switch it on. Elsewhere without a
  sandbox, bots simply can't run code.
- **Undo:** before a bot changes its files in a reply, Fleet-51 keeps a copy outside the bot's reach.
  **Undo** under that reply puts the folder back exactly as it was.
- **Tidy up:** right-click a bot to clear its chat or delete it. Automation history can be deleted run
  by run or all at once.

## Install on a Mac

1. Download **[Fleet-51-macos.dmg](https://github.com/noisyloop/Fleet-51/releases/latest/download/Fleet-51-macos.dmg)**
   (or pick a version from [Releases](https://github.com/noisyloop/Fleet-51/releases)).
2. Open it and drag **Fleet-51** to Applications.
3. The app isn't signed by Apple yet, so the first time right-click it › **Open** › **Open**, or run:
   ```bash
   xattr -dr com.apple.quarantine /Applications/Fleet-51.app
   ```
4. Open Fleet-51. The first launch sets everything up by itself:
   - it uses Ollama if you already have it; otherwise it downloads Ollama (about 175 MB) and checks it
     against a SHA-256 built into Fleet-51;
   - it asks which first model to download (qwen3:1.7b, about 1.4 GB, is recommended; there are
     smaller ones), showing your free disk space, or you can skip and choose later in **Models**;
   - it opens your first bot, **Fleet**.

   Once it's running, Fleet-51 offers **qwen3:4b** (2.5 GB) if it fits, which is much better at
   files and code; any Mac with 8 GB of memory runs it.

Closing the window leaves your bots running in the background. **Fleet-51 › Quit and Stop Bots**
(⌥⌘Q) stops everything. Updating is just installing a newer `.dmg`, even while Fleet-51 runs: the
new version takes over from the old one within seconds and keeps your bots and chats.

## Install on Windows

1. Download **[Fleet-51-windows-setup.exe](https://github.com/noisyloop/Fleet-51/releases/latest/download/Fleet-51-windows-setup.exe)**
   (Windows 10 or 11, 64-bit).
2. Run it. It installs for your user only, no administrator rights needed. The installer isn't signed
   yet, so Windows may say "Windows protected your PC": choose **More info › Run anyway**.
3. Fleet-51 opens and sets itself up the first time: it uses Ollama if you have it, otherwise it
   downloads the parts of Ollama it needs (about 40 MB), checks every file against a SHA-256 built
   into Fleet-51, then asks which first model to download (from about 0.5 GB), or lets you skip
   and choose later.

Closing the window leaves your bots running; the alien icon in the system tray reopens it, and
**Quit and Stop Bots** there stops everything. On Windows, **Run code** isn't sandboxed yet: Windows
has no sandbox as simple as macOS's, so code a bot runs could reach anything your account can.
It's off unless you switch it on, after a warning. Everything else works the same.

### Linux (Arch and others)

Linux runs the same service and chat interface as the other systems. `fleet51 open` shows it in a bare app-style window if Chromium, Chrome, Brave, Edge or Vivaldi is installed, otherwise in your default browser (no tray icon yet).

Easiest: download the `.tar.gz` from the [latest release](https://github.com/noisyloop/Fleet-51/releases/latest),
unpack it and run `./install.sh` (installs to `~/.local`, no root; `./install.sh uninstall` removes it).

```sh
sudo pacman -S ollama bubblewrap libnotify xdg-utils chromium   # models, Run code sandbox, notifications, app-style window
fleet51 open                                            # starts Fleet-51 and opens it (also in your app menu)
```

On Arch you can use a package instead: `cd packaging/linux/bin && updpkgsums && makepkg -si`
(`fleet51-bin`, the release download) or `cd packaging/linux && makepkg -si` (`fleet51`, built from
this checkout, needs Rust).

Without Arch, `cargo build --release` and run `target/release/fleet51 open`. Optionally
`systemctl --user enable --now fleet51` keeps the service running from login. If Ollama isn't
installed, Fleet-51 tells you; it doesn't download one on Linux. `fleet51 url` prints the link.

## Run in a virtual machine (VirtualBox)

Fleet-51 also comes as a bootable ISO: a small Linux system that starts Fleet-51 (and Ollama) by
itself. Everything stays inside the VM, and Run code is sandboxed there too. It's for Intel/AMD
computers.

1. Download **[Fleet-51-x86_64.iso](https://github.com/noisyloop/Fleet-51/releases/download/v0.5.7/Fleet-51-x86_64.iso)**
   (from 0.5.7: newer releases come as the Mac and Windows apps only).
2. In VirtualBox: **New**, type **Linux**, version **Debian (64-bit)**, and pick the ISO (skip
   unattended installation). Give it **4 GB** of memory (8 GB for bigger models) and 2 or more
   processors. Leave EFI off.
3. To keep chats and models between runs, give it an **empty hard disk** (10 GB or more): Fleet-51
   formats it the first time and uses it from then on. It never touches a disk that has anything
   on it. Without one, everything is gone when the VM stops, which is handy for trying a fresh
   start.
4. **Settings › Network › Adapter 1** (NAT) **› Port Forwarding**: add a rule with host IP
   `127.0.0.1`, host port `7499`, guest port `7499`.
5. Start the VM. When it's ready, its screen shows an access code. On your computer, open
   **http://localhost:7499** and enter the code.

VMs have no graphics card, so models run on the processor: choose a small one at setup
(qwen3:0.6b or qwen3:1.7b).

## Build from source

```bash
cargo build --release
target/release/fleet51 up       # start the background service (finds or starts Ollama)
target/release/fleet51 url      # link to open Fleet-51 in a browser
target/release/fleet51 models pull qwen3:4b
scripts/smoke.sh                # end-to-end test against a stand-in Ollama
```

## How it works

| Part | What it does |
|---|---|
| `src/daemon.rs` | Background service: owns the bots, model downloads and the model engine; a newer build takes over from an older one |
| `src/session.rs`, `src/events.rs` | Each bot is an append-only event log plus a supervisor that runs its agent; replies, reasoning and status are read from the log |
| `src/agent.rs` | The bot itself: talks to the Ollama model, with file tools confined to the bot's folder |
| `src/sandbox.rs`, `src/checkpoints.rs` | Running bot code in the OS sandbox; undo copies of bot folders |
| `src/teams.rs` | Teams: bots taking turns on a shared goal (`~/.fleet51/teams.json`) |
| `src/automations.rs` | Schedules, runs and notifications for automations (`~/.fleet51/automations.json`) |
| `src/runtime.rs`, `src/models.rs` | Finds, downloads (checksum-verified) and starts Ollama; lists and downloads models |
| `ui/` | The chat app (no build step), shown in the Mac app's window or any browser |
| `packaging/macos/` | The native Mac app and `.dmg` packaging, built by GitHub Actions |

## Credits

Models run through [Ollama](https://ollama.com) (MIT licensed).

## Automations

**Automations › New** (or a bot's **⋯ › New automation…**) opens the editor: a name, the bot that does
it, a trigger, the instructions, and whether to notify you when it's done. Times are your computer's
local time. Fleet-51 has to be running for an automation to run (closing the window is fine); a run
missed while the computer was asleep or off happens when Fleet-51 is next running, if that's within
12 hours.

## Teams

**Teams › New** (or a bot's **⋯ › New team…**): a name, 2 to 6 bots (in the order they speak), a
goal and how many turns to take before pausing (6 to 40). The team starts straight away:

- Each bot, in turn, is sent the goal and everything said in the team chat since its last turn
  (by teammates and by you), and replies. Its turn also shows in its own chat, folded under the
  team's name, so it remembers the team's work when you talk to it later.
- A bot ends the work by writing **[DONE]**; otherwise the team pauses at the turn limit. You get a
  notification either way. **Continue** (or a message from you) gives it that many turns again.
- **Stop** lets the bot that's speaking finish, then pauses. If Fleet-51 restarts mid-turn, the
  team pauses and Continue picks up where it left off.
- Teammates only see what each bot says, never its files: every bot keeps its own folder and its
  own Run code and Think settings. Mixing models works well, for example a coding model that
  writes and a general model that reviews.

## Models from Hugging Face

Ollama can run any GGUF model on Hugging Face. In **Models**, type what you're looking for and press
**Search Hugging Face**, or paste a model's link (`https://huggingface.co/<owner>/<repo>`, even a
link to one `.gguf` file). **Choose size** lists its quantizations with their download sizes;
**Q4_K_M** is a good default (smaller is faster, bigger is smarter). Sizes are checked against your
free disk space before anything downloads, as for every model. Downloaded models are named
`hf.co/<owner>/<repo>:<quant>` and appear in each bot's model menu.

**No Hugging Face account or login is needed.** Fleet-51 never sends a token: it only lists public,
ungated models, and if you paste a link to a gated one (some makers, such as Meta and Google, ask
you to log in and accept their terms first), it says so before downloading and suggests an ungated
GGUF copy instead (bartowski, unsloth and lmstudio-community publish most popular models).

## Security

Fleet-51 is a prototype. See **[SECURITY.md](SECURITY.md)** for a review of how bots are confined,
what's solid, and what isn't yet. In short: the HTTP API is localhost-only and token-guarded, file
tools can't leave a bot's folder, and **Run code** runs in a sandbox (hardened on Linux with
bubblewrap). The macOS sandbox is defense-in-depth rather than a hard boundary, and Windows has no
sandbox yet — both are called out in the review and in the app before you switch Run code on.

## Coming later

Email notifications, a deny-by-default macOS sandbox, a sandbox for Run code on Windows, a Linux
package, and signed builds.

## Attribution to my own project EverythingOS for inspiring the idea with a lot of research on the safety of ai agents and autonomous software/robots.

https://github.com/noisyloop/EverythingOS (MIT licensed)
