# Freefall for Windows: the desktop app

`freefall-app.exe` is the Windows counterpart of the macOS menu-bar app. It
is a tray app around the Windows client (`../windows`) and the bundled
brain, and it uses the same session, modes, safety gate and Esc-twice stop.

<p>
  <img src="../../assets/windows/windows-tray-menu.png" alt="The tray menu: Ask Freefall, the modes Dry run, Guide and Background, Show where Freefall acts, Settings, Open log, Restart brain, Quit Freefall." width="300">
  <img src="../../assets/windows/windows-ask.png" alt="The Ask Freefall box with a typed request, the current mode and the reminder that Esc twice stops it." width="420">
</p>
<p>
  <img src="../../assets/windows/windows-marker-dry.png" alt="In dry run, a blue ring labelled would click sits on the Add to list button Freefall is about to press." width="360">
  <img src="../../assets/windows/windows-marker-act.png" alt="When Freefall acts, the same ring is amber and labelled click." width="360">
</p>
<p>
  <img src="../../assets/windows/windows-settings.png" alt="Settings: provider, model, API key, private app, spoken language and the two shortcuts." width="360">
</p>

Screenshots from a real Windows desktop (a GitHub Actions runner, 96 dpi).
The marker's own windows are left out of every screen capture on purpose, so
in the two marker shots its pixels, drawn by the app's own code, are laid
over a capture of the same spot. To take them again, run the *Windows
screenshots* workflow (`.github/workflows/screenshots.yml`,
[scripts/screenshots.ps1](scripts/screenshots.ps1)).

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
Manager, global shortcuts) compiles on Windows only. The tray menu, the
forms and the marker's drawing have run on a real desktop (the screenshots
above); push to talk, the Credential Manager and a full request from the
tray have not yet: please report what you find.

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
