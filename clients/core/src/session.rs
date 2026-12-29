//! One client session with the brain: send frames and element tables, run the
//! brain's commands through the mode gate, answer confirmations and queries.
//!
//! Defaults are the safe ones: dry-run mode (plan, post nothing), full-screen
//! capture unless the user picks Private mode, confirmations denied by a
//! client without UI, Esc twice stops everything.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};

use crate::backend::{AxAction, Backends};
use crate::lines::{self, Line};
use crate::media::{self, MediaKind};
use crate::owner;
use crate::plan::{self, Mapping};
use crate::privacy::{self, CaptureScope, FrameGuard, TargetBinding};
use crate::protocol::*;
use crate::safety::{self, ConfirmPolicy, Decision, InputArbiter, UserEvent};
use crate::show::{self, ShowObserver};
use crate::transport::{Incoming, Transport};

#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// `client` in session.create, e.g. "freefall-windows/0.2".
    pub client_name: String,
    pub mode: Mode,
    pub scope: CaptureScope,
    pub drive_consent: bool,
    pub confirm: ConfirmPolicy,
    /// `platform` in session.create (macos, windows, linux): the brain plans
    /// ctrl shortcuts on Windows and Linux. From the client name by default.
    pub platform: Option<String>,
    /// The token the app gave the brain it started. Proved in session.create;
    /// the session refuses a brain that cannot prove it back.
    pub owner_token: Option<String>,
}

impl ClientConfig {
    pub fn new(client_name: &str) -> Self {
        ClientConfig {
            client_name: client_name.to_string(),
            mode: Mode::DryRun,
            scope: CaptureScope::FullScreen { display: 1 },
            drive_consent: false,
            confirm: ConfirmPolicy::Deny,
            platform: platform_of(client_name).map(str::to_string),
            owner_token: None,
        }
    }
}

/// Drains the user's input since the last call (the OS monitor).
pub type UserMonitor = Box<dyn FnMut() -> Vec<UserEvent>>;

/// Where the agent is about to act, for an on-screen marker: global points
/// (physical pixels on Windows), told just before the input goes out, or
/// instead of it in dry run.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionMark {
    pub x: f64,
    pub y: f64,
    /// Where a drag ends.
    pub to: Option<(f64, f64)>,
    /// The command's verb: click, drag, scroll, press, type...
    pub verb: String,
    /// Dry run: shown, never done.
    pub planned_only: bool,
}

/// Told about every action that has a place on screen.
pub type ActionObserver = Box<dyn FnMut(&ActionMark)>;

/// The marker for planned events: the first pointer position, and the last
/// one when it differs (a drag). None for keys and text, which have no place.
pub fn mark_for(verb: &str, events: &[plan::PlannedEvent], planned_only: bool) -> Option<ActionMark> {
    let points: Vec<(f64, f64)> = events
        .iter()
        .filter_map(|e| match e {
            plan::PlannedEvent::MouseMove { x, y } => Some((*x, *y)),
            _ => None,
        })
        .collect();
    let (&first, &last) = (points.first()?, points.last()?);
    Some(ActionMark {
        x: first.0,
        y: first.1,
        to: (last != first).then_some(last),
        verb: verb.to_string(),
        planned_only,
    })
}

/// The first word of a command line, as the marker's label.
fn verb_of(line: &str) -> String {
    line.split_whitespace()
        .next()
        .unwrap_or_default()
        .chars()
        .take(16)
        .collect()
}

/// Asks the user before a risky step. Never blocks: the session keeps
/// answering the brain and watching for Esc twice while the question is open.
pub trait Confirmer {
    /// Show the question. It is answered no after `wait`.
    fn ask(&mut self, summary: &str, wait: Duration);
    /// The user's answer, once there is one.
    fn answer(&mut self) -> Option<bool>;
    /// The question is over (answered, timed out, withdrawn or stopped).
    fn close(&mut self);
}

/// How long a question stays open at most; no answer means no.
pub const CONFIRM_WAIT: Duration = Duration::from_secs(20);
/// After the user answered, their hand still moves: pointer moves do not
/// count as taking over for this long. Clicks and keys do.
const ANSWER_GRACE: Duration = Duration::from_millis(800);

struct PendingConfirm {
    confirm_id: String,
    cmd_id: Option<String>,
    until: Instant,
}

/// Opens an app or folder by name.
pub type Opener = Box<dyn FnMut(&str) -> Result<&'static str, String>>;
/// Hears each `say` line as it arrives.
pub type SayObserver = Box<dyn FnMut(&str)>;

const KEEP_FRAMES: usize = 16;
/// Push to talk audio per media frame: 100 ms of PCM16 at 24 kHz mono.
pub const AUDIO_CHUNK_BYTES: usize = 4800;
const KEEP_TABLES: usize = 8;

const POINTER_REFUSAL_HINT: &str =
    "Background pointer input refused. Check that the requested point is inside the target window and unobstructed.";
const KEYBOARD_REFUSAL_HINT: &str = "Background keyboard/text input refused. Check that the target window is still open and the intended field is selected.";

struct InputRefusal {
    cmd_id: String,
    hint: &'static str,
}

/// Only attribute refusals when the plan identifies exactly one input family.
fn refusal_hint(events: &[plan::PlannedEvent]) -> Option<&'static str> {
    let (mut pointer, mut keys) = (false, false);
    for e in events {
        match e {
            plan::PlannedEvent::MouseMove { .. }
            | plan::PlannedEvent::MouseDown { .. }
            | plan::PlannedEvent::MouseUp { .. }
            | plan::PlannedEvent::Scroll { .. } => pointer = true,
            plan::PlannedEvent::KeyDown { .. }
            | plan::PlannedEvent::KeyUp { .. }
            | plan::PlannedEvent::Unicode { .. } => keys = true,
            plan::PlannedEvent::Sleep { .. } => {}
        }
    }
    match (pointer, keys) {
        (true, false) => Some(POINTER_REFUSAL_HINT),
        (false, true) => Some(KEYBOARD_REFUSAL_HINT),
        _ => None,
    }
}

pub struct Client<T: Transport> {
    pub cfg: ClientConfig,
    t: T,
    b: Backends,
    started: Instant,
    ids: u64,
    pub session: Option<String>,
    seq: u32,
    /// Sequence of push to talk audio frames, apart from screen frames.
    audio_seq: u32,
    frames: VecDeque<(u32, Mapping)>,
    guard: FrameGuard,
    tables: VecDeque<(String, Vec<AxElement>)>,
    last_table: Option<(Vec<AxElement>, [u32; 2])>,
    table_serial: u32,
    arbiter: InputArbiter,
    /// Commands not finished yet, the running one first.
    queue: VecDeque<WireCommand>,
    /// When the `wait` at the front of the queue is over.
    wake: Option<Instant>,
    /// Results not sent yet.
    finished: Vec<CommandResult>,
    stopped: bool,
    /// Set until the brain has proved it is the one the app started.
    unproven: bool,
    /// The OS user-input monitor (low-level hooks on Windows), polled between
    /// brain messages and before every command, so takeover and Esc twice
    /// fire while a batch runs.
    monitor: Option<UserMonitor>,
    /// The on-screen marker, told where each action lands.
    on_action: Option<ActionObserver>,
    on_show: Option<ShowObserver>,
    on_say: Option<SayObserver>,
    opener: Option<Opener>,
    /// Asks the user; without one `cfg.confirm` answers.
    confirmer: Option<Box<dyn Confirmer>>,
    pending: Option<PendingConfirm>,
    answered: Option<Instant>,
    /// The agent's voice (PCM16 24 kHz mono) not taken yet, in Live.
    pub voice: Vec<u8>,
    /// Local-only notes (never sent to the brain or a model).
    pub log: Vec<String>,
    pub said: Vec<String>,
    pub labels: Vec<String>,
    pub results: Vec<CommandResult>,
    /// Local Windows diagnostics, kept separate from the session log and wire results.
    refusals: Vec<InputRefusal>,
}

impl<T: Transport> Client<T> {
    pub fn new(cfg: ClientConfig, t: T, b: Backends) -> Self {
        let guard = FrameGuard::new(&cfg.scope);
        Client {
            cfg,
            t,
            b,
            started: Instant::now(),
            ids: 0,
            session: None,
            seq: 0,
            audio_seq: 0,
            frames: VecDeque::new(),
            guard,
            tables: VecDeque::new(),
            last_table: None,
            table_serial: 0,
            arbiter: InputArbiter::new(),
            queue: VecDeque::new(),
            wake: None,
            finished: Vec::new(),
            stopped: false,
            unproven: false,
            monitor: None,
            on_action: None,
            on_show: None,
            on_say: None,
            opener: None,
            confirmer: None,
            pending: None,
            answered: None,
            voice: Vec::new(),
            log: Vec::new(),
            said: Vec::new(),
            labels: Vec::new(),
            results: Vec::new(),
            refusals: Vec::new(),
        }
    }

    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }

    fn send(&mut self, kind: &str, data: &impl Serialize) -> Result<(), String> {
        self.ids += 1;
        let text = encode(kind, self.session.as_deref(), self.now(), self.ids, data);
        self.t.send_text(text)
    }

    fn binding(&self) -> Option<TargetBinding> {
        self.cfg.scope.binding()
    }

    /// Send `session.create` and wait for `session.created`.
    pub fn start(&mut self, timeout: Duration) -> Result<SessionCreated, String> {
        let mut modes = vec![Mode::DryRun];
        if self.cfg.mode != Mode::DryRun {
            modes.push(self.cfg.mode);
        }
        let target_app = match &self.cfg.scope {
            CaptureScope::Private { name, .. } => Some(name.clone()),
            CaptureScope::FullScreen { .. } => None,
        };
        let mut capabilities = vec![CAPABILITIES[0].to_string()];
        if target_app.is_some() {
            capabilities.push(CAPABILITIES[1].to_string()); // element tables need a bound target
        }
        // The brain uses the first display until the frame metadata arrives.
        let mut displays = self.b.capture.displays();
        if self.cfg.platform.as_deref() == Some("windows")
            && let CaptureScope::Private { display, .. } = self.cfg.scope
            && let Some(index) = displays.iter().position(|d| d.id == display)
        {
            displays[..=index].rotate_right(1);
        }
        let owner = match &self.cfg.owner_token {
            Some(token) => {
                let nonce = owner::random_hex()?;
                let proof = owner::app_proof(token, &nonce);
                Some((token.clone(), nonce, proof))
            }
            None => None,
        };
        let create = SessionCreate {
            client: self.cfg.client_name.clone(),
            displays,
            modes,
            mode: self.cfg.mode,
            input_backend: if self.cfg.mode.posts_nothing() {
                "dry-run".into()
            } else {
                self.b.input.name().into()
            },
            target_app,
            capabilities,
            drive_consent: (self.cfg.mode == Mode::Drive).then_some(self.cfg.drive_consent),
            platform: self.cfg.platform.clone(),
            owner_nonce: owner.as_ref().map(|(_, n, _)| n.clone()),
            owner_proof: owner.as_ref().map(|(_, _, p)| p.clone()),
        };
        self.unproven = owner.is_some();
        self.send(ev::SESSION_CREATE, &create)?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(BrainEvent::SessionCreated(c)) = self.pump(deadline - Instant::now())? {
                if let Some((token, nonce, _)) = &owner
                    && !c
                        .owner_proof
                        .as_deref()
                        .is_some_and(|p| owner::brain_proved(token, nonce, p))
                {
                    return Err("the brain on this port is not the one Freefall started".into());
                }
                self.unproven = false;
                return Ok(c);
            }
        }
        Err("no session.created from the brain".into())
    }

    pub fn send_text(&mut self, text: &str) -> Result<(), String> {
        self.send(ev::INPUT_TEXT_APPEND, &json!({ "text": text }))
    }

    /// Send one push to talk recording: PCM16 little endian, 24 kHz mono, in
    /// media frames of at most [`AUDIO_CHUNK_BYTES`], then `input.audio.end`.
    /// The brain transcribes it and starts the task as if it was typed.
    pub fn send_audio(&mut self, pcm16: &[u8]) -> Result<(), String> {
        if pcm16.len() % 2 != 0 {
            return Err("push to talk audio must be whole PCM16 samples".into());
        }
        self.stream_audio(pcm16)?;
        self.send(ev::INPUT_AUDIO_END, &json!({}))
    }

    /// Microphone audio for Live: the same frames, with no end.
    pub fn stream_audio(&mut self, pcm16: &[u8]) -> Result<(), String> {
        for chunk in pcm16.chunks(AUDIO_CHUNK_BYTES) {
            let seq = self.audio_seq;
            self.audio_seq = self.audio_seq.wrapping_add(1);
            self.t
                .send_binary(media::encode(MediaKind::AudioIn, self.now(), seq, chunk))?;
        }
        Ok(())
    }

    /// Start Live: the microphone and the screen go to the live model until
    /// `stop_live`. `speak` asks for its voice.
    pub fn start_live(&mut self, provider: Option<&str>, speak: bool) -> Result<(), String> {
        self.send(ev::LIVE_START, &json!({ "provider": provider, "speak": speak }))
    }

    pub fn stop_live(&mut self) -> Result<(), String> {
        self.voice.clear();
        self.send(ev::LIVE_STOP, &json!({}))
    }

    /// Capture and send one frame if the scope allows it, then the target's
    /// element table (Private mode). Returns whether a frame was sent.
    pub fn capture_once(&mut self) -> Result<bool, String> {
        if self.stopped || self.guard.tripped().is_some() {
            return Ok(false);
        }
        // Live layout first (#748): bounds, windows and input must agree
        // with the OS right now, not with startup coordinates.
        self.b.capture.refresh();
        let display = self.cfg.scope.display();
        let bounds = self.b.capture.display_bounds(display).ok_or("unknown display")?;
        let windows = self.b.capture.windows();
        let plan = match privacy::plan_capture(&self.cfg.scope, bounds, &windows) {
            Ok(p) => p,
            Err(why) => {
                self.log.push(format!("no frame: {why:?}"));
                return Ok(false);
            }
        };
        // Commands run in this same loop, so every input acknowledged so far
        // was posted before this instant and none during the grab.
        let captured = self.now();
        let frame = self.b.capture.grab(display, &plan)?;
        if !self.guard.allow(frame.owner, self.b.probe.as_ref()) {
            self.log
                .push(format!("capture stopped: {}", self.guard.tripped().unwrap_or("guard")));
            return Ok(false);
        }
        self.seq += 1;
        let seq = self.seq;
        let size = [frame.width, frame.height];
        self.t
            .send_binary(media::encode(MediaKind::ScreenFrame, self.now(), seq, &frame.jpeg))?;
        let private = plan.keep.is_some();
        let meta = FrameMeta {
            seq,
            width: frame.width,
            height: frame.height,
            display,
            scale: frame.width as f64 / plan.region[2],
            changed_rect: None,
            region: private.then_some(plan.region),
            windows: plan.windows,
            captured: Some(captured),
        };
        self.send(ev::FRAME_META, &meta)?;
        self.frames.push_back((
            seq,
            Mapping {
                region: plan.region,
                frame: size,
            },
        ));
        while self.frames.len() > KEEP_FRAMES {
            self.frames.pop_front();
        }
        if let Some(target) = self.binding() {
            self.send_table(target, seq, plan.region, size)?;
        }
        Ok(true)
    }

    fn send_table(&mut self, target: TargetBinding, seq: u32, region: [f64; 4], size: [u32; 2]) -> Result<(), String> {
        let tree = self.b.ax.tree(target, region, size)?;
        let (elements, truncated) = privacy::element_table(&tree, target, size);
        if self.last_table.as_ref() == Some(&(elements.clone(), size))
            && let Some((table, _)) = self.tables.back()
        {
            let table = table.clone();
            return self.send(
                ev::AX_ELEMENTS,
                &AxElements {
                    table,
                    frame_seq: seq,
                    frame: size,
                    elements: None,
                    truncated: None,
                    unchanged: Some(true),
                },
            );
        }
        self.table_serial += 1;
        let table = format!("t{}", self.table_serial);
        self.tables.push_back((table.clone(), elements.clone()));
        while self.tables.len() > KEEP_TABLES {
            self.tables.pop_front();
        }
        self.last_table = Some((elements.clone(), size));
        self.send(
            ev::AX_ELEMENTS,
            &AxElements {
                table,
                frame_seq: seq,
                frame: size,
                elements: Some(elements),
                truncated: truncated.then_some(true),
                unchanged: None,
            },
        )
    }

    /// Receive and handle at most one message, and carry on after a `wait`
    /// that is over. Returns early when a `wait` ends before `timeout`.
    pub fn pump(&mut self, timeout: Duration) -> Result<Option<BrainEvent>, String> {
        self.settle_confirm()?;
        let left = |t: Instant| t.saturating_duration_since(Instant::now());
        let timeout = self.wake.map_or(timeout, |t| timeout.min(left(t)));
        let text = match self.t.recv(timeout)? {
            // Only when nothing has arrived: a stop already sent comes first.
            None => return self.run_queue().map(|_| None),
            Some(Incoming::Binary(b)) => {
                if !self.stopped
                    && let Ok((MediaKind::VoiceOut, _, _, pcm)) = media::decode(&b)
                {
                    self.voice.extend_from_slice(pcm);
                }
                return Ok(None);
            }
            Some(Incoming::Closed) => return Err("brain closed the session".into()),
            Some(Incoming::Text(t)) => t,
        };
        let event = BrainEvent::parse(&text)?;
        self.handle(&event)?;
        Ok(Some(event))
    }

    fn handle(&mut self, event: &BrainEvent) -> Result<(), String> {
        match event {
            BrainEvent::SessionCreated(c) => self.session = Some(c.session.clone()),
            BrainEvent::Label(l) => {
                if matches!(l.label.as_str(), "Paused" | "Listening") {
                    // The task ended. As on macOS, what is left never runs and
                    // nothing stays held; the brain forgets its holds here too.
                    self.queue.clear();
                    self.wake = None;
                    self.close_confirm(false)?;
                    self.release_input();
                }
                self.labels.push(l.label.clone());
            }
            BrainEvent::Say(s) => {
                self.said.push(s.text.clone());
                if let Some(say) = self.on_say.as_mut().filter(|_| !self.stopped) {
                    say(&s.text);
                }
            }
            BrainEvent::Error(e) => self.log.push(format!("brain error {}: {}", e.code, e.message)),
            // Whoever has the port could send these before it proves itself.
            BrainEvent::Commands(_) | BrainEvent::ConfirmRequest(_) if self.unproven => {
                self.log.push("ignored a command from an unproven brain".into());
            }
            BrainEvent::Commands(c) => {
                self.queue.extend(c.cmds.iter().cloned());
                self.run_queue()?;
            }
            BrainEvent::ConfirmRequest(r) if self.confirmer.is_some() && !self.stopped => {
                self.close_confirm(false)?; // one question at a time
                let asked = if r.countdown_s.is_finite() {
                    r.countdown_s.max(0.0)
                } else {
                    0.0
                };
                let wait = CONFIRM_WAIT.min(Duration::from_secs_f64(asked.min(3600.0)));
                self.pending = Some(PendingConfirm {
                    confirm_id: r.confirm_id.clone(),
                    cmd_id: r.cmd_id.clone(),
                    until: Instant::now() + wait,
                });
                self.log.push(format!("confirm asked: {}", r.summary));
                if let Some(c) = self.confirmer.as_mut() {
                    c.ask(&r.summary, wait);
                }
            }
            BrainEvent::SafetyFinished(s) => {
                let same = |p: &PendingConfirm| p.cmd_id.is_some() && p.cmd_id == s.cmd_id;
                if s.withdrawn == Some(true) && self.pending.as_ref().is_some_and(same) {
                    self.close_confirm(false)?;
                }
            }
            BrainEvent::LiveActivity(a) if a.interrupted => self.voice.clear(),
            BrainEvent::ConfirmRequest(r) => {
                let approved = self.cfg.confirm == ConfirmPolicy::Approve && !self.stopped;
                self.log.push(format!("confirm {:?}: {}", approved, r.summary));
                self.send(
                    ev::CONFIRM_REPLY,
                    &ConfirmReply {
                        confirm_id: r.confirm_id.clone(),
                        approved,
                    },
                )?;
            }
            BrainEvent::AxQuery(q) => {
                // Only the bound target's elements; without one, nothing (no other app is read).
                let (elements, frame) = match (self.binding(), self.frames.back().map(|(_, m)| *m)) {
                    (Some(target), Some(m)) => {
                        let tree = self.b.ax.tree(target, m.region, m.frame)?;
                        (privacy::element_table(&tree, target, m.frame).0, Some(m.frame))
                    }
                    _ => (Vec::new(), None),
                };
                let app = match &self.cfg.scope {
                    CaptureScope::Private { name, .. } => Some(name.clone()),
                    CaptureScope::FullScreen { .. } => None,
                };
                self.send(
                    ev::AX_RESULT,
                    &AxResult {
                        query_id: q.query_id.clone(),
                        app,
                        elements,
                        frame,
                    },
                )?;
            }
            BrainEvent::TaskUpdated(_)
            | BrainEvent::LiveState(_)
            | BrainEvent::LiveTranscript(_)
            | BrainEvent::LiveActivity(_)
            | BrainEvent::Other(_) => {}
        }
        Ok(())
    }

    /// Answer an open question once the user has, or its time is up.
    fn settle_confirm(&mut self) -> Result<(), String> {
        let Some(until) = self.pending.as_ref().map(|p| p.until) else {
            return Ok(());
        };
        let answer = self.confirmer.as_mut().and_then(|c| c.answer());
        if answer.is_none() && Instant::now() < until {
            return Ok(());
        }
        // The click that answered is no takeover: read it while the question
        // is still open. Esc twice in the same breath still stops.
        self.poll_user()?;
        self.close_confirm(answer == Some(true) && !self.stopped)?;
        self.answered = Some(Instant::now());
        Ok(())
    }

    /// Close the open question, if any, with this answer.
    fn close_confirm(&mut self, approved: bool) -> Result<(), String> {
        let Some(p) = self.pending.take() else {
            return Ok(());
        };
        if let Some(c) = self.confirmer.as_mut() {
            c.close();
        }
        self.log.push(format!("confirm answered: {approved}"));
        self.send(
            ev::CONFIRM_REPLY,
            &ConfirmReply {
                confirm_id: p.confirm_id,
                approved,
            },
        )
    }

    /// Run queued commands up to a `wait` that is not over, and send their
    /// results. It never sleeps: frames, queries and stop go on meanwhile.
    fn run_queue(&mut self) -> Result<(), String> {
        // Nothing the agent does may reach the screen while a question is
        // open: it must never be able to answer it itself.
        if self.pending.is_some() {
            return Ok(());
        }
        while let Some(c) = self.queue.front().cloned() {
            // The user moves first: a takeover or Esc twice since the last
            // command NACKs the rest, which then never run.
            if self.poll_user()? != Decision::Ignore {
                break;
            }
            if let Ok(Line::Wait { ms }) = lines::parse(&c.line)
                && !self.stopped
            {
                let now = Instant::now();
                if now < *self.wake.get_or_insert(now + Duration::from_millis(ms)) {
                    break;
                }
                self.wake = None;
            }
            let result = self.execute(&c);
            self.finished.push(result);
            self.queue.pop_front();
        }
        self.send_results()
    }

    fn send_results(&mut self) -> Result<(), String> {
        if self.finished.is_empty() {
            return Ok(());
        }
        let results = std::mem::take(&mut self.finished);
        self.results.extend(results.iter().cloned());
        self.send(ev::COMMAND_RESULTS, &CommandResults { results })
    }

    fn execute(&mut self, c: &WireCommand) -> CommandResult {
        let outcome = self.run(c);
        let at = self.now();
        match outcome {
            Ok(observed) => CommandResult {
                cmd_id: c.cmd_id.clone(),
                ok: true,
                at,
                error: None,
                observed: Some(observed),
            },
            Err(error) => CommandResult {
                cmd_id: c.cmd_id.clone(),
                ok: false,
                at,
                error: Some(error),
                observed: None,
            },
        }
    }

    fn run(&mut self, c: &WireCommand) -> Result<Value, String> {
        if self.stopped {
            return Err("bad_command: stopped by the user".into());
        }
        if let Some(drawing) = show::parse(&c.line) {
            return self.show(c, &drawing);
        }
        let line = lines::parse(&c.line).map_err(|e| format!("bad_command: {e}"))?;
        if !line.posts_input() {
            return Ok(json!({ "via": "noop" }));
        }
        let target = self.binding();
        safety::check_mode(self.cfg.mode, c.mode, self.cfg.drive_consent, target.is_some())?;
        if line.is_element() {
            return self.run_element(c, &line);
        }
        if matches!(&line, Line::Release { key } if key == "all") {
            if self.cfg.mode == Mode::DryRun {
                return Ok(json!({ "via": "dry-run", "planned": ["release all"] }));
            }
            // The brain's own `release all` ends a drag where the pointer is.
            let released = self.release(false);
            return Ok(json!({ "via": "hid-events", "released": released }));
        }
        if let Line::Open { target } = &line {
            return self.open(target);
        }
        let seq = c.frame_seq.or(c.seq).ok_or("no_frame_mapping")?;
        let mapping = self
            .frames
            .iter()
            .find(|(s, _)| *s == seq)
            .map(|(_, m)| *m)
            .ok_or("no_frame_mapping")?;
        let events = plan::plan(&line, &mapping)?;
        let dry = self.cfg.mode == Mode::DryRun;
        self.tell(mark_for(&verb_of(&c.line), &events, dry));
        if self.cfg.mode == Mode::DryRun {
            let planned: Vec<String> = events.iter().map(ToString::to_string).collect();
            return Ok(json!({ "via": "dry-run", "planned": planned }));
        }
        match self.b.input.post(&events, self.cfg.mode, target) {
            Ok(via) => Ok(json!({ "via": via })),
            Err(e) => {
                // Part of the events may have gone out: let go of anything
                // the agent still holds before reporting the failure.
                let released = self.release_input();
                if !released.is_empty() {
                    self.log.push(format!("released after a failed post: {released:?}"));
                }
                if self.cfg.platform.as_deref() == Some("windows")
                    && self.cfg.mode == Mode::Background
                    && e == "off_target_window"
                    && let Some(hint) = refusal_hint(&events)
                {
                    self.refusals.push(InputRefusal {
                        cmd_id: c.cmd_id.clone(),
                        hint,
                    });
                }
                Err(e)
            }
        }
    }

    /// Put a `point` or v1 ink line on the user's screen. It never acts.
    fn show(&mut self, c: &WireCommand, drawing: &show::Show) -> Result<Value, String> {
        if self.on_show.is_none() {
            return Ok(json!({ "via": "noop" }));
        }
        let seq = c.frame_seq.or(c.seq).ok_or("no_frame_mapping")?;
        let mapping = self
            .frames
            .iter()
            .find(|(s, _)| *s == seq)
            .map(|(_, m)| *m)
            .ok_or("no_frame_mapping")?;
        let table = match &c.element {
            Some(r) => self.tables.iter().find(|(t, _)| *t == r.table),
            None => self.tables.back(),
        };
        let centre = |n: u32| {
            let e = table?.1.iter().find(|e| e.n == Some(n))?;
            Some((e.x + e.w / 2, e.y + e.h / 2))
        };
        let shown = drawing.place(&mapping, centre)?;
        if let Some(observer) = self.on_show.as_mut() {
            observer(&shown);
        }
        Ok(json!({ "via": "overlay" }))
    }

    /// Let go of every key and button the agent holds (drive mode), as a stop
    /// does: a held mouse button goes back to where it went down first.
    /// Returns the names released; a failure is logged, never fatal.
    pub fn release_input(&mut self) -> Vec<String> {
        self.release(true)
    }

    fn release(&mut self, back: bool) -> Vec<String> {
        if self.cfg.mode.posts_nothing() {
            return Vec::new();
        }
        let res = if back {
            self.b.input.let_go()
        } else {
            self.b.input.release_all()
        };
        match res {
            Ok(names) => names,
            Err(e) => {
                self.log.push(format!("release failed: {e}"));
                Vec::new()
            }
        }
    }

    /// Tell `observer` where each action lands, just before it runs.
    pub fn set_action_observer(&mut self, observer: ActionObserver) {
        self.on_action = Some(observer);
    }

    fn tell(&mut self, mark: Option<ActionMark>) {
        if let (Some(mark), Some(observer)) = (mark, self.on_action.as_mut()) {
            observer(&mark);
        }
    }

    /// Tell `observer` about every `point` and ink line.
    pub fn set_show_observer(&mut self, observer: ShowObserver) {
        self.on_show = Some(observer);
    }

    /// Hand each `say` line to `observer` as it arrives.
    pub fn set_say_observer(&mut self, observer: SayObserver) {
        self.on_say = Some(observer);
    }

    /// Open apps and folders by name in Drive mode.
    pub fn set_opener(&mut self, opener: Opener) {
        self.opener = Some(opener);
    }

    /// Ask the user before a risky step instead of answering no.
    pub fn set_confirmer(&mut self, confirmer: Box<dyn Confirmer>) {
        self.confirmer = Some(confirmer);
    }

    /// The OS user-input monitor, polled between brain messages and before
    /// every command.
    pub fn set_user_monitor(&mut self, monitor: UserMonitor) {
        self.monitor = Some(monitor);
    }

    /// Feed everything the user did since the last poll to the session.
    /// Returns the strongest decision (KillAll over Interrupt over Ignore).
    pub fn poll_user(&mut self) -> Result<Decision, String> {
        let events = match self.monitor.as_mut() {
            Some(m) => m(),
            None => return Ok(Decision::Ignore),
        };
        let mut strongest = Decision::Ignore;
        for e in events {
            match self.on_user_event(e)? {
                Decision::KillAll => strongest = Decision::KillAll,
                Decision::Interrupt if strongest == Decision::Ignore => strongest = Decision::Interrupt,
                _ => {}
            }
        }
        Ok(strongest)
    }

    /// `open "name"`: no input events. A session with a target app opens only
    /// that app (`Notepad` is `notepad.exe`). Dry-run plans it. Only Drive
    /// opens (it brings a window to the front), and only with an opener.
    fn open(&mut self, name: &str) -> Result<Value, String> {
        let app = |s: &str| s.trim().to_lowercase().trim_end_matches(".exe").to_string();
        if let CaptureScope::Private { name: target, .. } = &self.cfg.scope
            && app(name) != app(target)
        {
            return Err("off_target_app".into());
        }
        if self.cfg.mode == Mode::DryRun {
            return Ok(json!({ "via": "dry-run", "planned": ["open"] }));
        }
        match self.opener.as_mut() {
            Some(open) if self.cfg.mode == Mode::Drive => open(name).map(|via| json!({ "via": via })),
            Some(_) => Err("bad_command: open brings a window to the front; it needs Drive mode".into()),
            None => Err("bad_command: this client cannot open apps or folders yet".into()),
        }
    }

    fn run_element(&mut self, c: &WireCommand, line: &Line) -> Result<Value, String> {
        let target = self.binding().ok_or("no_target_app")?;
        let r = c.element.as_ref().ok_or("bad_command: element line without a table")?;
        let n = match line {
            Line::PressElement { n } | Line::TypeElement { n, .. } | Line::FocusElement { n } => *n,
            _ => unreachable!(),
        };
        if n != r.n {
            return Err("bad_command: element id differs from the table reference".into());
        }
        let (_, table) = self.tables.iter().find(|(t, _)| *t == r.table).ok_or("stale_target")?;
        let el = table.iter().find(|e| e.n == Some(n)).cloned().ok_or("stale_target")?;
        // Re-read: the element must still be there with the same role, name and frame.
        let m = self.frames.back().map(|(_, m)| *m).ok_or("no_frame_mapping")?;
        let tree = self.b.ax.tree(target, m.region, m.frame)?;
        let (now, _) = privacy::element_table(&tree, target, m.frame);
        let same = |e: &AxElement| {
            e.role == el.role
                && (
                    e.title.as_ref(),
                    e.label.as_ref(),
                    e.placeholder.as_ref(),
                    e.id.as_ref(),
                ) == (
                    el.title.as_ref(),
                    el.label.as_ref(),
                    el.placeholder.as_ref(),
                    el.id.as_ref(),
                )
                && (e.x - el.x).abs() <= 1
                && (e.y - el.y).abs() <= 1
                && (e.w - el.w).abs() <= 1
                && (e.h - el.h).abs() <= 1
        };
        let current = now.into_iter().find(same).ok_or("stale_target")?;
        let action = match line {
            Line::PressElement { .. } => AxAction::Press,
            Line::FocusElement { .. } => AxAction::Focus,
            Line::TypeElement { text, .. } => AxAction::Insert(text.clone()),
            _ => unreachable!(),
        };
        if current.enabled == Some(false) && action != AxAction::Focus {
            return Err("element_disabled".into());
        }
        // Background mode must not steal foreground focus (#747): a Focus
        // action (or Press on a text field, which focuses) is refused
        // recoverably so the planner can use coordinates or ask for Drive.
        // Dry-run above already planned it without posting anything.
        if self.cfg.mode == Mode::Background
            && (matches!(action, AxAction::Focus)
                || (matches!(action, AxAction::Press)
                    && matches!(current.role.as_str(), "field" | "combobox" | "document")))
        {
            return Err(
                "background_focus: focusing would steal the foreground in Background mode; use coordinates or Drive mode"
                    .into(),
            );
        }
        // The element's centre, for the marker.
        let centre = m.to_global(current.x + current.w / 2, current.y + current.h / 2).ok();
        let dry = self.cfg.mode == Mode::DryRun;
        let verb = verb_of(&c.line);
        self.tell(centre.map(|(x, y)| ActionMark {
            x,
            y,
            to: None,
            verb,
            planned_only: dry,
        }));
        let read_back = json!({ "role": current.role, "title": current.title, "label": current.label });
        if self.cfg.mode == Mode::DryRun {
            let verb = match action {
                AxAction::Press => "press",
                AxAction::Focus => "focus",
                AxAction::Insert(_) => "insert",
            };
            return Ok(json!({ "via": "dry-run", "planned": [format!("ax {verb} #{n}")], "element": read_back }));
        }
        let via = self.b.ax.act(target, &current, &action)?;
        Ok(json!({ "via": via, "element": read_back }))
    }

    /// Feed one user input event from the OS monitor. Esc twice stops the
    /// session for good; other user input NACKs what is in flight.
    ///
    /// Takeover follows the macOS client: it applies while commands are in
    /// flight or the agent holds a key or button, and not in background or
    /// guide mode (the user keeps working elsewhere there). Esc twice applies
    /// in every mode. Both let go of whatever the agent holds.
    pub fn on_user_event(&mut self, e: UserEvent) -> Result<Decision, String> {
        // While a question is open the user is answering it, not taking over;
        // right after it their hand may still move.
        if matches!(e.kind, safety::UserEventKind::MouseMove)
            && self.answered.is_some_and(|t| t.elapsed() < ANSWER_GRACE)
        {
            return Ok(Decision::Ignore);
        }
        let interrupts = !matches!(self.cfg.mode, Mode::Background | Mode::Guide) && self.pending.is_none();
        let busy = interrupts && (!self.queue.is_empty() || !self.b.input.held().is_empty());
        let d = self.arbiter.observe(e, busy);
        let scope = match d {
            Decision::Ignore => return Ok(d),
            Decision::Interrupt => NackScope::UserInput,
            Decision::KillAll => {
                self.stopped = true;
                self.voice.clear();
                self.close_confirm(false)?;
                NackScope::Escape
            }
        };
        let released = self.release_input();
        self.wake = None;
        let cmd_ids: Vec<String> = self.queue.drain(..).map(|c| c.cmd_id).collect();
        let at = self.now();
        self.finished.extend(cmd_ids.iter().map(|id| CommandResult {
            cmd_id: id.clone(),
            ok: false,
            at,
            error: Some("bad_command: interrupted by the user".into()),
            observed: None,
        }));
        let nack = InputNack {
            scope,
            cmd_ids,
            released,
        };
        self.send(ev::INPUT_NACK, &nack)?;
        self.send_results()?;
        Ok(d)
    }

    /// `client.state` with the pointer and held keys. `frontmost` is the
    /// frontmost app instance; only the target's name is ever sent.
    pub fn send_state(
        &mut self,
        held: Vec<String>,
        pointer: Point,
        frontmost: Option<TargetBinding>,
    ) -> Result<(), String> {
        let state = ClientState {
            held,
            frontmost_app: privacy::frontmost_for_wire(frontmost, &self.cfg.scope),
            pointer,
            drive_consent: (self.cfg.mode == Mode::Drive).then_some(self.cfg.drive_consent),
        };
        self.send(ev::CLIENT_STATE, &state)
    }

    /// The CLI prints these once at exit, after releasing input.
    pub fn refusal_hints(&self) -> impl Iterator<Item = String> + '_ {
        self.refusals.iter().map(|r| format!("{}: {}", r.cmd_id, r.hint))
    }
}

/// Exit, an error or a panic: never leave a key or button down.
impl<T: Transport> Drop for Client<T> {
    fn drop(&mut self) {
        let _ = self.release_input();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_hint_needs_one_unambiguous_input_family() {
        use crate::lines::parse;
        use crate::plan::plan;
        let m = Mapping {
            region: [0.0, 0.0, 10.0, 10.0],
            frame: [10, 10],
        };
        let planned = |l: &str| plan(&parse(l).unwrap(), &m).unwrap();
        assert_eq!(refusal_hint(&planned("click 1 1")), Some(POINTER_REFUSAL_HINT));
        assert_eq!(refusal_hint(&planned(r#"type "x""#)), Some(KEYBOARD_REFUSAL_HINT));
        assert_eq!(refusal_hint(&planned("press a")), Some(KEYBOARD_REFUSAL_HINT));
        assert_eq!(refusal_hint(&planned("wait 10")), None, "sleeps only");
        assert_eq!(refusal_hint(&[]), None, "nothing to post");
        let mixed = [planned("click 1 1"), planned("press a")].concat();
        assert_eq!(refusal_hint(&mixed), None, "both families: no guess");
    }

    #[test]
    fn push_to_talk_audio_goes_in_chunks_then_ends() {
        use crate::fakes;
        use crate::transport::{Incoming, Transport, mem_pair};
        let (transport, mut brain) = mem_pair();
        let mut c = Client::new(ClientConfig::new("test"), transport, fakes::backends(None).0);
        let pcm = vec![0u8; AUDIO_CHUNK_BYTES * 2 + 10];
        c.send_audio(&pcm).unwrap();
        let mut sizes = Vec::new();
        let mut seqs = Vec::new();
        loop {
            match brain.recv(Duration::from_millis(100)).unwrap() {
                Some(Incoming::Binary(b)) => {
                    let (kind, _, seq, payload) = media::decode(&b).unwrap();
                    assert_eq!(kind, MediaKind::AudioIn);
                    sizes.push(payload.len());
                    seqs.push(seq);
                }
                Some(Incoming::Text(t)) => {
                    assert!(t.contains(ev::INPUT_AUDIO_END), "{t}");
                    break;
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(sizes, [AUDIO_CHUNK_BYTES, AUDIO_CHUNK_BYTES, 10]);
        assert_eq!(seqs, [0, 1, 2]);
        assert!(c.send_audio(&[0u8; 3]).is_err(), "half a sample");
    }

    #[test]
    fn marks_land_where_the_pointer_goes() {
        use crate::lines::parse;
        use crate::plan::plan;
        let m = Mapping {
            region: [100.0, 200.0, 10.0, 10.0],
            frame: [10, 10],
        };
        let planned = |l: &str| plan(&parse(l).unwrap(), &m).unwrap();
        let click = mark_for("click", &planned("click 1 2"), true).unwrap();
        assert_eq!((click.x, click.y, click.to), (101.5, 202.5, None));
        assert!(click.planned_only);
        assert_eq!(click.verb, "click");
        let drag = mark_for("drag", &planned("drag 1 1 8 8"), false).unwrap();
        assert_eq!(drag.to, Some((108.5, 208.5)), "a drag shows where it ends");
        assert_eq!(
            mark_for("press", &planned("press a"), false),
            None,
            "keys have no place"
        );
        assert_eq!(verb_of("  click 1 2"), "click");
    }
}
