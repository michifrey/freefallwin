//! What the app is doing, and what each shortcut or click does in that state.
//! One request at a time, as on macOS.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for the brain to start.
    Starting,
    Idle,
    /// The talk shortcut is held: the microphone records.
    Recording,
    /// A request runs.
    Working,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    BrainReady,
    TalkPressed,
    TalkReleased,
    AskPressed,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    None,
    StartRecording,
    /// Stop the microphone and send what it heard.
    SendRecording,
    ShowAskBox,
    /// Say that a request is still running (or the brain still starting).
    SayBusy,
}

pub fn step(phase: Phase, input: Input) -> (Phase, Effect) {
    use Effect as E;
    use Input as I;
    use Phase as P;
    match (phase, input) {
        (P::Starting, I::BrainReady) => (P::Idle, E::None),
        (P::Idle, I::TalkPressed) => (P::Recording, E::StartRecording),
        (P::Recording, I::TalkReleased) => (P::Working, E::SendRecording),
        (P::Idle, I::AskPressed) => (P::Idle, E::ShowAskBox),
        (P::Working, I::Finished) => (P::Idle, E::None),
        (P::Starting | P::Working, I::TalkPressed | I::AskPressed) => (phase, E::SayBusy),
        // A key repeat while recording, a release with nothing recorded, a
        // brain restart while idle: nothing changes.
        _ => (phase, E::None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_to_talk_round_trip() {
        let (p, e) = step(Phase::Starting, Input::BrainReady);
        assert_eq!((p, e), (Phase::Idle, Effect::None));
        let (p, e) = step(p, Input::TalkPressed);
        assert_eq!((p, e), (Phase::Recording, Effect::StartRecording));
        assert_eq!(
            step(p, Input::TalkPressed),
            (Phase::Recording, Effect::None),
            "key repeat"
        );
        let (p, e) = step(p, Input::TalkReleased);
        assert_eq!((p, e), (Phase::Working, Effect::SendRecording));
        assert_eq!(step(p, Input::Finished), (Phase::Idle, Effect::None));
    }

    #[test]
    fn one_request_at_a_time() {
        assert_eq!(
            step(Phase::Working, Input::AskPressed),
            (Phase::Working, Effect::SayBusy)
        );
        assert_eq!(
            step(Phase::Working, Input::TalkPressed),
            (Phase::Working, Effect::SayBusy)
        );
        assert_eq!(
            step(Phase::Starting, Input::TalkPressed),
            (Phase::Starting, Effect::SayBusy)
        );
        assert_eq!(step(Phase::Idle, Input::AskPressed), (Phase::Idle, Effect::ShowAskBox));
        assert_eq!(
            step(Phase::Recording, Input::AskPressed),
            (Phase::Recording, Effect::None)
        );
    }
}
