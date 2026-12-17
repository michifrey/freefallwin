# Freefall for Windows: the desktop app

`freefall-app.exe` is the Windows counterpart of the macOS menu-bar app. It
is a tray app around the Windows client (`../windows`) and the bundled
brain, and it uses the same session, modes, safety gate and Esc-twice stop.

<p>
  <img src="../../assets/windows/windows-panel.png" alt="The panel by the tray: the orange Drop, Freefall and its status, a request field with a microphone button and the shortcut, the three modes, and the switch Show where Freefall acts." width="300">
  <img src="../../assets/windows/windows-panel-task.png" alt="The panel's Now card after a dry run: the request, its steps with their times, and the result." width="300">
  <img src="../../assets/windows/windows-settings.png" alt="Settings in the panel: provider, model, API key, private app, spoken language and the two shortcuts." width="300">
</p>
<p>
  <img src="../../assets/windows/windows-marker-dry.png" alt="In dry run, the orange Drop points at the Add to list button Freefall is about to press, with the label Would click." width="360">
  <img src="../../assets/windows/windows-marker-act.png" alt="When Freefall acts, the Drop points at the same button, labelled Click." width="360">
</p>

Screenshots from a real Windows desktop (a GitHub Actions runner, 96 dpi).
The companion's own windows are left out of every screen capture on
purpose, so in the two companion shots its pixels, drawn by the app's own
code, are laid over a capture of the same spot. To take them again, run the
*Windows screenshots* workflow (`.github/workflows/screenshots.yml`,
[scripts/screenshots.ps1](scripts/screenshots.ps1)).

| What | How |
|---|---|
| Push to talk | Hold **Ctrl+Space**, speak, let go. The tray icon turns red while the microphone records (waveIn, PCM16 24 kHz mono, at most 60 s). The brain transcribes it and runs the task. |
| The panel | A left click on the tray icon (or **Ctrl+Shift+Space**) opens a popover by the tray, styled like the macOS app's: the Drop and the status, a field to type a request (Enter sends it), a microphone button to hold while you speak, the three modes, a **Now** card with the running request's steps and a **Stop** button, and the switch for the companion. Esc or a click elsewhere puts it away. It is one local page (`src/ui/panel.html`) in Microsoft Edge **WebView2**, which Windows 10 and 11 already have; it loads nothing from the network, cannot navigate and never sees a saved key. Without the WebView2 Runtime the app uses plain Windows forms instead. |
| Tray menu | A right click: *Ask Freefall…*, the modes, *Show where Freefall acts*, *Settings…*, *Open log*, *Restart brain*, *Quit Freefall*. |
| Modes | In the panel or the tray menu: **Dry run** (default: plans and shows, acts on nothing), **Guide** (explains, never acts), **Background** (acts only inside the private app, without moving your pointer; needs a private app). Drive stays off until the app has a consent flow, as in the command line client. |
| Private app | Settings (the gear in the panel): the program's name (for example `notepad`). Freefall then sees and acts in that app's windows only. Empty: the whole primary screen. |
| Model and key | Settings: pick a provider, edit `vendor:model`, paste the key. Keys go to the **Windows Credential Manager** (`Freefall/<ENV NAME>`, this user, this computer) and reach only the brain the app starts, as its environment. Keys exported in your own environment are not passed on. |
| Brain | Started once at launch from the install (`brain\python`), restarted when you save new model settings (*Restart brain* in the menu does it by hand). A brain that already listens on the port is used as it is. It stops when the app quits. |
| Stop | Esc twice stops everything, in every mode; the panel's **Stop** button does the same. |
| Where it acts | Before each click, scroll or drag the orange Drop flies from where it was (or from your pointer) to the spot and points at it, with a label: *Would click* in dry run, *Click* when it acts (a small Drop marks where a drag ends). When the request ends it shows a check, or turns red with an exclamation mark, then goes. It is click-through, never takes focus, and Windows leaves it out of screen capture, so the model never sees it. Freefall waits until it has landed before the input goes out. Switch: *Show where Freefall acts*. |
| Status | The tray icon is the Drop: grey (starting), orange (ready), red (listening), amber (working). The panel shows each request's steps and result; with the panel closed the result shows as a notification. Details go to `%LOCALAPPDATA%\Freefall\app.log` (*Open log*). |
| Settings file | `%APPDATA%\Freefall\settings.json` (no keys in it). WebView2 keeps its cache in `%LOCALAPPDATA%\Freefall\WebView2`. |

Only one copy runs per user session; starting it again says where the
first one is.

## Build and test

```
make test-windows                 # every OS-neutral part of the client and the app, on any OS
make check-windows                # the Win32 parts type-check for x86_64-pc-windows-msvc
cargo build --release --manifest-path clients/Cargo.toml -p freefall-windows-app   # on Windows
```

Settings, shortcuts, providers and keys, the brain command, the state
machine, the notification text, the Drop (icon and companion), the
companion's flight, the panel's view and its messages, and the log are
OS-neutral and unit-tested. The `win` module (tray, panel, forms, companion
windows, microphone, Credential Manager, global shortcuts) compiles on
Windows only. The tray menu, the panel, a dry-run request from it and the
companion's drawing have run on a real desktop (the screenshots above); push
to talk and the Credential Manager have not yet: please report what you find.

The MSI (`../windows/packaging/build-msi.ps1`) puts `freefall-app.exe` in
`bin\` and makes it the Start menu entry **Freefall**; the console launcher
stays as **Freefall (command line)**.

## Not there yet

- Guide's pointing and drawing (Guide answers in the panel), and a
  companion that stays beside the pointer between requests as on macOS.
- Asking you before a risky step: like the command line client, the app
  answers every confirmation with no, so sending, deleting and paying never
  happen.
- Drive mode, spoken replies, Live mode, history, start with Windows.
