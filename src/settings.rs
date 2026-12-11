//! Settings sheet: a right-hand panel that edits the live `Config`.
//!
//! The view keeps its own control state (typed-but-unapplied text, the backdrop kind being
//! configured, remembered per-kind backdrop values) and reads the stored config on every
//! render. Every change goes through `Workspace::set_config`; a rejected change is shown
//! inline and the control falls back to the stored value (text inputs keep what was typed
//! so it can be fixed).

extern crate gpui_kit as gpui;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    select::{Select, SelectEvent, SelectState},
    slider::{Slider, SliderEvent, SliderState},
    switch::Switch,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{
    config::{BUILTIN_ASCII, Backdrop, Config, parse_hex},
    theme::{Palette, hex},
    workspace::Workspace,
};

/// Opens the settings sheet over `window`. Every change goes through
/// `Workspace::set_config`, so it applies live and is saved.
pub fn open(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut App) {
    // The workspace calls this from inside one of its own updates, and the view reads it
    // while being built, so wait until that update is over.
    window.defer(cx, move |window, cx| {
        let Some(workspace) = workspace.upgrade() else { return };
        let view = cx.new(|cx| SettingsView::new(workspace, window, cx));
        window.open_sheet(cx, move |sheet, _, _| sheet.title("Settings").size(px(540.)).resizable(false).child(view.clone()));
    });
}

// ---------------------------------------------------------------------------------------------
// Pure logic

const ACCENT_SWATCHES: [(&str, &str); 8] = [
    ("Violet", "#a78bfa"),
    ("Sky", "#38bdf8"),
    ("Emerald", "#4ade80"),
    ("Amber", "#fbbf24"),
    ("Orange", "#fb923c"),
    ("Rose", "#f472b6"),
    ("Red", "#f87171"),
    ("Silver", "#e4e4e7"),
];

const BACKGROUND_SWATCHES: [(&str, &str); 6] = [
    ("Void", "#0c0c0f"),
    ("Graphite", "#15161a"),
    ("Midnight", "#0b1020"),
    ("Forest", "#0a1210"),
    ("Warm", "#14100c"),
    ("Paper", "#f6f5f1"),
];

/// Text and muted colours that read on a dark / light background.
const TEXT_ON_DARK: (&str, &str) = ("#e8e8ec", "#8c8c98");
const TEXT_ON_LIGHT: (&str, &str) = ("#18181b", "#6b6b76");

const HEX_HINT: &str = "Use a #rrggbb colour, for example #a78bfa";

/// A group of settings with its own Reset button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Category {
    Theme,
    Typography,
    Layout,
    Backdrop,
    Behaviour,
}

impl Category {
    fn title(self) -> &'static str {
        match self {
            Category::Theme => "Theme",
            Category::Typography => "Typography",
            Category::Layout => "Layout",
            Category::Backdrop => "Backdrop",
            Category::Behaviour => "Behaviour",
        }
    }
}

/// Puts the settings of `category` back to their defaults and leaves every other setting alone.
fn reset_category(config: &mut Config, category: Category) {
    let d = Config::default();
    match category {
        Category::Theme => {
            config.accent = d.accent;
            config.background = d.background;
            config.text = d.text;
            config.muted = d.muted;
        }
        Category::Typography => {
            config.font = d.font;
            config.mono_font = d.mono_font;
        }
        Category::Layout => {
            config.content_width = d.content_width;
            config.sidebar_width = d.sidebar_width;
            config.activity_width = d.activity_width;
            config.panel_opacity = d.panel_opacity;
            config.backdrop_fade = d.backdrop_fade;
        }
        Category::Backdrop => config.backdrop = d.backdrop,
        Category::Behaviour => {
            config.animations = d.animations;
            config.recap = d.recap;
            config.recap_idle_seconds = d.recap_idle_seconds;
            config.suggestions = d.suggestions;
            config.autocomplete = d.autocomplete;
            config.helper_model = d.helper_model;
            config.approval_mode = d.approval_mode;
            config.dictation = d.dictation;
            config.notifications = d.notifications;
        }
    }
}

fn category_is_default(config: &Config, category: Category) -> bool {
    let mut reset = config.clone();
    reset_category(&mut reset, category);
    serde_json::to_value(&reset).ok() == serde_json::to_value(config).ok()
}

const DELAY_PRESETS: [u32; 5] = [30, 60, 120, 240, 600];

const DEFAULT_IMAGE_OPACITY: f32 = 0.16;
const DEFAULT_ASCII_OPACITY: f32 = 0.22;
const DEFAULT_ASCII_FPS: f32 = 12.0;
const DEFAULT_ASCII_CELL: f32 = 14.0;

/// `#rrggbb` (the `#` is optional, case is ignored) -> lowercase `#rrggbb`.
fn normalize_hex(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{}", digits.to_ascii_lowercase()))
}

fn same_hex(a: &str, b: &str) -> bool {
    match (normalize_hex(a), normalize_hex(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Blank input means "use the default".
fn optional_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn is_light(background: &str) -> bool {
    parse_hex(background).map(|rgb| hex(rgb, 1.0).l > 0.5).unwrap_or(false)
}

/// Text and background that are both light or both dark are hard to read.
fn low_contrast(config: &Config) -> bool {
    parse_hex(&config.background).is_some() && parse_hex(&config.text).is_some() && is_light(&config.background) == is_light(&config.text)
}

/// Applies a background preset. When it flips the theme between dark and light, the text and
/// muted colours follow so the result stays readable.
fn apply_background_preset(config: &mut Config, value: &str) {
    config.background = value.to_owned();
    if low_contrast(config) {
        let (text, muted) = if is_light(value) { TEXT_ON_LIGHT } else { TEXT_ON_DARK };
        config.text = text.to_owned();
        config.muted = muted.to_owned();
    }
}

const OMP_DEFAULT: &str = "Use omp's own setting";

fn approval_labels() -> Vec<SharedString> {
    std::iter::once(OMP_DEFAULT).chain(crate::config::APPROVAL_MODES.iter().map(|(_, label)| *label)).map(SharedString::from).collect()
}

fn approval_index(mode: &str) -> usize {
    crate::config::APPROVAL_MODES.iter().position(|(value, _)| *value == mode).map_or(0, |i| i + 1)
}

fn approval_value(label: &str) -> String {
    crate::config::APPROVAL_MODES.iter().find(|(_, l)| *l == label).map(|(v, _)| (*v).to_owned()).unwrap_or_default()
}

/// Recap delay choices: the presets, plus the stored value when it is not one of them.
fn delay_options(current: u32) -> Vec<u32> {
    let mut options = DELAY_PRESETS.to_vec();
    if !options.contains(&current) {
        options.push(current);
        options.sort_unstable();
    }
    options
}

fn delay_label(seconds: u32) -> String {
    match (seconds / 60, seconds % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    None,
    Image,
    Ascii,
    Scene,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::None, Kind::Image, Kind::Ascii, Kind::Scene];

    fn of(backdrop: &Backdrop) -> Kind {
        match backdrop {
            Backdrop::None => Kind::None,
            Backdrop::Image { .. } => Kind::Image,
            Backdrop::Ascii { .. } => Kind::Ascii,
            Backdrop::Scene { .. } => Kind::Scene,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::None => "None",
            Kind::Image => "Image",
            Kind::Ascii => "ASCII",
            Kind::Scene => "Scene",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ImageSettings {
    path: String,
    opacity: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct AsciiSettings {
    source: String,
    opacity: f32,
    color: Option<String>,
    fps: f32,
    cell_px: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct SceneSettings {
    scene: String,
    opacity: f32,
    fps: f32,
    cell_px: f32,
}

/// The last values used for each backdrop kind, so switching away and back restores them.
#[derive(Clone, Debug, PartialEq)]
struct Remembered {
    image: ImageSettings,
    ascii: AsciiSettings,
    scene: SceneSettings,
}

impl Default for Remembered {
    fn default() -> Self {
        Self {
            image: ImageSettings { path: String::new(), opacity: DEFAULT_IMAGE_OPACITY },
            ascii: AsciiSettings {
                source: BUILTIN_ASCII[0].to_owned(),
                opacity: DEFAULT_ASCII_OPACITY,
                color: None,
                fps: DEFAULT_ASCII_FPS,
                cell_px: DEFAULT_ASCII_CELL,
            },
            scene: SceneSettings { scene: crate::scene::SCENES[0].0.to_owned(), opacity: 1.0, fps: 12.0, cell_px: DEFAULT_ASCII_CELL },
        }
    }
}

impl Remembered {
    fn remember(&mut self, backdrop: &Backdrop) {
        match backdrop {
            Backdrop::None => {}
            Backdrop::Image { path, opacity } => self.image = ImageSettings { path: path.clone(), opacity: *opacity },
            Backdrop::Ascii { source, opacity, color, fps, cell_px } => {
                self.ascii = AsciiSettings { source: source.clone(), opacity: *opacity, color: color.clone(), fps: *fps, cell_px: *cell_px }
            }
            Backdrop::Scene { scene, opacity, fps, cell_px } => self.scene = SceneSettings { scene: scene.clone(), opacity: *opacity, fps: *fps, cell_px: *cell_px },
        }
    }

    /// The backdrop to apply when the user picks `kind`. An image needs a path first, so
    /// without a remembered one there is nothing to apply yet.
    fn backdrop_for(&self, kind: Kind) -> Option<Backdrop> {
        match kind {
            Kind::None => Some(Backdrop::None),
            Kind::Image => (!self.image.path.is_empty()).then(|| Backdrop::Image { path: self.image.path.clone(), opacity: self.image.opacity }),
            Kind::Ascii => Some(self.ascii_backdrop(&self.ascii)),
            Kind::Scene => Some(Backdrop::Scene { scene: self.scene.scene.clone(), opacity: self.scene.opacity, fps: self.scene.fps, cell_px: self.scene.cell_px }),
        }
    }

    fn ascii_backdrop(&self, a: &AsciiSettings) -> Backdrop {
        Backdrop::Ascii { source: a.source.clone(), opacity: a.opacity, color: a.color.clone(), fps: a.fps, cell_px: a.cell_px }
    }

    /// The ASCII settings in effect: the active backdrop's, else the remembered ones.
    fn ascii_in(&self, backdrop: &Backdrop) -> AsciiSettings {
        match backdrop {
            Backdrop::Ascii { source, opacity, color, fps, cell_px } => {
                AsciiSettings { source: source.clone(), opacity: *opacity, color: color.clone(), fps: *fps, cell_px: *cell_px }
            }
            _ => self.ascii.clone(),
        }
    }

    fn scene_in(&self, backdrop: &Backdrop) -> SceneSettings {
        match backdrop {
            Backdrop::Scene { scene, opacity, fps, cell_px } => SceneSettings { scene: scene.clone(), opacity: *opacity, fps: *fps, cell_px: *cell_px },
            _ => self.scene.clone(),
        }
    }

    fn image_in(&self, backdrop: &Backdrop) -> ImageSettings {
        match backdrop {
            Backdrop::Image { path, opacity } => ImageSettings { path: path.clone(), opacity: *opacity },
            _ => self.image.clone(),
        }
    }

    fn with_ascii(&self, backdrop: &Backdrop, edit: impl FnOnce(&mut AsciiSettings)) -> Backdrop {
        let mut settings = self.ascii_in(backdrop);
        edit(&mut settings);
        self.ascii_backdrop(&settings)
    }
}

fn source_items() -> Vec<SharedString> {
    BUILTIN_ASCII.iter().map(|name| SharedString::from(capitalize(name))).chain([SharedString::from("File...")]).collect()
}

fn capitalize(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Index into `source_items()`: the built-in, or the trailing "File..." entry.
fn source_index(source: &str, file_mode: bool) -> usize {
    if file_mode {
        return BUILTIN_ASCII.len();
    }
    BUILTIN_ASCII.iter().position(|name| *name == source).unwrap_or(BUILTIN_ASCII.len())
}

fn is_file_source(source: &str) -> bool {
    !BUILTIN_ASCII.contains(&source)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SliderId {
    ContentWidth,
    SidebarWidth,
    ActivityWidth,
    PanelOpacity,
    BackdropFade,
    AsciiOpacity,
    AsciiFps,
    AsciiCell,
    ImageOpacity,
    SceneOpacity,
    SceneFps,
    SceneCell,
}

impl SliderId {
    const ALL: [SliderId; 12] = [
        SliderId::ContentWidth,
        SliderId::SidebarWidth,
        SliderId::ActivityWidth,
        SliderId::PanelOpacity,
        SliderId::BackdropFade,
        SliderId::AsciiOpacity,
        SliderId::AsciiFps,
        SliderId::AsciiCell,
        SliderId::ImageOpacity,
        SliderId::SceneOpacity,
        SliderId::SceneFps,
        SliderId::SceneCell,
    ];

    fn label(self) -> &'static str {
        match self {
            SliderId::ContentWidth => "Content width",
            SliderId::SidebarWidth => "Sidebar width",
            SliderId::ActivityWidth => "Activity width",
            SliderId::PanelOpacity => "Panel opacity",
            SliderId::BackdropFade => "Backdrop fade",
            SliderId::AsciiOpacity | SliderId::ImageOpacity | SliderId::SceneOpacity => "Opacity",
            SliderId::AsciiFps | SliderId::SceneFps => "Frame rate",
            SliderId::AsciiCell | SliderId::SceneCell => "Cell size",
        }
    }

    /// `(min, max, step)`, matching what `Config::validate` accepts.
    fn range(self) -> (f32, f32, f32) {
        match self {
            SliderId::ContentWidth => (480.0, 1400.0, 10.0),
            SliderId::SidebarWidth => (200.0, 480.0, 4.0),
            SliderId::ActivityWidth => (240.0, 640.0, 4.0),
            SliderId::PanelOpacity | SliderId::BackdropFade | SliderId::AsciiOpacity | SliderId::ImageOpacity | SliderId::SceneOpacity => (0.0, 1.0, 0.01),
            SliderId::AsciiFps => (0.0, 30.0, 1.0),
            SliderId::SceneFps => (0.0, 60.0, 1.0),
            SliderId::AsciiCell | SliderId::SceneCell => (6.0, 64.0, 1.0),
        }
    }

    fn snap(self, value: f32) -> f32 {
        let (min, max, step) = self.range();
        let snapped = ((value / step).round() * step).clamp(min, max);
        (snapped * 100.0).round() / 100.0
    }

    fn get(self, config: &Config, mem: &Remembered) -> f32 {
        match self {
            SliderId::ContentWidth => config.content_width,
            SliderId::SidebarWidth => config.sidebar_width,
            SliderId::ActivityWidth => config.activity_width,
            SliderId::PanelOpacity => config.panel_opacity,
            SliderId::BackdropFade => config.backdrop_fade,
            SliderId::AsciiOpacity => mem.ascii_in(&config.backdrop).opacity,
            SliderId::AsciiFps => mem.ascii_in(&config.backdrop).fps,
            SliderId::AsciiCell => mem.ascii_in(&config.backdrop).cell_px,
            SliderId::ImageOpacity => mem.image_in(&config.backdrop).opacity,
            SliderId::SceneOpacity => mem.scene_in(&config.backdrop).opacity,
            SliderId::SceneFps => mem.scene_in(&config.backdrop).fps,
            SliderId::SceneCell => mem.scene_in(&config.backdrop).cell_px,
        }
    }

    /// Writes `value` into `config`. Backdrop sliders only touch a backdrop of their own kind.
    fn set(self, config: &mut Config, value: f32) {
        match (self, &mut config.backdrop) {
            (SliderId::ContentWidth, _) => config.content_width = value,
            (SliderId::SidebarWidth, _) => config.sidebar_width = value,
            (SliderId::ActivityWidth, _) => config.activity_width = value,
            (SliderId::PanelOpacity, _) => config.panel_opacity = value,
            (SliderId::BackdropFade, _) => config.backdrop_fade = value,
            (SliderId::AsciiOpacity, Backdrop::Ascii { opacity, .. }) => *opacity = value,
            (SliderId::AsciiFps, Backdrop::Ascii { fps, .. }) => *fps = value,
            (SliderId::AsciiCell, Backdrop::Ascii { cell_px, .. }) => *cell_px = value,
            (SliderId::ImageOpacity, Backdrop::Image { opacity, .. }) => *opacity = value,
            (SliderId::SceneOpacity, Backdrop::Scene { opacity, .. }) => *opacity = value,
            (SliderId::SceneFps, Backdrop::Scene { fps, .. }) => *fps = value,
            (SliderId::SceneCell, Backdrop::Scene { cell_px, .. }) => *cell_px = value,
            _ => {}
        }
    }

    fn format(self, value: f32) -> String {
        match self {
            SliderId::ContentWidth | SliderId::SidebarWidth | SliderId::ActivityWidth | SliderId::AsciiCell | SliderId::SceneCell => format!("{value:.0} px"),
            SliderId::PanelOpacity | SliderId::BackdropFade | SliderId::AsciiOpacity | SliderId::ImageOpacity | SliderId::SceneOpacity => format!("{:.0}%", value * 100.0),
            SliderId::AsciiFps | SliderId::SceneFps if value < 0.5 => "frozen".to_owned(),
            SliderId::AsciiFps | SliderId::SceneFps => format!("{value:.0} fps"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TextId {
    Accent,
    Background,
    Text,
    Muted,
    Font,
    MonoFont,
    ImagePath,
    AsciiPath,
    AsciiColor,
    Helper,
}

impl TextId {
    const ALL: [TextId; 10] = [
        TextId::Accent,
        TextId::Background,
        TextId::Text,
        TextId::Muted,
        TextId::Font,
        TextId::MonoFont,
        TextId::ImagePath,
        TextId::AsciiPath,
        TextId::AsciiColor,
        TextId::Helper,
    ];

    /// Colour inputs apply as soon as the text is valid; the rest wait for Enter or blur.
    fn applies_while_typing(self) -> bool {
        matches!(self, TextId::Accent | TextId::Background | TextId::Text | TextId::Muted | TextId::AsciiColor)
    }

    fn placeholder(self) -> &'static str {
        match self {
            TextId::Accent | TextId::Background | TextId::Text | TextId::Muted => "#rrggbb",
            TextId::Font | TextId::MonoFont => "Default",
            TextId::ImagePath => "Path to a png, jpg or webp file",
            TextId::AsciiPath => "Path to an ASCII art text file",
            TextId::AsciiColor => "Accent",
            TextId::Helper => "smol",
        }
    }
}

/// The text a field shows for the stored config.
fn text_value(id: TextId, config: &Config, mem: &Remembered) -> String {
    match id {
        TextId::Accent => config.accent.clone(),
        TextId::Background => config.background.clone(),
        TextId::Text => config.text.clone(),
        TextId::Muted => config.muted.clone(),
        TextId::Font => config.font.clone().unwrap_or_default(),
        TextId::MonoFont => config.mono_font.clone().unwrap_or_default(),
        TextId::ImagePath => mem.image_in(&config.backdrop).path,
        TextId::AsciiPath => {
            let source = mem.ascii_in(&config.backdrop).source;
            if is_file_source(&source) { source } else { String::new() }
        }
        TextId::AsciiColor => mem.ascii_in(&config.backdrop).color.unwrap_or_default(),
        TextId::Helper => config.helper_model.clone(),
    }
}

/// Validates `raw` for field `id` and writes it into `config`. Returns the normalised text
/// the field now stands for. Existence of files is left to `Config::validate`.
fn apply_text(id: TextId, raw: &str, config: &mut Config, mem: &Remembered) -> Result<String, String> {
    let colour = |raw: &str| normalize_hex(raw).ok_or_else(|| HEX_HINT.to_owned());
    match id {
        TextId::Accent => {
            let value = colour(raw)?;
            config.accent = value.clone();
            Ok(value)
        }
        TextId::Background => {
            let value = colour(raw)?;
            config.background = value.clone();
            Ok(value)
        }
        TextId::Text => {
            let value = colour(raw)?;
            config.text = value.clone();
            Ok(value)
        }
        TextId::Muted => {
            let value = colour(raw)?;
            config.muted = value.clone();
            Ok(value)
        }
        TextId::Font => {
            let value = optional_text(raw);
            config.font = value.clone();
            Ok(value.unwrap_or_default())
        }
        TextId::MonoFont => {
            let value = optional_text(raw);
            config.mono_font = value.clone();
            Ok(value.unwrap_or_default())
        }
        TextId::Helper => {
            let value = optional_text(raw).ok_or("Enter a model or role, for example smol")?;
            config.helper_model = value.clone();
            Ok(value)
        }
        TextId::ImagePath => {
            let path = optional_text(raw).ok_or("Choose an image file")?;
            let opacity = mem.image_in(&config.backdrop).opacity;
            config.backdrop = Backdrop::Image { path: path.clone(), opacity };
            Ok(path)
        }
        TextId::AsciiPath => {
            let path = optional_text(raw).ok_or("Choose an ASCII art file")?;
            config.backdrop = mem.with_ascii(&config.backdrop, |a| a.source = path.clone());
            Ok(path)
        }
        TextId::AsciiColor => {
            let value = match optional_text(raw) {
                Some(raw) => Some(colour(&raw)?),
                None => None,
            };
            config.backdrop = mem.with_ascii(&config.backdrop, |a| a.color = value.clone());
            Ok(value.unwrap_or_default())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// View

struct TextField {
    input: Entity<InputState>,
    /// What the config said (or what we last wrote) for this field; a different stored value
    /// means the config changed elsewhere and the input is refreshed.
    applied: String,
    error: Option<String>,
}

struct Slide {
    state: Entity<SliderState>,
    applied: f32,
}

pub struct SettingsView {
    workspace: Entity<Workspace>,
    texts: Vec<TextField>,
    slides: Vec<Slide>,
    source_select: Entity<SelectState<Vec<SharedString>>>,
    delay_select: Entity<SelectState<Vec<SharedString>>>,
    delay_options: Vec<u32>,
    applied_delay: u32,
    approval_select: Entity<SelectState<Vec<SharedString>>>,
    config_path: Entity<InputState>,
    remembered: Remembered,
    /// Backdrop kind whose controls are shown. Differs from the stored kind while the user is
    /// choosing the file an Image or ASCII-file backdrop still needs.
    shown_kind: Kind,
    applied_kind: Kind,
    ascii_file_mode: bool,
    applied_source: String,
    notice: Option<String>,
    reset_armed: bool,
    _subs: Vec<Subscription>,
}

impl SettingsView {
    fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = workspace.read(cx).config().clone();
        let mut remembered = Remembered::default();
        remembered.remember(&config.backdrop);
        let mut subs = Vec::new();

        let texts = TextId::ALL
            .iter()
            .map(|&id| {
                let value = text_value(id, &config, &remembered);
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(id.placeholder()).default_value(value.clone()));
                subs.push(cx.subscribe_in(&input, window, move |this, _, event: &InputEvent, _, cx| this.text_event(id, event, cx)));
                TextField { input, applied: value, error: None }
            })
            .collect();

        let slides = SliderId::ALL
            .iter()
            .map(|&id| {
                let (min, max, step) = id.range();
                let value = id.get(&config, &remembered);
                let state = cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(value));
                subs.push(cx.subscribe_in(&state, window, move |this, _, event: &SliderEvent, window, cx| this.slider_event(id, event, window, cx)));
                Slide { state, applied: value }
            })
            .collect();

        let ascii_source = remembered.ascii_in(&config.backdrop).source;
        let ascii_file_mode = is_file_source(&ascii_source);
        let source_select = cx.new(|cx| {
            SelectState::new(source_items(), Some(IndexPath::default().row(source_index(&ascii_source, ascii_file_mode))), window, cx)
        });
        subs.push(cx.subscribe_in(&source_select, window, |this, _, event: &SelectEvent<Vec<SharedString>>, _, cx| {
            let SelectEvent::Confirm(value) = event;
            if let Some(value) = value {
                this.choose_source(value, cx);
            }
        }));

        let delay_options = delay_options(config.recap_idle_seconds);
        let delay_select = cx.new(|cx| {
            let labels: Vec<SharedString> = delay_options.iter().map(|s| delay_label(*s).into()).collect();
            let at = delay_options.iter().position(|s| *s == config.recap_idle_seconds);
            SelectState::new(labels, at.map(|ix| IndexPath::default().row(ix)), window, cx)
        });
        subs.push(cx.subscribe_in(&delay_select, window, |this, _, event: &SelectEvent<Vec<SharedString>>, _, cx| {
            let SelectEvent::Confirm(value) = event;
            if let Some(value) = value {
                this.choose_delay(value, cx);
            }
        }));

        let approval_labels = approval_labels();
        let approval_select = cx.new(|cx| {
            let at = approval_index(&config.approval_mode);
            SelectState::new(approval_labels, Some(IndexPath::default().row(at)), window, cx)
        });
        subs.push(cx.subscribe_in(&approval_select, window, |this, _, event: &SelectEvent<Vec<SharedString>>, _, cx| {
            let SelectEvent::Confirm(value) = event;
            if let Some(value) = value {
                let mode = approval_value(value);
                this.edit(cx, move |config, _| config.approval_mode = mode);
            }
        }));

        let config_path = cx.new(|cx| InputState::new(window, cx).default_value(Config::path().display().to_string()));
        subs.push(cx.observe_in(&workspace, window, |this, _, window, cx| this.sync(window, cx, false)));

        let kind = Kind::of(&config.backdrop);
        Self {
            workspace,
            texts,
            slides,
            source_select,
            delay_select,
            applied_delay: config.recap_idle_seconds,
            approval_select,
            delay_options,
            config_path,
            remembered,
            shown_kind: kind,
            applied_kind: kind,
            ascii_file_mode,
            applied_source: ascii_source,
            notice: None,
            reset_armed: false,
            _subs: subs,
        }
    }

    fn config(&self, cx: &App) -> Config {
        self.workspace.read(cx).config().clone()
    }

    fn store(&mut self, config: Config, cx: &mut Context<Self>) -> Result<(), String> {
        let backdrop = config.backdrop.clone();
        let result = self.workspace.update(cx, |workspace, cx| workspace.set_config(config, cx));
        // Remember at once rather than on the next sync: a follow-up change may come first.
        if result.is_ok() {
            self.remembered.remember(&backdrop);
        }
        result
    }

    /// Applies an edit to the stored config, showing a rejection in the notice line.
    fn edit(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Config, &Remembered)) -> bool {
        let mut config = self.config(cx);
        edit(&mut config, &self.remembered);
        let result = self.store(config, cx);
        self.notice = result.as_ref().err().cloned();
        cx.notify();
        result.is_ok()
    }

    /// Pulls control state in line with the stored config. Controls whose stored value did not
    /// change since we last looked (or wrote it) are left alone, so typing is never clobbered.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>, force: bool) {
        let config = self.config(cx);
        self.remembered.remember(&config.backdrop);

        let kind = Kind::of(&config.backdrop);
        if force || kind != self.applied_kind {
            self.applied_kind = kind;
            self.shown_kind = kind;
        }
        let ascii_source = self.remembered.ascii_in(&config.backdrop).source;
        if force || ascii_source != self.applied_source {
            self.applied_source = ascii_source.clone();
            self.ascii_file_mode = is_file_source(&ascii_source);
            let ix = source_index(&ascii_source, self.ascii_file_mode);
            self.source_select.update(cx, |select, cx| select.set_selected_index(Some(IndexPath::default().row(ix)), window, cx));
        }

        for id in TextId::ALL {
            let want = text_value(id, &config, &self.remembered);
            let field = &mut self.texts[id as usize];
            if force || field.applied != want {
                field.applied = want.clone();
                field.error = None;
                field.input.update(cx, |input, cx| input.set_value(want, window, cx));
            }
        }
        for id in SliderId::ALL {
            let want = id.get(&config, &self.remembered);
            let slide = &mut self.slides[id as usize];
            if force || (slide.applied - want).abs() > 1e-4 {
                slide.applied = want;
                slide.state.update(cx, |state, cx| state.set_value(want, window, cx));
            }
        }

        if force {
            let at = approval_index(&config.approval_mode);
            self.approval_select.update(cx, |select, cx| select.set_selected_index(Some(IndexPath::default().row(at)), window, cx));
        }

        let seconds = config.recap_idle_seconds;
        if force || seconds != self.applied_delay {
            self.applied_delay = seconds;
            self.set_delay_options(seconds, window, cx);
        }
        cx.notify();
    }

    fn set_delay_options(&mut self, seconds: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.delay_options = delay_options(seconds);
        let labels: Vec<SharedString> = self.delay_options.iter().map(|s| delay_label(*s).into()).collect();
        let at = self.delay_options.iter().position(|s| *s == seconds);
        self.delay_select.update(cx, |select, cx| {
            select.set_items(labels, window, cx);
            select.set_selected_index(at.map(|ix| IndexPath::default().row(ix)), window, cx);
        });
    }

    fn text_event(&mut self, id: TextId, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Change if id.applies_while_typing() => self.commit_text(id, cx),
            InputEvent::PressEnter { .. } | InputEvent::Blur => self.commit_text(id, cx),
            _ => {}
        }
    }

    fn commit_text(&mut self, id: TextId, cx: &mut Context<Self>) {
        let raw = self.texts[id as usize].input.read(cx).value().to_string();
        let mut config = self.config(cx);
        let result = apply_text(id, &raw, &mut config, &self.remembered).and_then(|applied| {
            if applied == self.texts[id as usize].applied {
                return Ok(applied);
            }
            self.store(config, cx).map(|()| applied)
        });
        let field = &mut self.texts[id as usize];
        match result {
            Ok(applied) => {
                field.applied = applied;
                field.error = None;
                self.notice = None;
            }
            Err(error) => field.error = Some(error),
        }
        cx.notify();
    }

    fn slider_event(&mut self, id: SliderId, event: &SliderEvent, window: &mut Window, cx: &mut Context<Self>) {
        let SliderEvent::Change(value) = event else { return };
        let value = id.snap(value.start());
        if (self.slides[id as usize].applied - value).abs() < 1e-4 {
            return;
        }
        let mut config = self.config(cx);
        id.set(&mut config, value);
        match self.store(config, cx) {
            Ok(()) => {
                self.slides[id as usize].applied = value;
                self.notice = None;
            }
            Err(error) => {
                self.notice = Some(error);
                let stored = id.get(&self.config(cx), &self.remembered);
                self.slides[id as usize].applied = stored;
                self.slides[id as usize].state.update(cx, |state, cx| state.set_value(stored, window, cx));
            }
        }
        cx.notify();
    }

    /// Puts `value` into field `id` and applies it.
    fn set_text(&mut self, id: TextId, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.texts[id as usize].input.update(cx, |input, cx| input.set_value(value.to_owned(), window, cx));
        self.commit_text(id, cx);
    }

    fn pick_background(&mut self, value: &'static str, cx: &mut Context<Self>) {
        self.edit(cx, move |config, _| apply_background_preset(config, value));
    }

    fn choose_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.shown_kind = kind;
        if let Some(backdrop) = self.remembered.backdrop_for(kind) {
            self.edit(cx, move |config, _| config.backdrop = backdrop);
        }
        cx.notify();
    }

    fn choose_source(&mut self, value: &SharedString, cx: &mut Context<Self>) {
        let Some(ix) = source_items().iter().position(|item| item == value) else { return };
        match BUILTIN_ASCII.get(ix) {
            Some(name) => {
                self.ascii_file_mode = false;
                let name = (*name).to_owned();
                if self.edit(cx, move |config, mem| config.backdrop = mem.with_ascii(&config.backdrop, |a| a.source = name)) {
                    self.applied_source = BUILTIN_ASCII[ix].to_owned();
                }
            }
            None => {
                self.ascii_file_mode = true;
                let field = &self.texts[TextId::AsciiPath as usize];
                // A path typed earlier applies right away; otherwise wait for one.
                if !field.input.read(cx).value().trim().is_empty() {
                    self.commit_text(TextId::AsciiPath, cx);
                }
            }
        }
        cx.notify();
    }

    fn choose_delay(&mut self, label: &SharedString, cx: &mut Context<Self>) {
        let Some(seconds) = self.delay_options.iter().copied().find(|s| delay_label(*s) == label.as_ref()) else { return };
        if self.edit(cx, move |config, _| config.recap_idle_seconds = seconds) {
            self.applied_delay = seconds;
        }
    }

    fn browse(&mut self, id: TextId, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Choose".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| this.set_text(id, &path.to_string_lossy(), window, cx));
        })
        .detach();
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_armed = false;
        match self.store(Config::default(), cx) {
            Ok(()) => {
                self.notice = None;
                self.remembered = Remembered::default();
                self.sync(window, cx, true);
            }
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }
}

// ---------------------------------------------------------------------------------------------
// Rendering

const LABEL_WIDTH: f32 = 112.0;

fn heading(title: &str, reset: Option<AnyElement>, p: Palette) -> Div {
    h_flex()
        .w_full()
        .pb_2()
        .gap_2p5()
        .items_center()
        .border_b_1()
        .border_color(p.border)
        .child(div().w(px(3.)).h(px(16.)).rounded_full().bg(p.accent))
        .child(div().flex_1().text_base().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(title.to_owned()))
        .children(reset)
}

fn section(title: &str, p: Palette) -> Div {
    v_flex().w_full().gap_3().child(heading(title, None, p))
}

fn row(label: impl Into<SharedString>, p: Palette) -> Div {
    h_flex().w_full().gap_3().items_center().min_h(px(30.)).child(label_cell(label, p))
}

fn label_cell(label: impl Into<SharedString>, p: Palette) -> Div {
    div().w(px(LABEL_WIDTH)).flex_shrink_0().text_sm().text_color(p.text).child(label.into())
}

fn note(text: impl Into<SharedString>, p: Palette) -> Div {
    div().w_full().text_xs().text_color(p.muted).child(text.into())
}

fn error_line(error: Option<&String>, p: Palette) -> Option<Div> {
    error.map(|error| div().text_xs().text_color(p.danger).child(error.clone()))
}

fn swatch_edge(p: Palette) -> Hsla {
    Hsla { a: 0.28, ..p.text }
}

impl SettingsView {
    fn field(&self, id: TextId, p: Palette) -> Div {
        let field = &self.texts[id as usize];
        v_flex().w_full().gap_1().child(Input::new(&field.input).small()).children(error_line(field.error.as_ref(), p))
    }

    /// Hex input with a small preview of the colour it stands for.
    fn colour_field(&self, id: TextId, preview: Hsla, p: Palette) -> Div {
        let field = &self.texts[id as usize];
        let dot = div().size(px(12.)).rounded_full().bg(preview).border_1().border_color(swatch_edge(p));
        v_flex()
            .w(px(150.))
            .gap_1()
            .child(Input::new(&field.input).small().prefix(dot))
            .children(error_line(field.error.as_ref(), p))
    }

    fn swatches(&self, id: TextId, current: &str, table: &'static [(&'static str, &'static str)], named: bool, p: Palette, cx: &mut Context<Self>) -> Div {
        h_flex().gap_2().flex_wrap().children(table.iter().enumerate().map(|(ix, &(name, value))| {
            let selected = same_hex(current, value);
            let colour = hex(parse_hex(value).unwrap_or(0), 1.0);
            let dot = div()
                .id(SharedString::from(format!("swatch-{id:?}-{ix}")))
                .size(px(30.))
                .p(px(3.))
                .rounded_full()
                .border_2()
                .border_color(if selected { p.text } else { transparent_black() })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if id == TextId::Background {
                        this.pick_background(value, cx);
                    } else {
                        this.set_text(id, value, window, cx);
                    }
                }))
                .child(div().size_full().rounded_full().bg(colour).border_1().border_color(swatch_edge(p)));
            v_flex()
                .items_center()
                .gap_1()
                .child(dot)
                .when(named, |d| d.child(div().text_xs().text_color(if selected { p.text } else { p.muted }).child(name)))
        }))
    }

    fn slider_row(&self, id: SliderId, config: &Config, p: Palette) -> Div {
        let value = id.get(config, &self.remembered);
        row(id.label(), p)
            .child(div().flex_1().child(Slider::new(&self.slides[id as usize].state).accessibility_label(id.label())))
            .child(div().w(px(60.)).flex_shrink_0().text_right().text_xs().text_color(p.muted).child(id.format(value)))
    }

    fn switch_row(
        &self,
        id: &'static str,
        title: &'static str,
        detail: &'static str,
        checked: bool,
        p: Palette,
        cx: &mut Context<Self>,
        set: fn(&mut Config, bool),
    ) -> Div {
        h_flex()
            .w_full()
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(div().text_sm().text_color(p.text).child(title))
                    .child(div().text_xs().text_color(p.muted).child(detail)),
            )
            .child(Switch::new(id).checked(checked).accessibility_label(title).on_click(cx.listener(move |this, value: &bool, _, cx| {
                let value = *value;
                this.edit(cx, move |config, _| set(config, value));
            })))
    }

    fn file_row(&self, id: TextId, label: &'static str, p: Palette, cx: &mut Context<Self>) -> Div {
        let field = &self.texts[id as usize];
        v_flex()
            .w_full()
            .gap_1()
            .child(
                row(label, p).child(div().flex_1().min_w_0().child(Input::new(&field.input).small())).child(
                    Button::new(SharedString::from(format!("browse-{id:?}")))
                        .small()
                        .outline()
                        .label("Browse")
                        .on_click(cx.listener(move |this, _, window, cx| this.browse(id, window, cx))),
                ),
            )
            .children(error_line(field.error.as_ref(), p).map(|e| div().pl(px(LABEL_WIDTH + 12.)).child(e)))
    }

    /// A section with its Reset button, greyed out while the section already holds the defaults.
    fn category(&self, category: Category, config: &Config, p: Palette, cx: &mut Context<Self>) -> Div {
        let at_defaults = category_is_default(config, category);
        let reset = Button::new(SharedString::from(format!("reset-{category:?}")))
            .ghost()
            .xsmall()
            .label("Reset")
            .disabled(at_defaults)
            .on_click(cx.listener(move |this, _, window, cx| this.reset_category(category, window, cx)))
            .into_any_element();
        v_flex().w_full().gap_3().child(heading(category.title(), Some(reset), p))
    }

    fn reset_category(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        let mut config = self.config(cx);
        reset_category(&mut config, category);
        match self.store(config, cx) {
            Ok(()) => {
                self.notice = None;
                if category == Category::Backdrop {
                    self.remembered = Remembered::default();
                }
                self.sync(window, cx, true);
            }
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }

    fn theme_section(&self, config: &Config, p: Palette, cx: &mut Context<Self>) -> Div {
        let preview = |value: &str| hex(parse_hex(value).unwrap_or(0), 1.0);
        self.category(Category::Theme, config, p, cx)
            .child(
                row("Presets", p)
                    .child(h_flex().gap_2().flex_wrap().children(crate::themes::PRESETS.iter().enumerate().map(|(ix, preset)| {
                        let button = Button::new(SharedString::from(format!("preset-{ix}"))).small().label(preset.name);
                        let button = if preset.is_active(config) { button.primary() } else { button.outline() };
                        button.on_click(cx.listener(move |this, _, _, cx| {
                            this.edit(cx, move |config, _| preset.apply(config));
                        }))
                    })))
                    .child(note("Colours plus an animated backdrop.", p).w_auto().flex_1()),
            )
            .child(
                h_flex().w_full().gap_3().items_start().child(label_cell("Accent", p).pt(px(4.))).child(
                    v_flex()
                        .flex_1()
                        .gap_2()
                        .child(self.swatches(TextId::Accent, &config.accent, &ACCENT_SWATCHES, false, p, cx))
                        .child(self.colour_field(TextId::Accent, preview(&config.accent), p)),
                ),
            )
            .child(
                h_flex().w_full().gap_3().items_start().child(label_cell("Background", p).pt(px(4.))).child(
                    v_flex()
                        .flex_1()
                        .gap_2()
                        .child(self.swatches(TextId::Background, &config.background, &BACKGROUND_SWATCHES, true, p, cx))
                        .child(self.colour_field(TextId::Background, preview(&config.background), p)),
                ),
            )
            .child(row("Text", p).child(self.colour_field(TextId::Text, preview(&config.text), p)))
            .child(row("Muted text", p).child(self.colour_field(TextId::Muted, preview(&config.muted), p)))
            .when(low_contrast(config), |d| {
                d.child(div().text_xs().text_color(p.danger).child("Text and background are both light or both dark; pick a contrasting text colour."))
            })
    }

    fn typography_section(&self, config: &Config, p: Palette, cx: &mut Context<Self>) -> Div {
        self.category(Category::Typography, config, p, cx)
            .child(row("UI font", p).child(div().flex_1().child(self.field(TextId::Font, p))))
            .child(row("Monospace font", p).child(div().flex_1().child(self.field(TextId::MonoFont, p))))
            .child(note("Leave a field empty for the default font. Applied on Enter or when the field loses focus.", p))
    }

    fn layout_section(&self, config: &Config, p: Palette, cx: &mut Context<Self>) -> Div {
        let mut body = self.category(Category::Layout, config, p, cx);
        for id in [SliderId::ContentWidth, SliderId::SidebarWidth, SliderId::ActivityWidth, SliderId::PanelOpacity, SliderId::BackdropFade] {
            body = body.child(self.slider_row(id, config, p));
        }
        body
    }

    fn backdrop_section(&self, config: &Config, p: Palette, cx: &mut Context<Self>) -> Div {
        let mut body = self.category(Category::Backdrop, config, p, cx).child(
            h_flex().w_full().gap_2().children(Kind::ALL.iter().map(|&kind| {
                let button = Button::new(SharedString::from(format!("kind-{kind:?}"))).small().label(kind.label());
                let button = if kind == self.shown_kind { button.primary() } else { button.outline() };
                button.on_click(cx.listener(move |this, _, _, cx| this.choose_kind(kind, cx)))
            })),
        );
        match self.shown_kind {
            Kind::None => body.child(note("No picture behind the chat.", p)),
            Kind::Image => {
                body = body.child(self.file_row(TextId::ImagePath, "Image file", p, cx));
                if matches!(config.backdrop, Backdrop::Image { .. }) {
                    body.child(self.slider_row(SliderId::ImageOpacity, config, p))
                } else {
                    body.child(note("Choose an image file to use it as the backdrop.", p))
                }
            }
            Kind::Ascii => {
                let colour = self.remembered.ascii_in(&config.backdrop).color.as_deref().and_then(parse_hex).unwrap_or_else(|| parse_hex(&config.accent).unwrap_or(0));
                body = body.child(row("Source", p).child(div().w(px(180.)).child(Select::new(&self.source_select).small().accessibility_label("ASCII source"))));
                if self.ascii_file_mode {
                    body = body.child(self.file_row(TextId::AsciiPath, "ASCII file", p, cx));
                    if !matches!(&config.backdrop, Backdrop::Ascii { source, .. } if is_file_source(source)) {
                        body = body.child(note("Choose a text file; frames are separated by a line holding only ---.", p));
                    }
                }
                body
                    .child(row("Colour", p).child(self.colour_field(TextId::AsciiColor, hex(colour, 1.0), p)).child(note("Blank follows the accent.", p).w_auto().flex_1()))
                    .child(self.slider_row(SliderId::AsciiOpacity, config, p))
                    .child(self.slider_row(SliderId::AsciiFps, config, p))
                    .child(self.slider_row(SliderId::AsciiCell, config, p))
            }
            Kind::Scene => {
                let current = self.remembered.scene_in(&config.backdrop).scene;
                body.child(row("Scene", p).child(h_flex().gap_2().children(crate::scene::SCENES.iter().map(|(name, label)| {
                    let name = *name;
                    let button = Button::new(SharedString::from(format!("scene-{name}"))).small().label(*label);
                    let button = if name == current { button.primary() } else { button.outline() };
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.edit(cx, move |config, mem| {
                            let mut s = mem.scene_in(&config.backdrop);
                            s.scene = name.to_owned();
                            config.backdrop = Backdrop::Scene { scene: s.scene, opacity: s.opacity, fps: s.fps, cell_px: s.cell_px };
                        });
                    }))
                }))))
                .child(note("Drawn in its own colours, so the accent does not tint it. Lower Panel opacity and Backdrop fade (Layout) to see more of it.", p))
                .child(self.slider_row(SliderId::SceneOpacity, config, p))
                .child(self.slider_row(SliderId::SceneFps, config, p))
                .child(self.slider_row(SliderId::SceneCell, config, p))
            }
        }
    }

    fn behaviour_section(&self, config: &Config, p: Palette, cx: &mut Context<Self>) -> Div {
        self.category(Category::Behaviour, config, p, cx)
            .child(row("Tool approval", p).child(div().w(px(260.)).child(Select::new(&self.approval_select).small().accessibility_label("Tool approval mode"))))
            .child(note("Applies to chats started from now on; a running chat keeps its mode. Prompts appear in the chat.", p))
            .child(self.switch_row("sw-notifications", "Notifications", "A desktop notification when a chat finishes or needs you while Helm is in the background", config.notifications, p, cx, |c, v| c.notifications = v))
            .child(self.switch_row("sw-dictation", "Dictation", "Speech-to-text for the Dictate button; applies to chats started afterwards", config.dictation, p, cx, |c, v| c.dictation = v))
            .child(self.switch_row("sw-animations", "Animations", "Fade and slide transitions", config.animations, p, cx, |c, v| c.animations = v))
            .child(self.switch_row("sw-recap", "Recap", "A short summary of where things stand after the chat goes idle", config.recap, p, cx, |c, v| c.recap = v))
            .child(row("Recap after", p).child(div().w(px(150.)).child(Select::new(&self.delay_select).small().disabled(!config.recap).accessibility_label("Recap idle delay"))))
            .child(self.switch_row("sw-suggestions", "Suggestions", "Suggested next messages above the composer", config.suggestions, p, cx, |c, v| c.suggestions = v))
            .child(self.switch_row("sw-autocomplete", "Autocomplete", "@file and slash-command menus in the composer", config.autocomplete, p, cx, |c, v| c.autocomplete = v))
            .child(row("Helper model", p).child(div().flex_1().child(self.field(TextId::Helper, p))))
            .child(note("Recaps and suggestions use this model or omp role. The default is smol. Applied on Enter or blur.", p))
    }

    fn footer(&self, p: Palette, cx: &mut Context<Self>) -> Div {
        let mono = cx.theme().mono_font_family.clone();
        let shortcuts = [
            ("Ctrl+N", "New chat"),
            ("Ctrl+W", "Close chat"),
            ("Ctrl+Tab", "Next chat (Alt+1 to 9 jump to one)"),
            ("Ctrl+K", "Commands"),
            ("Ctrl+F", "Find in chat"),
            ("Up", "Edit your last message (empty composer)"),
            ("Ctrl+B", "Cycle backdrops"),
            ("Ctrl+,", "Settings"),
            ("Enter", "Send"),
            ("Shift+Enter", "Newline"),
            ("Ctrl+Enter", "Queue as follow-up"),
        ];
        let reset = if self.reset_armed {
            h_flex()
                .gap_2()
                .child(
                    Button::new("reset-confirm")
                        .small()
                        .danger()
                        .label("Reset everything")
                        .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx))),
                )
                .child(Button::new("reset-cancel").small().ghost().label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                    this.reset_armed = false;
                    cx.notify();
                })))
                .child(div().text_xs().text_color(p.muted).child("Restores every setting above."))
        } else {
            h_flex().gap_2().child(Button::new("reset").small().outline().label("Reset to defaults").on_click(cx.listener(|this, _, _, cx| {
                this.reset_armed = true;
                cx.notify();
            })))
        };
        section("About", p)
            .child(reset)
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(p.muted).child("Settings file"))
                    .child(div().text_color(p.muted).child(Input::new(&self.config_path).small().readonly(true))),
            )
            .child(div().pt_1().text_xs().text_color(p.muted).child("Shortcuts"))
            .child(v_flex().gap_1p5().children(shortcuts.into_iter().map(|(keys, what)| {
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        h_flex().w(px(104.)).flex_shrink_0().child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(p.surface_hi)
                                .border_1()
                                .border_color(p.border)
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.text)
                                .child(keys),
                        ),
                    )
                    .child(div().text_sm().text_color(p.muted).child(what))
            })))
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.global::<Palette>();
        let config = self.config(cx);
        v_flex()
            .w_full()
            .gap_8()
            .pt_2()
            .pb_8()
            .text_color(p.text)
            .children(self.notice.clone().map(|notice| div().w_full().text_sm().text_color(p.danger).child(notice)))
            .child(self.theme_section(&config, p, cx))
            .child(self.typography_section(&config, p, cx))
            .child(self.layout_section(&config, p, cx))
            .child(self.backdrop_section(&config, p, cx))
            .child(self.behaviour_section(&config, p, cx))
            .child(self.footer(p, cx))
    }
}

#[cfg(test)]
mod tests {
    // No `use super::*`: gpui-kit's glob exports a `test` macro that would shadow `#[test]`.
    use super::{
        ACCENT_SWATCHES, OMP_DEFAULT, approval_index, approval_labels, approval_value, BACKGROUND_SWATCHES, Kind, Remembered, SliderId, TextId, apply_background_preset, apply_text, delay_label, delay_options,
        is_light, low_contrast, normalize_hex, optional_text, same_hex, source_index, source_items, text_value,
    };
    use crate::config::{BUILTIN_ASCII, Backdrop, Config, parse_hex};

    fn ascii(source: &str) -> Backdrop {
        Backdrop::Ascii { source: source.into(), opacity: 0.3, color: Some("#112233".into()), fps: 5.0, cell_px: 20.0 }
    }

    #[test]
    fn hex_is_normalised_and_validated() {
        assert_eq!(normalize_hex("#A78BFA").as_deref(), Some("#a78bfa"));
        assert_eq!(normalize_hex("  a78bfa ").as_deref(), Some("#a78bfa"));
        for bad in ["", "#", "#fff", "#12345", "#1234567", "##123456", "#12345g", "+12345a", "red"] {
            assert_eq!(normalize_hex(bad), None, "{bad:?}");
        }
        assert!(same_hex("#A78BFA", "#a78bfa"));
        assert!(!same_hex("#a78bfa", "nope"));
    }

    #[test]
    fn swatch_tables_hold_distinct_valid_colours() {
        for table in [&ACCENT_SWATCHES[..], &BACKGROUND_SWATCHES[..]] {
            for (name, value) in table {
                assert_eq!(normalize_hex(value).as_deref(), Some(*value), "{name}");
                assert!(parse_hex(value).is_some());
            }
            let mut values: Vec<_> = table.iter().map(|(_, v)| *v).collect();
            values.sort_unstable();
            values.dedup();
            assert_eq!(values.len(), table.len());
        }
        let defaults = Config::default();
        assert!(ACCENT_SWATCHES.iter().any(|(_, v)| same_hex(v, &defaults.accent)));
        assert!(BACKGROUND_SWATCHES.iter().any(|(_, v)| same_hex(v, &defaults.background)));
        let light: Vec<_> = BACKGROUND_SWATCHES.iter().filter(|(_, v)| is_light(v)).map(|(n, _)| *n).collect();
        assert_eq!(light, ["Paper"]);
    }

    #[test]
    fn background_presets_keep_text_readable() {
        let mut config = Config::default();
        apply_background_preset(&mut config, "#f6f5f1");
        assert_eq!((config.background.as_str(), config.text.as_str(), config.muted.as_str()), ("#f6f5f1", "#18181b", "#6b6b76"));
        assert!(!low_contrast(&config));
        apply_background_preset(&mut config, "#0b1020");
        assert_eq!((config.text.as_str(), config.muted.as_str()), ("#e8e8ec", "#8c8c98"));
        // A text colour that already contrasts is left alone.
        config.text = "#ffffff".into();
        apply_background_preset(&mut config, "#15161a");
        assert_eq!(config.text, "#ffffff");
        config.text = "#fafafa".into();
        config.background = "#ffffff".into();
        assert!(low_contrast(&config));
    }

    #[test]
    fn blank_font_means_default() {
        let mem = Remembered::default();
        let mut config = Config { font: Some("Inter".into()), ..Config::default() };
        assert_eq!(apply_text(TextId::Font, "   ", &mut config, &mem), Ok(String::new()));
        assert_eq!(config.font, None);
        assert_eq!(apply_text(TextId::MonoFont, " JetBrains Mono ", &mut config, &mem), Ok("JetBrains Mono".into()));
        assert_eq!(config.mono_font.as_deref(), Some("JetBrains Mono"));
        assert_eq!(optional_text("\t"), None);
    }

    #[test]
    fn invalid_text_changes_nothing() {
        let mem = Remembered::default();
        let mut config = Config::default();
        assert!(apply_text(TextId::Accent, "#12", &mut config, &mem).is_err());
        assert!(apply_text(TextId::AsciiColor, "pink", &mut config, &mem).is_err());
        assert!(apply_text(TextId::Helper, "  ", &mut config, &mem).is_err());
        assert!(apply_text(TextId::ImagePath, "", &mut config, &mem).is_err());
        assert!(apply_text(TextId::AsciiPath, "", &mut config, &mem).is_err());
        assert_eq!(config.accent, Config::default().accent);
        assert_eq!(config.helper_model, "smol");
        assert!(matches!(config.backdrop, Backdrop::Ascii { .. }));
    }

    #[test]
    fn colour_inputs_store_lowercase_hex() {
        let mem = Remembered::default();
        let mut config = Config::default();
        assert_eq!(apply_text(TextId::Background, "F6F5F1", &mut config, &mem), Ok("#f6f5f1".into()));
        assert_eq!(config.background, "#f6f5f1");
        config.validate().unwrap();
    }

    #[test]
    fn ascii_color_blank_follows_accent() {
        let mut mem = Remembered::default();
        let mut config = Config { backdrop: ascii("rain"), ..Config::default() };
        mem.remember(&config.backdrop);
        assert_eq!(apply_text(TextId::AsciiColor, "", &mut config, &mem), Ok(String::new()));
        let Backdrop::Ascii { color, source, fps, .. } = &config.backdrop else { panic!("still ascii") };
        assert_eq!((color.as_deref(), source.as_str(), *fps), (None, "rain", 5.0));
    }

    #[test]
    fn switching_kind_restores_the_previous_values() {
        let mut mem = Remembered::default();
        let original = ascii("waves");
        mem.remember(&original);
        mem.remember(&Backdrop::Image { path: "/tmp/a.png".into(), opacity: 0.4 });
        mem.remember(&Backdrop::None);

        let Some(Backdrop::Ascii { source, opacity, color, fps, cell_px }) = mem.backdrop_for(Kind::Ascii) else { panic!() };
        assert_eq!((source.as_str(), opacity, color.as_deref(), fps, cell_px), ("waves", 0.3, Some("#112233"), 5.0, 20.0));
        let Some(Backdrop::Image { path, opacity }) = mem.backdrop_for(Kind::Image) else { panic!() };
        assert_eq!((path.as_str(), opacity), ("/tmp/a.png", 0.4));
        assert!(matches!(mem.backdrop_for(Kind::None), Some(Backdrop::None)));
    }

    #[test]
    fn image_without_a_path_waits_for_one() {
        let mem = Remembered::default();
        assert!(mem.backdrop_for(Kind::Image).is_none());
        assert!(matches!(mem.backdrop_for(Kind::Ascii), Some(Backdrop::Ascii { ref source, .. }) if source == BUILTIN_ASCII[0]));
    }

    #[test]
    fn picking_an_ascii_path_keeps_other_ascii_settings() {
        let mut mem = Remembered::default();
        let mut config = Config { backdrop: Backdrop::None, ..Config::default() };
        mem.remember(&ascii("stars"));
        assert_eq!(apply_text(TextId::AsciiPath, " /tmp/art.txt ", &mut config, &mem), Ok("/tmp/art.txt".into()));
        let Backdrop::Ascii { source, opacity, fps, .. } = &config.backdrop else { panic!("ascii expected") };
        assert_eq!((source.as_str(), *opacity, *fps), ("/tmp/art.txt", 0.3, 5.0));
        assert_eq!(text_value(TextId::AsciiPath, &config, &mem), "/tmp/art.txt");
    }

    #[test]
    fn built_in_source_leaves_the_path_field_empty() {
        let mem = Remembered::default();
        let config = Config { backdrop: ascii("rain"), ..Config::default() };
        assert_eq!(text_value(TextId::AsciiPath, &config, &mem), "");
        assert_eq!(source_index("rain", false), 1);
        assert_eq!(source_index("rain", true), BUILTIN_ASCII.len());
        assert_eq!(source_index("/x/y.txt", false), BUILTIN_ASCII.len());
        assert_eq!(source_items().len(), BUILTIN_ASCII.len() + 1);
        assert_eq!(source_items().last().unwrap().as_ref(), "File...");
    }

    #[test]
    fn resetting_a_category_leaves_the_others_alone() {
        use super::{Category, category_is_default, reset_category};
        let mut config = Config::default();
        config.accent = "#ff0000".into();
        config.content_width = 1000.0;
        config.font = Some("Inter".into());
        config.recap = false;
        assert!(!category_is_default(&config, Category::Theme));
        reset_category(&mut config, Category::Theme);
        assert_eq!(config.accent, Config::default().accent);
        assert_eq!((config.content_width, config.font.as_deref(), config.recap), (1000.0, Some("Inter"), false));
        assert!(category_is_default(&config, Category::Theme));
        assert!(!category_is_default(&config, Category::Layout));
        reset_category(&mut config, Category::Layout);
        reset_category(&mut config, Category::Typography);
        reset_category(&mut config, Category::Behaviour);
        assert!(serde_json::to_value(&config).unwrap() == serde_json::to_value(Config::default()).unwrap());
    }

    #[test]
    fn approval_choices_round_trip() {
        assert_eq!(approval_index(""), 0);
        for (i, (value, label)) in crate::config::APPROVAL_MODES.iter().enumerate() {
            assert_eq!(approval_index(value), i + 1);
            assert_eq!(approval_value(label), *value);
            assert_eq!(approval_labels()[i + 1].as_ref(), *label);
        }
        assert_eq!(approval_value(OMP_DEFAULT), "");
    }

    #[test]
    fn delay_choices_include_a_stored_odd_value() {
        assert_eq!(delay_options(120), [30, 60, 120, 240, 600]);
        assert_eq!(delay_options(90), [30, 60, 90, 120, 240, 600]);
        assert_eq!(delay_options(3600), [30, 60, 120, 240, 600, 3600]);
        assert_eq!(delay_options(10), [10, 30, 60, 120, 240, 600]);
        let labels: Vec<_> = [30, 60, 90, 120, 600].into_iter().map(delay_label).collect();
        assert_eq!(labels, ["30 s", "1 min", "1 min 30 s", "2 min", "10 min"]);
    }

    #[test]
    fn sliders_snap_into_the_range_validate_accepts() {
        assert_eq!(SliderId::PanelOpacity.snap(0.8200001), 0.82);
        assert_eq!(SliderId::PanelOpacity.snap(1.4), 1.0);
        assert_eq!(SliderId::ContentWidth.snap(823.0), 820.0);
        assert_eq!(SliderId::ContentWidth.snap(100.0), 480.0);
        assert_eq!(SliderId::AsciiFps.snap(0.2), 0.0);
        assert_eq!(SliderId::AsciiCell.snap(5.0), 6.0);
        for id in SliderId::ALL {
            let (min, max, _) = id.range();
            for value in [min, max] {
                let mut config = Config { backdrop: ascii("plasma"), ..Config::default() };
                id.set(&mut config, id.snap(value));
                config.validate().unwrap_or_else(|e| panic!("{id:?} {value}: {e}"));
            }
        }
    }

    #[test]
    fn backdrop_sliders_only_touch_their_own_kind() {
        let mut config = Config { backdrop: Backdrop::None, ..Config::default() };
        SliderId::AsciiFps.set(&mut config, 3.0);
        SliderId::ImageOpacity.set(&mut config, 0.9);
        assert!(matches!(config.backdrop, Backdrop::None));
        let mem = Remembered::default();
        assert_eq!(SliderId::AsciiFps.get(&config, &mem), 12.0);
        assert_eq!(SliderId::AsciiFps.format(0.0), "frozen");
        assert_eq!(SliderId::PanelOpacity.format(0.82), "82%");
    }
}
