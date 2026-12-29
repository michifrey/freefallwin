# Freefall for Windows: the desktop app

`freefall-app.exe` is the Windows counterpart of the macOS menu-bar app. It
is a tray app around the Windows client (`../windows`) and the bundled
brain, and it uses the same session, modes, safety gate and Esc-twice stop.

<p>
  <img src="../../assets/windows/windows-panel.png" alt="The panel by the tray: the orange Drop, Freefall and its status, a Live button, a request field with a microphone button, the four modes, and the switch Show where Freefall acts." width="270">
  <img src="../../assets/windows/windows-confirm.png" alt="The panel asking before a risky step: Freefall wants to go ahead, the step, a countdown and the buttons Don't and Do it." width="270">
  <img src="../../assets/windows/windows-history.png" alt="History in the panel: a search field and today's request opened, with its result and Replay in Dry-run." width="270">
</p>
<p>
  <img src="../../assets/windows/windows-marker-act.png" alt="When Freefall acts, the orange Drop points at the Add to list button, labelled Click." width="360">
  <img src="../../assets/windows/windows-marker-guide.png" alt="In Guide, the button has an orange box around it and the Drop points at it, saying what to press." width="360">
</p>
<p>
  <img src="../../assets/windows/windows-settings.png" alt="Settings, Model: provider, model, API key and the model for Live." width="270">
  <img src="../../assets/windows/windows-settings-general.png" alt="Settings, General: the two shortcuts, spoken language, spoken replies, the Drop beside your pointer, start with Windows." width="270">
  <img src="../../assets/windows/windows-settings-safety.png" alt="Settings, Safety: Allow Drive mode (off), private app, keep history." width="270">
</p>

Screenshots from a real Windows desktop (a GitHub Actions runner, 96 dpi),
with two exceptions. The companion's own windows are left out of every
screen capture on purpose, so in the two companion shots its pixels, drawn
by the app's own code, are laid over a capture of the same spot. The
question card is the panel's page with sample data, rendered in Chromium. To
take the others again, run the *Windows screenshots* workflow
(`.github/workflows/screenshots.yml`,
[scripts/screenshots.ps1](scripts/screenshots.ps1)).

| What | How |
|---|---|
| Push to talk | Hold **Ctrl+Space**, speak, let go. The tray icon turns red while the microphone records (waveIn, PCM16 24 kHz mono, at most 60 s). The brain transcribes it and runs the task. |
| Live | **Live** in the panel or the tray menu: talk freely while the microphone and the screen stream to the live model, until you press **Stop** or Esc twice. The model is the *Live model* in Settings (empty: the brain's default). With *Spoken replies* on you hear its voice; while it talks it does not listen, since there is no echo cancelling. |
| The panel | A left click on the tray icon (or **Ctrl+Shift+Space**) opens a popover by the tray, styled like the macOS app's: status, a field to type a request (Enter sends it), a microphone button to hold while you speak, the modes, and a **Now** card with the running request's steps, Freefall's answer and a **Stop** button. Esc or a click elsewhere puts it away. It is one local page (`src/ui/panel.html`) in Microsoft Edge **WebView2**, which Windows 10 and 11 already have; it loads nothing from the network, cannot navigate and never sees a saved key. Without the WebView2 Runtime the app uses plain Windows forms instead, with fewer settings. |
| Modes | **Dry-run** (default: plans and shows, acts on nothing), **Guide** (shows you where to click, never acts), **Background** (acts only inside the private app, without moving your pointer; needs a private app), **Drive** (uses your real pointer and keyboard; off until you allow it in Settings, Safety). |
| Risky steps | Before a step the safety gate calls risky (sending, deleting, paying...) the panel asks: **Do it** or **Don't**. No answer within 20 seconds means no. Nothing else runs while it asks, so the agent cannot answer for you, and *Do it* only counts once the question has been on screen for a moment. |
| Drive | Works only with the brain the app started itself: the app proves that to the brain with a one-time token (HMAC-SHA256; the token never crosses the socket), and no other program can use that brain. While a request runs, the panel does not accept changes to the modes or settings. `open` starts apps by their Start menu name, and your own folders; never a path, an address or a command line. |
| Guide | The Drop flies to the spot and points at it with a label; circles, arrows and boxes appear around things. They stay for 8 seconds, and never take a click. The answer is on the panel's card. |
| The companion | Between requests a small Drop stays beside your pointer, in the colour of the tray icon. Before each action it flies to the spot and points at it: *Would click* in dry run, *Click* when it acts. Freefall waits until it has landed. It is click-through, never takes focus, and Windows leaves it out of screen capture, so the model never sees it. Switches: *Show where Freefall acts*, *The Drop beside your pointer*. |
| Spoken replies | Settings, General (off by default): answers are read aloud with the voice of Windows, on this computer. |
| History | The last 100 requests with their steps and results, in `%LOCALAPPDATA%\Freefall\history.json`, on this computer only. Search, details, *Replay in Dry-run*, *Clear*; or turn it off in Settings, Safety. Recordings are never kept. |
| Private app | Settings, Safety: the program's name (for example `notepad`). Freefall then sees and acts in that app's windows only. Empty: the whole primary screen. |
| Model and key | Settings, Model: pick a provider, edit `vendor:model`, paste the key. The first start opens this page. Keys go to the **Windows Credential Manager** (`Freefall/<ENV NAME>`, this user, this computer) and reach only the brain the app starts, as its environment. Keys exported in your own environment are not passed on. |
| Start with Windows | Settings, General (off by default): one value named `Freefall` in this user's `Run` key. |
| Brain | Started once at launch from the install (`brain\python`), restarted when you save new settings (*Restart brain* in the menu does it by hand). A brain that already listens on the port is used as it is, without Drive. It stops when the app quits. |
| Stop | Esc twice stops everything, in every mode; the panel's **Stop** button does the same. In Drive, your own click or key press also takes over. |
| Status | The tray icon is the Drop: grey (starting), orange (ready), red (listening), amber (working). With the panel closed the result shows as a notification. Details go to `%LOCALAPPDATA%\Freefall\app.log` (*Open log*). |
| Settings file | `%APPDATA%\Freefall\settings.json` (no keys in it). WebView2 keeps its cache in `%LOCALAPPDATA%\Freefall\WebView2`. |

Only one copy runs per user session; starting it again says where the
first one is.

## Build and test

```
make test-windows                 # every OS-neutral part of the client and the app, on any OS
make check-windows                # the Win32 parts type-check for x86_64-pc-windows-msvc
cargo build --release --manifest-path clients/Cargo.toml -p freefall-windows-app   # on Windows
```

What decides something is OS-neutral and unit-tested: settings, shortcuts,
providers and keys, the brain command, the state machine, the questions, the
history, what `open` may open, the drawings, the companion's flight and the
panel's messages. The `win` module only calls Windows.

What has run where:

- On a real Windows desktop (CI): the tray menu, the panel with a dry-run
  request, Settings and History; Background mode through UI Automation; a
  Drive session that clicks and types with the real pointer and keyboard; a
  question that holds back the next click.
- Against the real brain (any OS, fake model): the owner proof, Drive
  consent, and a risky step that runs only after a yes.
- Not yet tried on a real desktop: push to talk and Live with a microphone
  and a real model, spoken replies, saving keys, start with Windows. Please
  report what you find.

The MSI (`../windows/packaging/build-msi.ps1`) puts `freefall-app.exe` in
`bin\` and makes it the Start menu entry **Freefall**; the console launcher
stays as **Freefall (command line)**.

## Not there yet

Next to the macOS app: Guide's richer drawings (numbered steps, cards, pen),
routines and memory notes, inserting an answer into the front app, echo
cancelling in Live, more than the primary screen, update checks, and a signed
installer.
