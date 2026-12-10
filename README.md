# Duelnote

Duelnote is a companion app that helps you get better at turn-based battles. It follows the battle on your screen as you play, gives you a range of tools to train with, and keeps every battle as a log you can review and replay.

The goal is to help you learn faster: learn the sets you keep running into, get a feel for the numbers, and understand afterwards why a battle went the way it did. It brings all of that into one place, so it can be the one companion app you keep open while you play.

It only watches. It never sends input to the game, and everything runs on your own machine.

Works with Champions on Android and Nintendo Switch. iPhone and iPad should work too if you mirror the screen to a window on your computer (for example iPhone Mirroring on a Mac) and capture that window, but this is untested.

> **Status:** early development (0.x). There are no releases yet. Builds from CI are for testing only.

## Inputs

| Input | How it works |
|---|---|
| Android phone (USB or wireless adb) | Duelnote opens its own view-only screen stream. It sends no input and works next to an existing screen cast. Needs `adb` from Google's platform-tools. |
| Capture card | Opens the card as a camera. |
| Any window | Captures a window you pick, such as a capture-card viewer or a cast window. |
| Video file | Reads a recording after the fact. |

## Before you install

- **Android phone:** turn on USB or wireless debugging on the phone. Duelnote reads it through `adb`: if you already have Google's [SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools), it finds them on your `PATH` or in the usual install folders; if not, setup offers to download them from Google into Duelnote's own folder. Everything else it needs comes in the package.
- **Windows:** wireless debugging is the easiest way in; over USB, some phones also need their maker's USB driver. If Duelnote won't open at all, install the Microsoft Visual C++ Redistributable (x64).
- **Window capture on macOS:** allow Duelnote under System Settings → Privacy & Security → Screen Recording when macOS asks.

## Install

There are no packaged releases yet. Once there are, they will be:

- **Linux:** AppImage (recommended), `.deb` and `.rpm`. Tested on Fedora with Wayland.
- **Windows:** installer. Untested.
- **macOS:** builds start with 2.0. Until then, build from source (macOS 13.4 or later).

The builds are not code-signed, so the system warns you the first time:

- **macOS (Gatekeeper):** open Duelnote once and close the warning. Then go to **System Settings → Privacy & Security**, scroll down to the message about Duelnote and click **Open Anyway**, then confirm. On macOS 14 and earlier you can instead right-click the app in Finder and choose **Open**. Or, in a terminal: `xattr -dr com.apple.quarantine /Applications/Duelnote.app`.
- **Windows (SmartScreen):** on the "Windows protected your PC" screen, click **More info**, then **Run anyway**.

## First run

Setup takes three steps:

1. **Where you play.** Your phone, a capture card, a window, or a recording you made.
2. **A team (optional).** Paste one from Showdown or a team builder. You can save more, and pick between them, on the Teams page. Skip it and Duelnote builds your team from what it sees as you play.
3. **Data.** Duelnote downloads its signed data (sets, usage, the damage calculator) and, if you agree, species pictures from a third-party community source into a local cache. The pictures let it recognise the opponent's team at team preview; without them you name each one when asked.

Everything here can be changed later in Settings.

On a phone, turn on **Do Not Disturb** before playing. Notifications cover the screen and Duelnote marks those moments as unreadable.

## Pages

- **Live:** the battle as it happens: both sides, the log between them, your options with damage ranges, and what to watch for.
- **History:** every battle, with filters, a Showdown log, a summary or an HTML replay to save.
- **Review:** step through a battle turn by turn, with the calc at each step and a quick way to fix any reading Duelnote wasn't sure of.
- **Teams:** your saved teams, favourites first, and the teams you played lately. Add one by pasting it, or by going through your team's summaries in the game (Box, then Check Summary).
- **Stats:** your record by team, by lead and against the battlers you meet most, with filters for format, Casual or Ranked, and regulation.

At team preview Duelnote also shows who outspeeds whom, which of theirs threaten your team, what to bring, and what happened last time against the same trainer. After a battle, review points out turns where another move would have done better, and History can replay past turns as practice.

## Privacy

Everything runs locally. There is no account, no server, no telemetry and no cloud AI.

Duelnote downloads only:

- data packs (game data, damage calculator, sample sets, usage statistics, screen layouts) from the project's data repository and any community sources you add yourself;
- the optional icon cache described above.

Your battles, teams, settings and evidence crops (small images kept behind uncertain readings, deleted after 30 days by default) stay on your machine.

## Not for tournaments

Unofficial fan-made tool. Not affiliated with or endorsed by the game's makers. Not for use in official tournaments.

## Building from source

You need a current stable Rust toolchain.

Linux packages (Fedora):

```sh
sudo dnf install gcc clang fontconfig-devel wayland-devel libxkbcommon-devel libxkbcommon-x11-devel libxcb-devel openssl-devel vulkan-loader
```

Linux packages (Ubuntu/Debian):

```sh
sudo apt install gcc g++ clang libfontconfig-dev libwayland-dev libxkbcommon-x11-dev libx11-xcb-dev libssl-dev libvulkan1
```

Then fetch what the packages bundle (the reading models and scrcpy's server, both Apache-2.0; pinned and checksum-checked) and run:

```sh
python3 tools/fetch-bundled.py target
cargo run --release
cargo test --workspace
```

To build without X11 support on Linux (Wayland only), use `cargo build --no-default-features`.

## Credits

Duelnote builds on:

- [Smogon damage-calc](https://github.com/smogon/damage-calc) (MIT): the damage calculator.
- [Showdown](https://github.com/smogon) (MIT): game data.
- [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR) (Apache-2.0): text recognition models.
- [scrcpy](https://github.com/Genymobile/scrcpy) (Apache-2.0): the phone screen stream server.
- [GPUI Kit / gpui-component](https://github.com/longbridge/gpui-kit) (Apache-2.0) and Zed's GPUI (Apache-2.0): the interface toolkit.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

GPL-3.0-or-later. See [LICENSE](LICENSE).
