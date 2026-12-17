# Freefall for Windows: the desktop app

`freefall-app.exe` is the Windows counterpart of the macOS menu-bar app. It
is a tray app around the Windows client (`../windows`) and the bundled
brain, and it uses the same session, modes, safety gate and Esc-twice stop.

| What | How |
|---|---|
| Push to talk | Hold **Ctrl+Space**, speak, let go. The tray icon turns red while the microphone records (waveIn, PCM16 24 kHz mono, at most 60 s). The brain transcribes it and runs the task. |
| Type a request | **Ctrl+Shift+Space**, a left click on the tray icon, or *Ask Freefall…* in its menu. |
| Modes | Tray menu: **Dry run** (default: plans and shows, acts on nothing), **Guide** (explains, never acts), **Background** (acts only inside the private app, without moving your pointer; needs a private app). Drive stays off until the app has a consent flow, as in the command line client. |
| Private app | Settings: the program's name (for example `notepad`). Freefall then sees and acts in that app's windows only. Empty: the whole primary screen. |
| Model and key | Settings: pick a provider, edit `vendor:model`, paste the key. Keys go to the **Windows Credential Manager** (`Freefall/<ENV NAME>`, this user, this computer) and reach only the brain the app starts, as its environment. Keys exported in your own environment are not passed on. |
| Brain | Started once at launch from the install (`brain\python`), restarted when you save new model settings (*Restart brain* in the menu does it by hand). A brain that already listens on the port is used as it is. It stops when the app quits. |
| Stop | Esc twice stops everything, in every mode. |
| Where it acts | Before each click, scroll or drag a ring appears at the spot (a smaller one where a drag ends) with a label: blue *would click* in dry run, amber *click* when it acts. It is click-through, never takes focus, and Windows leaves it out of screen capture, so the model never sees it. Freefall waits a moment so the ring is on screen before the input goes out. Tray menu: *Show where Freefall acts*. |
| Status | Tray icon colour: grey (starting), blue (ready), red (listening), amber (working). The result of each request shows as a notification; details go to `%LOCALAPPDATA%\Freefall\app.log` (*Open log*). |
| Settings file | `%APPDATA%\Freefall\settings.json` (no keys in it). |

Only one copy runs per user session; starting it again says where the
first one is.

## Build and test

```
make test-windows                 # every OS-neutral part of the client and the app, on any OS
make check-windows                # the Win32 parts type-check for x86_64-pc-windows-msvc
cargo build --release --manifest-path clients/Cargo.toml -p freefall-windows-app   # on Windows
```

Settings, shortcuts, providers and keys, the brain command, the state
machine, the notification text, the icon and the log are OS-neutral and
unit-tested. The `win` module (tray, forms, marker windows, microphone, Credential
Manager, global shortcuts) compiles on Windows only and has not run on a real
desktop in this fork yet: please report what you find.

The MSI (`../windows/packaging/build-msi.ps1`) puts `freefall-app.exe` in
`bin\` and makes it the Start menu entry **Freefall**; the console launcher
stays as **Freefall (command line)**.

## Not there yet

- Guide's pointing and drawing (Guide answers in the notification), and an
  animated companion that flies to the spot as on macOS.
- Asking you before a risky step: like the command line client, the app
  answers every confirmation with no, so sending, deleting and paying never
  happen.
- Drive mode, spoken replies, Live mode, history, start with Windows.
