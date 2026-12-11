//! Dictation: omp records from the microphone and transcribes; the text lands in the composer.

use super::*;
use gpui_kit::component::WindowExt as _;

pub(super) enum Voice {
    Idle,
    Starting,
    Recording,
    Transcribing,
}

pub(super) enum VoiceState {
    Idle,
    Busy,
    Recording,
}

/// What `text` (the transcript so far) adds to `consumed`, the part already sent as a message while
/// dictation kept recording. The recogniser may revise the tail of what it had heard, so the shared
/// prefix is cut back to a word boundary.
pub(super) fn unheard(consumed: &str, text: &str) -> String {
    if consumed.is_empty() {
        return text.to_owned();
    }
    let shared = consumed.chars().zip(text.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>();
    let mut cut = shared;
    if shared < consumed.len() {
        cut = text[..shared].rfind(char::is_whitespace).map_or(0, |i| i + 1);
    }
    text[cut..].trim_start().to_owned()
}

/// The draft as it was when dictation began, followed by what was heard so far.
pub(super) fn compose(base: &str, heard: &str) -> String {
    let heard = heard.trim();
    if heard.is_empty() {
        return base.to_owned();
    }
    if base.is_empty() || base.ends_with(char::is_whitespace) {
        format!("{base}{heard}")
    } else {
        format!("{base} {heard}")
    }
}

impl ChatView {
    /// A message was sent while dictation is still recording: what has been heard so far belongs to that
    /// message, and the composer starts over for the rest.
    pub(super) fn voice_checkpoint(&mut self) {
        if !matches!(self.voice, Voice::Idle) {
            self.voice_consumed = self.voice_heard.clone();
            self.voice_base.clear();
        }
    }

    pub(super) fn voice_state(&self) -> VoiceState {
        match self.voice {
            Voice::Idle => VoiceState::Idle,
            Voice::Recording => VoiceState::Recording,
            Voice::Starting | Voice::Transcribing => VoiceState::Busy,
        }
    }

    /// The first press of the mic with dictation off asks once whether to turn it on.
    fn ask_to_enable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (yes, no) = (cx.weak_entity(), cx.weak_entity());
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (yes, no) = (yes.clone(), no.clone());
            alert
                .title("Turn on dictation?")
                .description("Dictate records from your microphone and turns it into text with omp's speech-to-text. The first use may download a speech model. You can change this later in Settings.")
                .ok_text("Turn on")
                .cancel_text("No thanks")
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let _ = yes.update(cx, |_, cx| cx.emit(ChatEvent::DictationAnswer(true)));
                    true
                })
                .on_cancel(move |_, _, cx| {
                    let _ = no.update(cx, |_, cx| cx.emit(ChatEvent::DictationAnswer(false)));
                    true
                })
        });
    }

    pub(super) fn toggle_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = cx.global::<Config>();
        if !config.dictation && !config.dictation_asked {
            self.ask_to_enable(window, cx);
            return;
        }
        let Some(client) = self.client.clone() else {
            self.start(cx);
            self.push_notice("omp is starting; press Dictate again in a moment.".into(), false, cx);
            return;
        };
        match self.voice {
            Voice::Idle => {
                let capture = format!("omp-ui-{}", self.activity);
                self.voice = Voice::Starting;
                self.voice_base = self.input.read(cx).value().to_string();
                self.voice_heard.clear();
                self.voice_consumed.clear();
                self.voice_capture = capture.clone();
                cx.spawn_in(window, async move |this, cx| {
                    let result = cx.background_executor().spawn(async move { client.call(&DictationStartCommand { capture_id: capture }) }).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let Err(error) = result {
                            this.finish_dictation(None, Some(error.to_string()), window, cx);
                        }
                    });
                })
                .detach();
                cx.notify();
            }
            Voice::Starting | Voice::Recording => {
                self.voice = Voice::Transcribing;
                cx.spawn_in(window, async move |this, cx| {
                    let result = cx.background_executor().spawn(async move { client.call(&DictationStopCommand {}) }).await;
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(text) => this.finish_dictation(Some(text), None, window, cx),
                        Err(error) => this.finish_dictation(None, Some(error.to_string()), window, cx),
                    });
                })
                .detach();
                cx.notify();
            }
            Voice::Transcribing => {}
        }
    }

    pub(super) fn on_dictation_state(&mut self, e: DictationStateEvent, cx: &mut Context<Self>) {
        if e.capture_id != self.voice_capture || matches!(self.voice, Voice::Idle) {
            return;
        }
        self.voice = match e.state {
            DictationStateEventState::Starting => Voice::Starting,
            DictationStateEventState::Recording => Voice::Recording,
            DictationStateEventState::Transcribing => Voice::Transcribing,
        };
        cx.notify();
    }

    /// Live preview: replaces what the previous preview put after the original draft.
    pub(super) fn on_dictation_transcript(&mut self, e: DictationTranscriptEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.capture_id != self.voice_capture || matches!(self.voice, Voice::Idle) {
            return;
        }
        self.voice_heard = e.text.clone();
        let new = unheard(&self.voice_consumed, &e.text);
        self.set_draft(compose(&self.voice_base, &new), window, cx);
    }

    pub(super) fn on_dictation_end(&mut self, e: DictationEndEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.capture_id == self.voice_capture {
            self.finish_dictation(Some(e.text), e.error, window, cx);
        }
    }

    /// The `dictation_end` frame and the `dictation_stop` reply carry the same text; whichever comes
    /// first is applied, and the other finds dictation already over.
    fn finish_dictation(&mut self, text: Option<String>, error: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.voice, Voice::Idle) {
            return;
        }
        self.voice = Voice::Idle;
        if let Some(error) = error {
            let message = if error.contains("stt.enabled") {
                "Dictation is off. Turn on Dictation in Settings (Behaviour), then start a new chat; omp reads it at launch.".to_owned()
            } else {
                format!("Dictation: {error}")
            };
            self.push_notice(message, true, cx);
        }
        let draft = match text {
            Some(text) => compose(&self.voice_base, &unheard(&self.voice_consumed, &text)),
            None => self.voice_base.clone(),
        };
        self.set_draft(draft, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{compose, unheard};

    #[test]
    fn text_already_sent_is_not_dictated_again() {
        assert_eq!(unheard("", "hello there"), "hello there");
        assert_eq!(unheard("hello there", "hello there and more"), "and more");
        assert_eq!(unheard("hello there", "hello there"), "");
        // The recogniser revised the last word it had heard.
        assert_eq!(unheard("send it to the its", "send it to the it's done"), "it's done");
        assert_eq!(unheard("something else", "wholly different"), "wholly different");
    }

    #[test]
    fn dictation_joins_the_draft_and_the_heard_text() {
        assert_eq!(compose("", "hello"), "hello");
        assert_eq!(compose("fix", " the bug "), "fix the bug");
        assert_eq!(compose("fix ", "it"), "fix it");
        assert_eq!(compose("keep me", "  "), "keep me");
    }
}
