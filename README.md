# RK Music Lights

A Windows app that makes an RK84N RGB keyboard (USB `258A:00C8`) follow whatever the PC is playing.
It listens to the PC's sound output, never the microphone.

![The app window, with the timer filling the keys in rainbow colours](docs/window.png)

It works only with this keyboard, connected by USB, and was made and tested on Windows 10. This is an unofficial
project, not made or supported by Royal Kludge.

## Install

1. Download the `.zip` from the repository's **Releases** page and extract it to a folder you can write to, such as
   one in Documents. The app saves its settings beside the `.exe`.
2. Open `rk-music-lights.exe`. It is not signed, so Windows may show a warning. If you would rather not run it,
   [build it yourself](#build).

## Use

1. Turn **Music OFF** in the RK Keyboard app. Two programs sending lights makes the keyboard freeze.
2. Open `rk-music-lights.exe`.
3. Pick a mode in the window, or press `1` to `9`.

The keyboard and the **Lights** switch are always on show. The rest is in four tabs:

| Tab | What is there |
|---|---|
| Lights | Modes and colours |
| Timer | Length, start and stop, and which keys fill up |
| Extras | A switch for each extra |
| Settings | Brightness, night mode, light delay, Start with Windows, Quit app |

Closing the window leaves the lights running. Click the coloured-bars icon near the clock to open it again,
or right-click it for a quick menu. **Quit app** stops the app;
the **Lights** switch only turns the lights off.

**Typing comes first.** The keyboard handles keys and lights with the same small chip, so the lights hold still while
you type and carry on 0.4 seconds after the last key. While a key is held down, as in games, they move more slowly.
To do this the app checks which keys are down, compares that with its previous check, and keeps nothing else.

Modes 1 to 7 follow the music. Mode 8, **Typing**, ignores it and sends a ring of light from each key you press.
Presses are only turned into light positions: nothing typed is stored or sent. Windows reports each press to the app
only while mode 8 is chosen or **Ripples when quiet** is on.

Mode 9, **Screen glow**, gives each key the colour of the matching part of the main screen. The graphics card shrinks
the picture to about 60 pixels wide and only that is read. It is never saved or sent, and nothing is captured in the
other modes. Protected video, such as some streaming services, shows up black.

**Extras**, each with its own switch:

- **Ripples when quiet:** after 5 seconds without sound, typing makes ripples. The music mode returns with the music.
- **Shortcut keys:** hold Ctrl to light up the common shortcuts; the window names them. The list is `SHORTCUTS` in `src/extras.rs`. It appears only while Ctrl is held.
- **Volume bar:** the number row shows the Windows volume for a moment when it changes.
- **Claude progress:** the top row shows what Claude Code is doing. See below.
- **App alerts:** when an app blinks on the taskbar, the keyboard flashes blue twice and the bottom row keeps glowing until you open that app.
  Choose any app, or tick the ones you want. Hover over the tray icon or open the window to see which app it is. Blinking in the first minute after an app starts is ignored. Apps that only show a pop-up without blinking are not noticed. Only the app's file name is read, not the message.

**Brightness** and **night mode** dim everything sent to the keyboard, alerts included. Night mode is off until you switch it on; choose
whole hours and how far to dim, or turn the lights off. It never makes them brighter. The preview in the window stays bright.

**Timer:** 1 to 120 minutes. The keys you choose fill up as time passes, then the whole keyboard flashes. Quitting the app stops it.

**Colours** apply to every mode except Screen glow. Pick Rainbow, a ready-made pair, or **Custom** and
then the two squares beside it to choose your own.
Ready-made themes are the `THEMES` list in `src/effects.rs`.

### Claude progress

| Light | Meaning |
|---|---|
| Orange, moving | Claude is working. It does not say how far along it is |
| Yellow, pulsing | It needs your permission, or stopped on an error |
| Whole keyboard flashes green | Finished after 10 seconds or more of work |
| Top row stays green | Finished. Clears when you touch the mouse or keyboard |

It uses the number row instead while the timer fills the top row. A conversation that goes quiet for an hour is forgotten.

Claude Code has to be told to report to the app, through `hooks` in `C:\Users\<you>\.claude\settings.json`.
Each event needs an entry like this one:

```json
"Stop": [{ "hooks": [{
  "type": "command",
  "command": "C:\\path\\to\\rk-music-lights.exe",
  "args": ["--claude", "done"],
  "timeout": 5
}] }]
```

Give the others `"async": true` as well, so Claude never waits for them. `Stop` goes without it: a one-off
`claude -p` run would quit before the message got out.

| Event | Word |
|---|---|
| `UserPromptSubmit`, `PostToolUse` | `working` |
| `PermissionRequest`, `StopFailure` | `waiting` |
| `Stop` | `done` |
| `Interrupt`, `SessionEnd` | `stopped` |

Only the event and a number made from the conversation's ID reach the app. Nothing is stored or sent anywhere.
If you move or delete the `.exe`, change or remove these entries too.

Your choices are kept in `settings.txt` beside the `.exe`.

## Build

Install [Rust](https://rustup.rs), then:

```powershell
cargo test
cargo build --release
```

The app is `target\release\rk-music-lights.exe`. Quit any running copy before replacing it.

Test on the keyboard without the tray (seconds, then mode 1-9):

```powershell
.\target\release\rk-music-lights.exe --test 20 3 | Out-Host
```

## Code

| File | Job |
|---|---|
| `src/main.rs` | Startup, tray icon and menu, single-copy check |
| `src/window.rs` | The window: layout, wording and live keyboard |
| `src/draw.rs` | Smooth shapes and text (Direct2D) |
| `src/engine.rs` | Background loop: sound in, frames out, reconnects |
| `src/audio.rs` | Captures the PC's sound |
| `src/analysis.rs` | 16 band levels and beat detection |
| `src/effects.rs` | The modes |
| `src/extras.rs` | Ripples when quiet, shortcut keys, volume bar, timer |
| `src/claude.rs` | Claude progress lights |
| `src/alerts.rs` | App alerts |
| `src/pace.rs` | Makes the lights wait while you type |
| `src/night.rs` | Brightness and night mode |
| `src/screen.rs` | Screen colours for Screen glow |
| `src/typing.rs` | Key presses for the typing ripples |
| `src/keyboard.rs` | USB packets |
| `src/layout.rs` | Key positions |
| `src/rkapp.rs` | Warns when RK's Music mode seems to be on |
| `src/settings.rs` | Saved settings and start-with-Windows |

To add a mode, add its name to `NAMES` and a branch in `Effects::draw`.

The 2 ms pause in `keyboard.rs` is deliberate. With no pause the keyboard froze 5 times in 60 seconds.

`python\rkmusic.py` is the original Python version, kept as a backup. Never run both at once.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Changes in each version are in [CHANGELOG.md](CHANGELOG.md).

## Licence

[MIT](LICENSE)
