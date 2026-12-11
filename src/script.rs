//! `OMP_UI_SCRIPT=<file>`: drives the real window with synthetic key and mouse events, for the smoke tests in
//! `scripts/smoke.sh`. One step per line; blank lines and `#` comments are ignored.
//!
//! ```text
//! wait 3                 # seconds
//! key ctrl-n             # a keystroke, through the keymap
//! type some words        # letters, digits and spaces, one key press each
//! click 1285 94          # window coordinates
//! drag 288 300 380 300   # press, move in steps, release
//! ```

use std::time::Duration;

use gpui_kit::*;

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Wait(f32),
    Key(String),
    /// Types lowercase letters, digits and spaces, one key press each.
    Type(String),
    Click(f32, f32),
    Drag(f32, f32, f32, f32),
}

pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut words = line.split_whitespace();
        let op = words.next().unwrap_or("");
        let rest: Vec<&str> = words.collect();
        let numbers = |want: usize| -> Result<Vec<f32>, String> {
            if rest.len() != want {
                return Err(format!("line {}: `{op}` takes {want} numbers", n + 1));
            }
            rest.iter().map(|w| w.parse::<f32>().map_err(|_| format!("line {}: `{w}` is not a number", n + 1))).collect()
        };
        steps.push(match op {
            "wait" => Step::Wait(numbers(1)?[0]),
            "key" if rest.len() == 1 => Step::Key(rest[0].to_owned()),
            "type" if !rest.is_empty() => Step::Type(rest.join(" ")),
            "click" => {
                let v = numbers(2)?;
                Step::Click(v[0], v[1])
            }
            "drag" => {
                let v = numbers(4)?;
                Step::Drag(v[0], v[1], v[2], v[3])
            }
            _ => return Err(format!("line {}: unknown step `{line}`", n + 1)),
        });
    }
    Ok(steps)
}

fn press(window: &mut Window, cx: &mut App, at: Point<Pixels>) {
    let m = Modifiers::default();
    window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: m }), cx);
    window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: m, click_count: 1, first_mouse: false }), cx);
}

fn release(window: &mut Window, cx: &mut App, at: Point<Pixels>) {
    let m = Modifiers::default();
    window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: m, click_count: 1 }), cx);
}

/// Runs the steps against the window, one after another.
pub async fn run(steps: Vec<Step>, cx: &mut AsyncWindowContext) {
    let executor = cx.background_executor().clone();
    let pause = |ms: u64| executor.timer(Duration::from_millis(ms));
    for step in steps {
        match step {
            Step::Wait(secs) => executor.timer(Duration::from_secs_f32(secs)).await,
            Step::Key(key) => {
                // `Keystroke::parse` wants a 'static string; a test script has a handful of keys.
                if let Ok(stroke) = Keystroke::parse(Box::leak(key.into_boxed_str())) {
                    let _ = cx.update(|window, cx| window.dispatch_keystroke(stroke, cx));
                }
            }
            Step::Type(text) => {
                for c in text.chars() {
                    let key = if c == ' ' { "space".to_owned() } else { c.to_string() };
                    if let Ok(stroke) = Keystroke::parse(Box::leak(key.into_boxed_str())) {
                        let _ = cx.update(|window, cx| window.dispatch_keystroke(stroke, cx));
                    }
                    pause(25).await;
                }
            }
            Step::Click(x, y) => {
                let at = point(px(x), px(y));
                let _ = cx.update(|window, cx| press(window, cx, at));
                pause(40).await;
                let _ = cx.update(|window, cx| release(window, cx, at));
            }
            Step::Drag(x1, y1, x2, y2) => {
                let _ = cx.update(|window, cx| press(window, cx, point(px(x1), px(y1))));
                for i in 1..=10 {
                    pause(30).await;
                    let t = i as f32 / 10.0;
                    let at = point(px(x1 + (x2 - x1) * t), px(y1 + (y2 - y1) * t));
                    let _ = cx.update(|window, cx| {
                        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }), cx)
                    });
                }
                let _ = cx.update(|window, cx| release(window, cx, point(px(x2), px(y2))));
            }
        }
        pause(60).await;
    }
}

#[cfg(test)]
mod tests {
    use super::{Step, parse};

    #[test]
    fn steps_parse_and_bad_lines_name_their_line() {
        let steps = parse("# note\nwait 1.5\nkey ctrl-n  # new chat\n\nclick 10 20\ndrag 1 2 3 4\ntype a b\n").unwrap();
        assert_eq!(steps, [Step::Wait(1.5), Step::Key("ctrl-n".into()), Step::Click(10.0, 20.0), Step::Drag(1.0, 2.0, 3.0, 4.0), Step::Type("a b".into())]);
        assert!(parse("click 1").unwrap_err().starts_with("line 1"));
        assert!(parse("wait 1\nfly away").unwrap_err().starts_with("line 2"));
        assert!(parse("wait x").is_err());
    }
}
