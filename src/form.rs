//! Renders the small HTML subset omp's `ask` tool sends as a `form` dialog, and
//! turns the user's answers back into the `data` map the agent expects.
//!
//! Supported: headings/legends, paragraphs, `pre`, radio and checkbox groups,
//! single checkboxes, text-like inputs, textarea, `select`, and `booldeck` cards.
//! Anything else contributes its text content so nothing is silently dropped.

extern crate gpui_kit as gpui;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::*;
use scraper::{ElementRef, Html, Node as DomNode};
use serde_json::{Map, Value};

#[derive(Clone)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

pub enum TextEntity {
    Single(Entity<InputState>),
    Multi(Entity<TextareaState>),
}

impl TextEntity {
    pub fn value(&self, cx: &App) -> String {
        match self {
            TextEntity::Single(e) => e.read(cx).value().to_string(),
            TextEntity::Multi(e) => e.read(cx).value().to_string(),
        }
    }
}

pub enum Field {
    Radio { name: String, choices: Vec<Choice>, selected: Option<usize>, other: Entity<InputState>, required: bool },
    Checks { name: String, choices: Vec<Choice>, selected: Vec<bool>, other: Entity<InputState>, lone: bool, required: bool },
    Text { name: String, label: String, entity: TextEntity, numeric: bool, required: bool },
    Select { name: String, choices: Vec<Choice>, selected: Option<usize>, required: bool },
    Bool { name: String, text: String, value: Option<bool> },
}

pub enum Node {
    Heading(String),
    Text(String),
    Pre(String),
    Field(Field),
}

pub struct Form {
    pub nodes: Vec<Node>,
}

pub struct Builders<'a, 'b> {
    pub window: &'a mut Window,
    pub cx: &'b mut App,
}

impl Builders<'_, '_> {
    fn single(&mut self, default: &str, placeholder: &str) -> Entity<InputState> {
        let (default, placeholder) = (default.to_owned(), placeholder.to_owned());
        let window = &mut *self.window;
        self.cx.new(|cx| InputState::new(window, cx).default_value(default).placeholder(placeholder))
    }

    fn multi(&mut self, default: &str, placeholder: &str) -> Entity<TextareaState> {
        let (default, placeholder) = (default.to_owned(), placeholder.to_owned());
        let window = &mut *self.window;
        self.cx.new(|cx| TextareaState::new(window, cx).rows(4).default_value(default).placeholder(placeholder))
    }
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn text_of(el: ElementRef) -> String {
    squash(&el.text().collect::<Vec<_>>().join(" "))
}

fn has_controls(el: ElementRef) -> bool {
    el.descendants().filter_map(ElementRef::wrap).any(|e| matches!(e.value().name(), "input" | "textarea" | "select"))
}

pub fn parse(html: &str, b: &mut Builders) -> Form {
    let doc = Html::parse_fragment(html);
    let mut form = Form { nodes: Vec::new() };
    walk(doc.root_element(), &mut form, b, None);
    form
}

fn walk(el: ElementRef, form: &mut Form, b: &mut Builders, label: Option<&str>) {
    for child in el.children() {
        match child.value() {
            DomNode::Text(t) => {
                let text = squash(t);
                if !text.is_empty() && !el.value().name().eq("label") {
                    form.nodes.push(Node::Text(text));
                }
            }
            DomNode::Element(_) => {
                let Some(e) = ElementRef::wrap(child) else { continue };
                element(e, form, b, label);
            }
            _ => {}
        }
    }
}

fn element(e: ElementRef, form: &mut Form, b: &mut Builders, label: Option<&str>) {
    let name = e.value().name();
    match name {
        "script" | "style" | "br" | "hr" => {}
        "legend" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => form.nodes.push(Node::Heading(text_of(e))),
        "pre" | "table" | "svg" => form.nodes.push(Node::Pre(e.text().collect::<Vec<_>>().join(" ").lines().map(squash).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"))),
        "img" => {
            if let Some(alt) = e.value().attr("alt") {
                form.nodes.push(Node::Text(format!("[image: {alt}]")));
            }
        }
        "booldeck" => {
            for card in e.descendants().filter_map(ElementRef::wrap).filter(|c| c.value().name() == "card") {
                if let Some(name) = card.value().attr("name") {
                    form.nodes.push(Node::Field(Field::Bool { name: name.to_owned(), text: text_of(card), value: None }));
                }
            }
        }
        "label" => {
            let own = squash(&e.children().filter_map(|c| match c.value() {
                DomNode::Text(t) => Some(t.to_string()),
                _ => None,
            }).collect::<Vec<_>>().join(" "));
            if has_controls(e) {
                walk(e, form, b, Some(&own));
            } else {
                form.nodes.push(Node::Text(text_of(e)));
            }
        }
        "input" => input(e, form, b, label),
        "textarea" => {
            let name = e.value().attr("name").unwrap_or("").to_owned();
            let default = e.text().collect::<String>();
            let entity = TextEntity::Multi(b.multi(default.trim_matches('\n'), e.value().attr("placeholder").unwrap_or("")));
            form.nodes.push(Node::Field(Field::Text {
                name,
                label: label.unwrap_or("").to_owned(),
                entity,
                numeric: false,
                required: e.value().attr("required").is_some(),
            }));
        }
        "select" => {
            let mut choices = Vec::new();
            let mut selected = None;
            for opt in e.descendants().filter_map(ElementRef::wrap).filter(|o| o.value().name() == "option") {
                let text = text_of(opt);
                if opt.value().attr("selected").is_some() {
                    selected = Some(choices.len());
                }
                choices.push(Choice { value: opt.value().attr("value").map(str::to_owned).unwrap_or_else(|| text.clone()), label: text });
            }
            if let Some(l) = label.filter(|l| !l.is_empty()) {
                form.nodes.push(Node::Heading(l.to_owned()));
            }
            let name = e.value().attr("name").unwrap_or("").to_owned();
            let required = e.value().attr("required").is_some();
            if e.value().attr("multiple").is_some() {
                let sel = choices.iter().enumerate().map(|(i, _)| Some(i) == selected).collect();
                let other = b.single("", "Other…");
                form.nodes.push(Node::Field(Field::Checks { name, choices, selected: sel, other, lone: false, required }));
            } else {
                form.nodes.push(Node::Field(Field::Select { name, choices, selected, required }));
            }
        }
        "p" | "li" | "summary" | "blockquote" | "dd" | "dt" | "caption" | "span" if !has_controls(e) => {
            let text = text_of(e);
            if !text.is_empty() {
                form.nodes.push(Node::Text(text));
            }
        }
        _ => {
            if has_controls(e) || e.children().any(|c| matches!(c.value(), DomNode::Element(_))) {
                walk(e, form, b, label);
            } else {
                let text = text_of(e);
                if !text.is_empty() {
                    form.nodes.push(Node::Text(text));
                }
            }
        }
    }
}

fn input(e: ElementRef, form: &mut Form, b: &mut Builders, label: Option<&str>) {
    let v = e.value();
    let kind = v.attr("type").unwrap_or("text");
    let name = v.attr("name").unwrap_or("").to_owned();
    let required = v.attr("required").is_some();
    let label_text = label.unwrap_or("").to_owned();
    match kind {
        "hidden" | "submit" | "button" | "reset" => {}
        "radio" | "checkbox" => {
            let choice = Choice {
                value: v.attr("value").map(str::to_owned).unwrap_or_else(|| if label_text.is_empty() { "on".into() } else { label_text.clone() }),
                label: if label_text.is_empty() { v.attr("value").unwrap_or(&name).to_owned() } else { label_text },
            };
            let checked = v.attr("checked").is_some();
            // Join an existing group with the same name.
            for node in form.nodes.iter_mut().rev() {
                match node {
                    Node::Field(Field::Radio { name: n, choices, selected, required: r, .. }) if kind == "radio" && *n == name => {
                        if checked {
                            *selected = Some(choices.len());
                        }
                        choices.push(choice);
                        *r |= required;
                        return;
                    }
                    Node::Field(Field::Checks { name: n, choices, selected, lone, required: r, .. }) if kind == "checkbox" && *n == name => {
                        choices.push(choice);
                        selected.push(checked);
                        *lone = false;
                        *r |= required;
                        return;
                    }
                    _ => {}
                }
            }
            let other = b.single("", "Other…");
            form.nodes.push(Node::Field(if kind == "radio" {
                Field::Radio { name, choices: vec![choice], selected: checked.then_some(0), other, required }
            } else {
                Field::Checks { name, choices: vec![choice], selected: vec![checked], other, lone: true, required }
            }));
        }
        other => {
            let numeric = other == "number" || other == "range";
            let entity = TextEntity::Single(b.single(v.attr("value").unwrap_or(""), v.attr("placeholder").unwrap_or("")));
            form.nodes.push(Node::Field(Field::Text { name, label: label_text, entity, numeric, required }));
        }
    }
}

impl Form {
    /// Answers keyed by field name, or the first missing required field.
    pub fn collect(&self, cx: &App) -> Result<Map<String, Value>, String> {
        let mut data = Map::new();
        for node in &self.nodes {
            let Node::Field(field) = node else { continue };
            match field {
                Field::Radio { name, choices, selected, other, required } => {
                    let other = other.read(cx).value().trim().to_owned();
                    if !other.is_empty() {
                        data.insert(name.clone(), Value::String(other));
                    } else if let Some(i) = selected {
                        data.insert(name.clone(), Value::String(choices[*i].value.clone()));
                    } else if *required {
                        return Err(format!("Choose an option for “{name}”."));
                    }
                }
                Field::Checks { name, choices, selected, other, lone, required } => {
                    let mut picked: Vec<Value> =
                        choices.iter().zip(selected).filter(|(_, on)| **on).map(|(c, _)| Value::String(c.value.clone())).collect();
                    let other = other.read(cx).value().trim().to_owned();
                    if !other.is_empty() {
                        picked.push(Value::String(other));
                    }
                    if picked.is_empty() {
                        if *required {
                            return Err(format!("Choose at least one option for “{name}”."));
                        }
                    } else if *lone && picked.len() == 1 && choices.len() == 1 {
                        data.insert(name.clone(), Value::Bool(true));
                    } else {
                        data.insert(name.clone(), Value::Array(picked));
                    }
                }
                Field::Text { name, entity, numeric, required, .. } => {
                    let text = entity.value(cx);
                    if text.trim().is_empty() {
                        if *required {
                            return Err(format!("“{name}” is required."));
                        }
                        continue;
                    }
                    let value = if *numeric {
                        let trimmed = text.trim();
                        if let Ok(n) = trimmed.parse::<i64>() {
                            Value::from(n)
                        } else {
                            match trimmed.parse::<f64>().ok().and_then(serde_json::Number::from_f64) {
                                Some(n) => Value::Number(n),
                                None => return Err(format!("“{name}” must be a number.")),
                            }
                        }
                    } else {
                        Value::String(text)
                    };
                    data.insert(name.clone(), value);
                }
                Field::Select { name, choices, selected, required } => match selected {
                    Some(i) => {
                        data.insert(name.clone(), Value::String(choices[*i].value.clone()));
                    }
                    None if *required => return Err(format!("Choose an option for “{name}”.")),
                    None => {}
                },
                Field::Bool { name, value, .. } => {
                    if let Some(v) = value {
                        data.insert(name.clone(), Value::Bool(*v));
                    }
                }
            }
        }
        Ok(data)
    }
}

impl Form {
    /// Click on choice `ci` of field node `ni`.
    pub fn act(&mut self, ni: usize, ci: usize) {
        let Some(Node::Field(field)) = self.nodes.get_mut(ni) else { return };
        match field {
            Field::Radio { selected, .. } | Field::Select { selected, .. } => {
                *selected = if *selected == Some(ci) { None } else { Some(ci) };
            }
            Field::Checks { selected, .. } => {
                if let Some(on) = selected.get_mut(ci) {
                    *on = !*on;
                }
            }
            Field::Bool { value, .. } => {
                let wanted = ci == 1;
                *value = if *value == Some(wanted) { None } else { Some(wanted) };
            }
            Field::Text { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    // No `use super::*`: gpui-kit's glob exports a `test` macro that would shadow `#[test]`.
    use super::{Builders, Field, Form, Node, parse};
    use gpui_kit::TestAppContext;
    use serde_json::{Map, Value, json};

    const HTML: &str = r#"<form>
        <fieldset><legend>Pick a color</legend>
            <label><input type="radio" name="color" value="red"> Red</label>
            <label><input type="radio" name="color" value="green" checked> Green</label>
        </fieldset>
        <fieldset><legend>Extras</legend>
            <label><input type="checkbox" name="extras" value="a"> A</label>
            <label><input type="checkbox" name="extras" value="b" checked> B</label>
        </fieldset>
        <label>Lifetime (days) <input type="number" name="ttl" value="30" min="1"></label>
        <label><input type="checkbox" name="agree"> I agree</label>
        <label>Plan <select name="plan"><option value="free">Free</option><option value="pro" selected>Pro</option></select></label>
    </form>"#;

    fn build(cx: &mut TestAppContext, html: &'static str) -> Form {
        let window = cx.add_window(|_, _| gpui::Empty);
        window.update(cx, |_, window, cx| parse(html, &mut Builders { window, cx: &mut *cx })).unwrap()
    }

    fn collect(cx: &mut TestAppContext, form: &Form) -> Result<Map<String, Value>, String> {
        cx.update(|cx| form.collect(cx))
    }

    #[gpui::test]
    fn defaults_become_answers(cx: &mut TestAppContext) {
        let form = build(cx, HTML);
        let data = collect(cx, &form).unwrap();
        assert_eq!(Value::Object(data), json!({"color": "green", "extras": ["b"], "ttl": 30, "plan": "pro"}));
    }

    #[gpui::test]
    fn clicks_change_answers(cx: &mut TestAppContext) {
        let mut form = build(cx, HTML);
        let index = |pred: &dyn Fn(&Field) -> bool| form.nodes.iter().position(|n| matches!(n, Node::Field(f) if pred(f))).unwrap();
        let color = index(&|f| matches!(f, Field::Radio { .. }));
        let extras = index(&|f| matches!(f, Field::Checks { lone: false, .. }));
        let agree = index(&|f| matches!(f, Field::Checks { lone: true, .. }));
        let plan = index(&|f| matches!(f, Field::Select { .. }));

        form.act(color, 0); // red
        form.act(extras, 0); // add A
        form.act(extras, 1); // remove B
        form.act(agree, 0);
        form.act(plan, 1); // clicking the selected option clears it
        let data = collect(cx, &form).unwrap();
        assert_eq!(Value::Object(data), json!({"color": "red", "extras": ["a"], "ttl": 30, "agree": true}));
    }

    #[gpui::test]
    fn required_group_blocks_submit(cx: &mut TestAppContext) {
        let form = build(cx, r#"<form><label><input type="radio" name="pick" value="x" required> X</label></form>"#);
        assert!(collect(cx, &form).is_err());
    }
}
