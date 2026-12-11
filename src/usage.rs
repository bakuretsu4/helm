//! The Usage sheet: how much of each provider's rate limits every signed-in account has used.
//!
//! The numbers come from `omp usage --json`, the same report omp's own `/usage` shows, so they cover
//! every provider and account omp knows about without Helm holding any credentials.

use std::process::{Command, Stdio};

extern crate gpui_kit as gpui;
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::Button,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use crate::{
    library::{card, heading},
    theme::{Palette, hex},
};

pub fn open(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| UsageView::new(window, cx));
    window.open_sheet(cx, move |sheet, _, _| sheet.title("Usage").size(px(520.)).resizable(false).child(view.clone()));
}

#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    pub label: String,
    /// How much is used, `0.0..=1.0` (more when over).
    pub used: f32,
    /// "71 of 100 requests" when the unit is not a percentage.
    pub amount: Option<String>,
    pub resets_at_ms: Option<i64>,
    pub exhausted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub provider: String,
    pub who: String,
    pub plan: Option<String>,
    pub limits: Vec<Limit>,
    /// Saved limit resets that can be spent with `omp usage reset`.
    pub free_resets: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub provider: String,
    pub who: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub accounts: Vec<Account>,
    pub problems: Vec<Problem>,
}

pub fn provider_name(id: &str) -> String {
    match id {
        "anthropic" => "Anthropic".into(),
        "openai" => "OpenAI".into(),
        "openai-codex" => "OpenAI Codex".into(),
        "github-copilot" => "GitHub Copilot".into(),
        "google-gemini-cli" => "Gemini CLI".into(),
        "google-antigravity" => "Antigravity".into(),
        "google" => "Google".into(),
        "openrouter" => "OpenRouter".into(),
        "kimi-code" => "Kimi Code".into(),
        "zai" => "Z.AI".into(),
        other => {
            let mut words: Vec<String> = Vec::new();
            for word in other.split(['-', '_']).filter(|w| !w.is_empty()) {
                let mut chars = word.chars();
                words.push(chars.next().map(|c| c.to_ascii_uppercase().to_string() + chars.as_str()).unwrap_or_default());
            }
            words.join(" ")
        }
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn limit_from(value: &Value) -> Limit {
    let amount = value.get("amount");
    let number = |key: &str| amount.and_then(|a| a.get(key)).and_then(Value::as_f64);
    let unit = amount.and_then(|a| text(a, "unit")).unwrap_or("");
    let used_amount = number("used");
    let limit_amount = number("limit");
    let used = number("usedFraction")
        .or_else(|| used_amount.zip(limit_amount).filter(|(_, l)| *l > 0.0).map(|(u, l)| u / l))
        .unwrap_or(0.0) as f32;
    let shown = match (unit, used_amount, limit_amount) {
        ("percent" | "", ..) | (_, None, _) => None,
        (unit, Some(u), Some(l)) => Some(format!("{} of {} {unit}", trim_number(u), trim_number(l))),
        (unit, Some(u), None) => Some(format!("{} {unit}", trim_number(u))),
    };
    Limit {
        label: text(value, "label").or_else(|| value.get("window").and_then(|w| text(w, "label"))).unwrap_or("Limit").to_owned(),
        used,
        amount: shown,
        resets_at_ms: value.get("window").and_then(|w| w.get("resetsAt")).and_then(Value::as_i64),
        exhausted: text(value, "status") == Some("exhausted"),
    }
}

fn trim_number(n: f64) -> String {
    if (n - n.round()).abs() < 0.005 { format!("{n:.0}") } else { format!("{n:.2}") }
}

/// What omp's cause string means for a person: the first line, and the common case spelled out.
fn short_cause(cause: &str) -> String {
    if cause.contains("Refresh token expired") || cause.contains("invalid_grant") {
        return "login expired, sign in again in Connections".into();
    }
    let first = cause.lines().next().unwrap_or(cause).trim();
    let mut short: String = first.chars().take(90).collect();
    if first.chars().count() > 90 {
        short.push('…');
    }
    short
}

/// Parses the JSON `omp usage --json` prints.
pub fn parse(json: &str, now_ms: i64) -> Result<Snapshot, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| format!("unreadable usage report: {e}"))?;
    let reports = root.get("reports").and_then(Value::as_array).ok_or("usage report has no `reports`")?;
    let mut accounts = Vec::new();
    for report in reports {
        let meta = report.get("metadata").cloned().unwrap_or(Value::Null);
        let provider = text(report, "provider").unwrap_or("unknown").to_owned();
        let who = text(&meta, "email").or_else(|| text(&meta, "orgName")).or_else(|| text(&meta, "accountId")).unwrap_or("account").to_owned();
        let plan = text(&meta, "subscriptionPlan").or_else(|| text(&meta, "planType")).map(str::to_owned);
        let limits = report.get("limits").and_then(Value::as_array).map(|l| l.iter().map(limit_from).collect()).unwrap_or_default();
        let free_resets = report.get("resetCredits").and_then(|r| r.get("availableCount")).and_then(Value::as_u64).unwrap_or(0) as u32;
        accounts.push(Account { provider, who, plan, limits, free_resets });
    }
    let list = |key: &str| root.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let identity = |v: &Value| -> (String, String) {
        (text(v, "provider").unwrap_or("unknown").to_owned(), text(v, "email").or_else(|| text(v, "orgName")).or_else(|| text(v, "accountId")).unwrap_or("account").to_owned())
    };
    let mut problems: Vec<Problem> = Vec::new();
    for v in list("disabledCredentials") {
        let (provider, who) = identity(&v);
        problems.push(Problem { provider, who, text: short_cause(text(&v, "cause").unwrap_or("disabled")) });
    }
    for v in list("orgPolicyRejectedAccounts") {
        let (provider, who) = identity(&v);
        let until = v.get("blockedUntilMs").and_then(Value::as_i64).filter(|t| *t > now_ms).map(|t| format!(", retrying in {}", until(t, now_ms)));
        problems.push(Problem { provider, who, text: format!("rejected by its organisation's policy{}", until.unwrap_or_default()) });
    }
    for v in list("accountsWithoutUsage") {
        let (provider, who) = identity(&v);
        let known = problems.iter().any(|p| p.provider == provider && p.who == who) || accounts.iter().any(|a| a.provider == provider && a.who == who);
        if !known {
            problems.push(Problem { provider, who, text: "no usage data yet; it appears after this account makes a request".into() });
        }
    }
    Ok(Snapshot { accounts, problems })
}

/// `1h 20m`, `3d 4h`, `45s`: how long from `now_ms` until `at_ms`.
pub fn until(at_ms: i64, now_ms: i64) -> String {
    let secs = ((at_ms - now_ms) / 1000).max(0);
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m", secs / 60),
        3600..=86399 => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
        _ => format!("{}d {}h", secs / 86400, secs % 86400 / 3600),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn run_omp(args: &[&str]) -> Result<String, String> {
    let out = Command::new("omp").args(args).stdin(Stdio::null()).output().map_err(|e| format!("could not run omp: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("omp usage failed: {}", err.lines().next().unwrap_or("unknown error")))
    }
}

/// Reads omp's report. omp refetches from a provider itself once its cache is stale. Helm never runs
/// `omp usage invalidate`: Anthropic's numbers come from the headers of real requests (its usage
/// endpoint rejects some accounts), so wiping the cache leaves them with no data until the next request.
fn fetch() -> Result<Snapshot, String> {
    parse(&run_omp(&["usage", "--json"])?, now_ms())
}

pub struct UsageView {
    snapshot: Option<Result<Snapshot, String>>,
    loading: bool,
    fetched_at_ms: i64,
}

impl UsageView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = Self { snapshot: None, loading: false, fetched_at_ms: 0 };
        this.load(window, cx);
        this
    }

    fn load(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                this.loading = true;
                cx.notify();
            });
            let result = cx.background_executor().spawn(async move { fetch() }).await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.fetched_at_ms = now_ms();
                this.snapshot = Some(result);
                cx.notify();
            });
        })
        .detach();
    }
}

fn bar_colour(limit: &Limit, p: Palette) -> Hsla {
    if limit.exhausted || limit.used >= 0.9 {
        p.danger
    } else if limit.used >= 0.7 {
        hex(0xf59e0b, 1.0)
    } else {
        p.accent
    }
}

fn limit_row(limit: &Limit, now: i64, p: Palette) -> Div {
    let colour = bar_colour(limit, p);
    let percent = format!("{:.0}% used", limit.used * 100.0);
    let detail = [limit.amount.clone(), limit.resets_at_ms.map(|t| format!("resets in {}", until(t, now)))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    v_flex()
        .w_full()
        .gap_1()
        .child(
            h_flex()
                .justify_between()
                .child(div().text_sm().text_color(p.text).child(limit.label.clone()))
                .child(div().text_sm().text_color(if limit.exhausted { p.danger } else { p.muted }).child(if limit.exhausted { format!("{percent} · limit reached") } else { percent })),
        )
        .child(div().w_full().h(px(6.)).rounded_full().bg(p.border).child(div().h_full().w(relative(limit.used.clamp(0.0, 1.0))).rounded_full().bg(colour)))
        .when(!detail.is_empty(), |d| d.child(div().text_xs().text_color(p.muted).child(detail)))
}

impl Render for UsageView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.global::<Palette>();
        let now = now_ms();
        let refresh = h_flex().w_full().mt_2().gap_3().items_center().justify_between().child(
            div().text_xs().text_color(p.muted).child(if self.loading {
                "Fetching…".to_owned()
            } else if self.fetched_at_ms > 0 {
                if now - self.fetched_at_ms < 60_000 { "Updated just now".to_owned() } else { format!("Updated {} ago", until(now, self.fetched_at_ms)) }
            } else {
                String::new()
            }),
        ).child(
            Button::new("usage-refresh")
                .small()
                .outline()
                .disabled(self.loading)
                .label("Refresh")
                .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
        );
        let body = match &self.snapshot {
            None => v_flex().child(div().mt_4().text_sm().text_color(p.muted).child("Loading…")),
            Some(Err(error)) => v_flex().child(div().mt_4().text_sm().text_color(p.danger).child(error.clone())),
            Some(Ok(snapshot)) => {
                let mut providers: Vec<&str> = Vec::new();
                for id in snapshot.accounts.iter().map(|a| a.provider.as_str()).chain(snapshot.problems.iter().map(|x| x.provider.as_str())) {
                    if !providers.contains(&id) {
                        providers.push(id);
                    }
                }
                let mut column = v_flex();
                if providers.is_empty() {
                    column = column.child(div().mt_4().text_sm().text_color(p.muted).child("omp reports no usage limits. Sign in to a provider in Connections."));
                }
                for id in providers {
                    let accounts: Vec<&Account> = snapshot.accounts.iter().filter(|a| a.provider == id).collect();
                    let problems: Vec<&Problem> = snapshot.problems.iter().filter(|x| x.provider == id).collect();
                    column = column.child(heading(&provider_name(id), None, p)).child(
                        v_flex()
                            .gap_2()
                            .children(accounts.into_iter().map(|account| {
                                card(p)
                                    .gap_3()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(div().flex_1().min_w_0().truncate().text_sm().text_color(p.text).child(account.who.clone()))
                                            .when_some(account.plan.clone(), |d, plan| d.child(div().text_xs().text_color(p.muted).child(plan))),
                                    )
                                    .children(account.limits.iter().map(|l| limit_row(l, now, p)))
                                    .when(account.limits.is_empty(), |d| d.child(div().text_xs().text_color(p.muted).child("No limits reported")))
                                    .when(account.free_resets > 0, |d| {
                                        d.child(div().text_xs().text_color(p.ok).child(format!("{} saved limit reset{} available (`omp usage reset`)", account.free_resets, if account.free_resets == 1 { "" } else { "s" })))
                                    })
                            }))
                            .children(problems.into_iter().map(|problem| {
                                card(p).child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(div().size(px(7.)).rounded_full().bg(p.danger))
                                        .child(div().flex_1().min_w_0().text_xs().text_color(p.muted).child(format!("{}: {}", problem.who, problem.text))),
                                )
                            })),
                    );
                }
                column
            }
        };
        v_flex().id("usage").size_full().overflow_y_scroll().px_5().pb_8().child(refresh).child(body)
    }
}

#[cfg(test)]
mod tests {
    use crate::usage::{Limit, parse, provider_name, until};

    const NOW: i64 = 1_796_961_314_519;

    const REPORT: &str = r#"{
      "generatedAt": 1796961314519,
      "reports": [
        {"provider":"openai-codex","limits":[{"id":"c","label":"30 days","window":{"id":"30d","label":"30 days","resetsAt":1799298606000},
          "amount":{"used":1,"limit":100,"usedFraction":0.01,"unit":"percent"},"status":"ok"}],
         "resetCredits":{"availableCount":0},"metadata":{"planType":"free","email":"a@x.com"}},
        {"provider":"anthropic","limits":[
          {"id":"5h","label":"Claude 5 Hour","window":{"resetsAt":1796968200000},"amount":{"used":100,"limit":100,"usedFraction":1.0,"unit":"percent"},"status":"exhausted"},
          {"id":"req","label":"Requests","amount":{"used":12,"limit":50,"unit":"requests"},"status":"ok"}],
         "resetCredits":{"availableCount":2},"metadata":{"subscriptionPlan":"Pro","email":"b@x.com"}}
      ],
      "disabledCredentials":[{"provider":"anthropic","email":"c@x.com","cause":"oauth refresh failed: invalid_grant Refresh token expired"}],
      "orgPolicyRejectedAccounts":[{"provider":"anthropic","email":"d@x.com","blockedUntilMs":1796968200000}],
      "accountsWithoutUsage":[{"provider":"anthropic","email":"d@x.com"},{"provider":"google","email":"e@x.com"},{"provider":"anthropic","email":"b@x.com"}]
    }"#;

    #[test]
    fn reads_accounts_limits_plans_and_saved_resets() {
        let snapshot = parse(REPORT, NOW).unwrap();
        assert_eq!(snapshot.accounts.len(), 2);
        let codex = &snapshot.accounts[0];
        assert_eq!((codex.provider.as_str(), codex.who.as_str(), codex.plan.as_deref()), ("openai-codex", "a@x.com", Some("free")));
        assert_eq!(codex.limits[0].resets_at_ms, Some(1_799_298_606_000));
        let claude = &snapshot.accounts[1];
        assert_eq!((claude.plan.as_deref(), claude.free_resets), (Some("Pro"), 2));
        assert!(claude.limits[0].exhausted && (claude.limits[0].used - 1.0).abs() < 1e-6);
        assert_eq!(claude.limits[1], Limit { label: "Requests".into(), used: 0.24, amount: Some("12 of 50 requests".into()), resets_at_ms: None, exhausted: false });
    }

    #[test]
    fn problems_explain_each_account_that_cannot_be_measured_once() {
        let problems = parse(REPORT, NOW).unwrap().problems;
        let lines: Vec<String> = problems.iter().map(|p| format!("{}|{}|{}", p.provider, p.who, p.text)).collect();
        assert_eq!(
            lines,
            [
                "anthropic|c@x.com|login expired, sign in again in Connections",
                "anthropic|d@x.com|rejected by its organisation's policy, retrying in 1h 54m",
                "google|e@x.com|no usage data yet; it appears after this account makes a request",
            ],
            "b@x.com has a report and d@x.com is already listed as rejected, so neither is repeated"
        );
    }

    #[test]
    fn rejects_garbage_with_a_readable_error() {
        assert!(parse("not json", NOW).unwrap_err().contains("unreadable"));
        assert!(parse("{}", NOW).unwrap_err().contains("reports"));
    }

    #[test]
    fn durations_and_provider_names_read_naturally() {
        assert_eq!([until(NOW + 45_000, NOW), until(NOW + 20 * 60_000, NOW), until(NOW + 4_800_000, NOW), until(NOW + 190_000_000, NOW), until(NOW - 5, NOW)], ["45s", "20m", "1h 20m", "2d 4h", "0s"]);
        assert_eq!((provider_name("anthropic").as_str(), provider_name("some-new_provider").as_str()), ("Anthropic", "Some New Provider"));
    }
}
