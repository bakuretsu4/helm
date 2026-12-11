//! Dictation: omp records from the microphone and transcribes; the text lands in the composer.

use super::*;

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
    pub(super) fn voice_state(&self) -> VoiceState {
        match self.voice {
            Voice::Idle => VoiceState::Idle,
            Voice::Recording => VoiceState::Recording,
            Voice::Starting | Voice::Transcribing => VoiceState::Busy,
        }
    }

    pub(super) fn toggle_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        self.set_draft(compose(&self.voice_base, &e.text), window, cx);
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
            Some(text) => compose(&self.voice_base, &text),
            None => self.voice_base.clone(),
        };
        self.set_draft(draft, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::compose;

    #[test]
    fn dictation_joins_the_draft_and_the_heard_text() {
        assert_eq!(compose("", "hello"), "hello");
        assert_eq!(compose("fix", " the bug "), "fix the bug");
        assert_eq!(compose("fix ", "it"), "fix it");
        assert_eq!(compose("keep me", "  "), "keep me");
    }
}
