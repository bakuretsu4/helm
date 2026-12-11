//! Host tools that let the agent restyle omp-ui live. Handlers run on omp-rpc
//! threads; they hand a request to the UI thread and wait for its answer.

use std::{sync::mpsc, time::Duration};

use omp_rpc::{HostTool, HostToolError, HostToolOutput, HostToolResultPayload, ImageContent, LitImage, TextContent, UserContent};
use serde_json::{Map, Value, json};

pub enum Op {
    Screenshot,
    Get,
    Set(Map<String, Value>),
    Reset,
}

pub struct Reply {
    pub text: String,
    pub png: Option<Vec<u8>>,
}

impl Reply {
    pub fn text(text: String) -> Self {
        Self { text, png: None }
    }
}

pub struct UiRequest {
    pub op: Op,
    pub reply: mpsc::Sender<Result<Reply, String>>,
}

pub const SYSTEM_HINT: &str = "You are running inside Helm (omp-ui), a desktop UI for omp. The user may ask you to change how it looks \
(colours, fonts, backdrop image, animated ASCII art, layout widths). Use the ui_get_appearance and ui_set_appearance tools, and check the result with ui_screenshot; \
changes apply live and are saved. For custom ASCII art, write a text file under the art directory that ui_get_appearance reports, \
then point backdrop.source at it.";

fn call(tx: &smol::channel::Sender<UiRequest>, op: Op) -> Result<HostToolOutput, HostToolError> {
    let (reply, answer) = mpsc::channel();
    tx.send_blocking(UiRequest { op, reply }).map_err(|_| HostToolError::from("the UI is closing"))?;
    match answer.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(Reply { text, png: None })) => Ok(text.into()),
        Ok(Ok(Reply { text, png: Some(png) })) => {
            use base64::Engine as _;
            let image = ImageContent {
                r#type: Some(LitImage),
                data: Some(base64::engine::general_purpose::STANDARD.encode(png)),
                mime_type: Some("image/png".into()),
                detail: None,
                url: None,
                provider_file: None,
                extra: Map::new(),
            };
            let text = TextContent { text: Some(text), text_signature: None, extra: Map::new() };
            Ok(HostToolOutput::Payload(HostToolResultPayload {
                content: vec![UserContent::Text(text), UserContent::Image(image)],
                details: None,
                is_error: None,
                useless: None,
                noop: None,
                provider_metadata: None,
            }))
        }
        Ok(Err(error)) => Err(error.into()),
        Err(_) => Err("the UI did not answer within 10 seconds".into()),
    }
}

fn schema(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

pub fn tools(tx: smol::channel::Sender<UiRequest>) -> Vec<HostTool> {
    let get_tx = tx.clone();
    let set_tx = tx.clone();
    let shot_tx = tx.clone();
    let reset_tx = tx;
    vec![
        HostTool::new(
            "ui_screenshot",
            "Take a screenshot of the omp-ui window as it looks right now and return it as an image. Use it after ui_set_appearance to check the result, and adjust if it looks wrong.",
            schema(json!({"type": "object", "properties": {}, "additionalProperties": false})),
            move |_, _| call(&shot_tx, Op::Screenshot),
        )
        .label("Screenshot UI"),
        HostTool::new(
            "ui_get_appearance",
            "Read omp-ui's current appearance settings, the built-in ASCII animations, and the directory where custom ASCII art files belong.",
            schema(json!({"type": "object", "properties": {}, "additionalProperties": false})),
            move |_, _| call(&get_tx, Op::Get),
        )
        .label("Get UI appearance"),
        HostTool::new(
            "ui_set_appearance",
            "Change omp-ui's appearance live and save it. Pass only the settings you want to change; others keep their value. \
Colours are #rrggbb. backdrop is replaced as a whole, shapes: {\"kind\":\"none\"}; \
{\"kind\":\"image\",\"path\":\"/abs/or/~/file.png\",\"opacity\":0.16}; \
{\"kind\":\"ascii\",\"source\":\"plasma|rain|waves|stars|/path/to/art.txt\",\"opacity\":0.22,\"color\":\"#rrggbb\"(optional, defaults to accent),\"fps\":12,\"cell_px\":14}. \
An ASCII file may contain several animation frames separated by a line containing only `---`; with fps 0 only the first frame shows. \
{\"kind\":\"scene\",\"scene\":\"koi|aurora|fireflies\",\"opacity\":1,\"fps\":24} (animated multi-colour vector scenes, not tinted by the accent; lower panel_opacity and backdrop_fade to show more of them). \
Re-applying the same backdrop reloads an edited art file. Returns the resulting settings, or an error to fix and retry.",
            schema(json!({
                "type": "object",
                "properties": {
                    "accent": {"type": "string", "description": "#rrggbb: buttons, highlights, default ASCII colour"},
                    "background": {"type": "string", "description": "#rrggbb window background; a light colour switches to a light theme"},
                    "text": {"type": "string", "description": "#rrggbb main text colour"},
                    "muted": {"type": "string", "description": "#rrggbb secondary text colour"},
                    "font": {"type": ["string", "null"], "description": "UI font family name installed on the system, null for default"},
                    "mono_font": {"type": ["string", "null"], "description": "monospace font family for code and ASCII, null for default"},
                    "content_width": {"type": "number", "description": "480-1400 px, width of the chat column"},
                    "sidebar_width": {"type": "number", "description": "200-480 px"},
                    "activity_width": {"type": "number", "description": "240-640 px, width of the Activity panel"},
                    "panel_opacity": {"type": "number", "description": "0-1 opacity of cards/composer/bubbles; lower shows more backdrop"},
                    "backdrop_fade": {"type": "number", "description": "0-1 strength of the darkening gradient over the backdrop (0 shows it fully)"},
                    "backdrop": {"type": "object", "description": "see tool description"},
                    "animations": {"type": "boolean", "description": "fade/slide transitions for messages, menus and dialogs"},
                    "recap": {"type": "boolean", "description": "short recap of where things stand after the chat sat idle"},
                    "recap_idle_seconds": {"type": "integer", "description": "10-3600 seconds idle before the recap is written"},
                    "suggestions": {"type": "boolean", "description": "suggested next messages above the composer"},
                    "autocomplete": {"type": "boolean", "description": "@file and slash-command completion menus"},
                    "helper_model": {"type": "string", "description": "model or omp role used for recaps and suggestions, e.g. smol"}
                },
                "additionalProperties": false
            })),
            move |args, _| call(&set_tx, Op::Set(args)),
        )
        .label("Set UI appearance"),
        HostTool::new(
            "ui_reset_appearance",
            "Restore omp-ui's default appearance and save it.",
            schema(json!({"type": "object", "properties": {}, "additionalProperties": false})),
            move |_, _| call(&reset_tx, Op::Reset),
        )
        .label("Reset UI appearance"),
    ]
}
