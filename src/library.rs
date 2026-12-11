//! The Connections sheet: sign in and out of providers, MCP servers and skills.
//!
//! Provider accounts come from omp over RPC. MCP servers are read from omp's own config files (never
//! their headers or environment, which hold secrets) and switched with omp's `/mcp` command, so omp
//! does the file edits. Skills are the slash commands omp reports.

use std::{path::Path, sync::Arc};

extern crate gpui_kit as gpui;
use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    switch::Switch,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use omp_rpc::{Client, GetLoginProvidersCommand, GetLogoutAccountsCommand, LoginProvider, LogoutAccount, LogoutAccountType, LogoutCommand};

use crate::{chat::ChatView, theme::Palette, workspace::Workspace};

pub fn open(workspace: Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let Some(chat) = workspace.read(cx).active_chat() else { return };
    let view = cx.new(|cx| LibraryView::new(chat, window, cx));
    window.open_sheet(cx, move |sheet, _, _| sheet.title("Connections").size(px(520.)).resizable(false).child(view.clone()));
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub kind: String,
    /// Command line or URL, without arguments' values that could hold secrets: only the program or host.
    pub target: String,
    pub enabled: bool,
}

/// Servers named in an omp `mcp.json`: name, transport, where it runs and whether it is enabled.
/// Headers, environment and arguments are not read.
pub fn parse_mcp(json: &str) -> Vec<McpServer> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    let Some(servers) = value.get("mcpServers").and_then(|v| v.as_object()) else { return Vec::new() };
    servers
        .iter()
        .map(|(name, entry)| {
            let text = |key: &str| entry.get(key).and_then(|v| v.as_str());
            let kind = text("type").unwrap_or(if entry.get("url").is_some() { "http" } else { "stdio" }).to_owned();
            let target = match text("url") {
                Some(url) => url.split("://").nth(1).unwrap_or(url).split(['/', '?']).next().unwrap_or(url).to_owned(),
                None => text("command").map(|c| Path::new(c).file_name().map_or(c.to_owned(), |f| f.to_string_lossy().into_owned())).unwrap_or_default(),
            };
            McpServer { name: name.clone(), kind, target, enabled: entry.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true) }
        })
        .collect()
}

fn load_mcp(cwd: &Path) -> Vec<McpServer> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let files = [home.join(".omp/agent/mcp.json"), cwd.join(".omp/mcp.json"), cwd.join(".mcp.json"), cwd.join("mcp.json")];
    let mut servers: Vec<McpServer> = Vec::new();
    for file in files {
        for server in std::fs::read_to_string(file).map(|t| parse_mcp(&t)).unwrap_or_default() {
            match servers.iter_mut().find(|s| s.name == server.name) {
                Some(existing) => *existing = server,
                None => servers.push(server),
            }
        }
    }
    servers
}

struct Accounts {
    providers: Vec<LoginProvider>,
    accounts: Vec<LogoutAccount>,
}

pub struct LibraryView {
    chat: Entity<ChatView>,
    accounts: Option<Result<Accounts, String>>,
    mcp: Vec<McpServer>,
    skills: Vec<(String, String)>,
    /// Providers you are not signed in to stay folded away until asked for.
    show_all: bool,
    show_skills: bool,
}

impl LibraryView {
    fn new(chat: Entity<ChatView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (cwd, skills) = chat.read_with(cx, |c, _| (c.cwd().to_owned(), c.skills()));
        chat.update(cx, |c, cx| c.ensure_started(cx));
        let this = Self { chat, accounts: None, mcp: load_mcp(&cwd), skills, show_all: false, show_skills: false };
        this.reload(window, cx);
        this
    }

    /// Waits for the chat's omp process, then lists providers and their stored accounts.
    fn reload(&self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.chat.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut client: Option<Arc<Client>> = None;
            for _ in 0..40 {
                client = chat.read_with(cx, |c, _| c.client());
                if client.is_some() {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
            }
            let result = match client {
                None => Err("omp did not start".to_owned()),
                Some(client) => cx
                    .background_executor()
                    .spawn(async move {
                        let providers = client.call(&GetLoginProvidersCommand {}).map_err(|e| e.to_string())?;
                        let mut accounts = Vec::new();
                        for p in providers.iter().filter(|p| p.authenticated) {
                            accounts.extend(client.call(&GetLogoutAccountsCommand { provider_id: p.id.clone() }).map_err(|e| e.to_string())?);
                        }
                        Ok(Accounts { providers, accounts })
                    })
                    .await,
            };
            let _ = this.update(cx, |this, cx| {
                this.accounts = Some(result);
                // Skills arrive from omp a moment after it starts.
                this.skills = this.chat.read(cx).skills();
                cx.notify();
            });
        })
        .detach();
    }

    fn sign_in(&mut self, provider: &LoginProvider, window: &mut Window, cx: &mut Context<Self>) {
        let (id, name) = (provider.id.clone(), provider.name.clone());
        self.chat.update(cx, |c, cx| c.login(id, name, cx));
        window.close_sheet(cx);
    }

    fn sign_out(&mut self, account: &LogoutAccount, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.chat.read(cx).client() else { return };
        let command = LogoutCommand { provider_id: account.provider.clone(), credential_id: account.credential_id };
        cx.spawn_in(window, async move |this, cx| {
            let _ = cx.background_executor().spawn(async move { client.call(&command) }).await;
            let _ = this.update_in(cx, |this, window, cx| this.reload(window, cx));
        })
        .detach();
    }

    fn mcp_toggle(&mut self, server: &McpServer, window: &mut Window, cx: &mut Context<Self>) {
        let verb = if server.enabled { "disable" } else { "enable" };
        let command = format!("/mcp {verb} {}", server.name);
        self.chat.update(cx, |c, cx| c.send_text(command, omp_rpc::StreamingBehavior::FollowUp, cx));
        // `/mcp` rewrites the file; show its new state.
        let cwd = self.chat.read(cx).cwd().to_owned();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
            let servers = cx.background_executor().spawn(async move { load_mcp(&cwd) }).await;
            let _ = this.update(cx, |this, cx| {
                this.mcp = servers;
                cx.notify();
            });
        })
        .detach();
    }

    fn use_skill(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = format!("/{name} ");
        self.chat.update(cx, |c, cx| c.set_draft(text, window, cx));
        window.close_sheet(cx);
    }
}

pub(crate) fn heading(text: &str, count: Option<usize>, p: Palette) -> Div {
    let label = match count {
        Some(n) => format!("{}  {n}", text.to_uppercase()),
        None => text.to_uppercase(),
    };
    div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.muted).mt_6().mb_2().child(label)
}

pub(crate) fn card(p: Palette) -> Div {
    v_flex().w_full().gap_1().px_3().py_2().rounded_lg().border_1().border_color(p.border).bg(p.surface)
}

/// The address part of an account label: "me@x.com (me@x.com's Organization)" shows as "me@x.com".
fn short_label(label: &str) -> &str {
    label.split(" (").next().unwrap_or(label).trim()
}

/// Accounts of one provider with identical labels folded into one row and a count.
fn fold_accounts<'a>(accounts: &[&'a LogoutAccount]) -> Vec<(&'a LogoutAccount, usize)> {
    let mut rows: Vec<(&LogoutAccount, usize)> = Vec::new();
    for account in accounts {
        match rows.iter_mut().find(|(a, _)| short_label(&a.label) == short_label(&account.label) && a.r#type == account.r#type) {
            Some((_, n)) => *n += 1,
            None => rows.push((account, 1)),
        }
    }
    rows
}

impl Render for LibraryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.global::<Palette>();
        let signed_in = self.accounts.as_ref().and_then(|a| a.as_ref().ok()).map(|a| a.providers.iter().filter(|p| p.authenticated).count());
        let accounts = match &self.accounts {
            None => v_flex().child(div().text_sm().text_color(p.muted).child("Loading…")),
            Some(Err(error)) => v_flex().child(div().text_sm().text_color(p.danger).child(error.clone())),
            Some(Ok(a)) => v_flex()
                .gap_2()
                .children(a.providers.iter().enumerate().filter(|(_, p)| p.authenticated).map(|(i, provider)| {
                    let mine: Vec<&LogoutAccount> = a.accounts.iter().filter(|x| x.provider == provider.id).collect();
                    card(p)
                        .child(h_flex().gap_2().items_center().child(div().size(px(7.)).rounded_full().bg(p.ok)).child(div().flex_1().min_w_0().truncate().text_sm().text_color(p.text).child(provider.name.clone())))
                        .children(fold_accounts(&mine).into_iter().enumerate().map(|(j, (account, count))| {
                            let target = account.clone();
                            let kind = match account.r#type {
                                LogoutAccountType::Oauth => "OAuth",
                                LogoutAccountType::ApiKey => "API key",
                            };
                            h_flex()
                                .gap_2()
                                .pl_4()
                                .items_center()
                                .child(div().flex_1().min_w_0().truncate().text_xs().text_color(p.muted).child(short_label(&account.label).to_owned()))
                                .when(count > 1, |d| d.child(div().text_xs().text_color(p.muted).child(format!("×{count}"))))
                                .child(div().text_xs().text_color(p.muted).child(kind))
                                .child(
                                    Button::new(SharedString::from(format!("logout-{i}-{j}")))
                                        .ghost()
                                        .xsmall()
                                        .label("Sign out")
                                        .on_click(cx.listener(move |this, _, window, cx| this.sign_out(&target, window, cx))),
                                )
                        }))
                }))
                .when(self.show_all, |d| {
                    d.children(a.providers.iter().enumerate().filter(|(_, p)| !p.authenticated).map(|(i, provider)| {
                        let first = provider.clone();
                        h_flex()
                            .w_full()
                            .gap_2()
                            .px_3()
                            .items_center()
                            .child(div().flex_1().min_w_0().truncate().text_sm().text_color(p.muted).child(provider.name.clone()))
                            .child(if provider.available {
                                Button::new(SharedString::from(format!("login-{i}")))
                                    .ghost()
                                    .xsmall()
                                    .label("Sign in")
                                    .on_click(cx.listener(move |this, _, window, cx| this.sign_in(&first, window, cx)))
                                    .into_any_element()
                            } else {
                                div().text_xs().text_color(p.muted).child("unavailable").into_any_element()
                            })
                    }))
                }),
        };
        let mcp = v_flex().gap_2().children(self.mcp.iter().enumerate().map(|(i, server)| {
            let target = server.clone();
            card(p).child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_sm().text_color(if server.enabled { p.text } else { p.muted }).child(server.name.clone()))
                            .child(div().truncate().text_xs().text_color(p.muted).child(format!("{} · {}", server.kind, server.target))),
                    )
                    .child(Switch::new(SharedString::from(format!("mcp-{i}"))).checked(server.enabled).on_click(cx.listener(move |this, _, window, cx| this.mcp_toggle(&target, window, cx)))),
            )
        }));
        let skill_count = self.skills.len();
        let skills = v_flex().gap_1().children(self.skills.iter().enumerate().map(|(i, (name, description))| {
            let name = name.clone();
            h_flex()
                .gap_3()
                .px_1()
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().text_sm().text_color(p.text).child(format!("/{name}")))
                        .child(div().truncate().text_xs().text_color(p.muted).child(description.clone())),
                )
                .child(Button::new(SharedString::from(format!("skill-{i}"))).ghost().xsmall().label("Use").on_click(cx.listener(move |this, _, window, cx| this.use_skill(&name, window, cx))))
        }));
        v_flex()
            .id("library")
            .size_full()
            .overflow_y_scroll()
            .px_5()
            .pb_8()
            .child(heading("Accounts", signed_in, p))
            .child(accounts)
            .when(self.accounts.as_ref().is_some_and(|a| a.is_ok()), |d| {
                d.child(
                    div().mt_2().child(
                        Button::new("show-all-providers")
                            .ghost()
                            .xsmall()
                            .label(if self.show_all { "Hide other providers" } else { "Sign in to another provider…" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_all = !this.show_all;
                                cx.notify();
                            })),
                    ),
                )
            })
            .child(heading("MCP servers", Some(self.mcp.len()), p))
            .child(if self.mcp.is_empty() { div().text_sm().text_color(p.muted).child("None configured.").into_any_element() } else { mcp.into_any_element() })
            .child(heading("Skills", Some(skill_count), p))
            .child(if skill_count == 0 {
                div().text_sm().text_color(p.muted).child("None reported yet.").into_any_element()
            } else if self.show_skills {
                v_flex()
                    .gap_2()
                    .child(Button::new("hide-skills").ghost().xsmall().label("Hide skills").on_click(cx.listener(|this, _, _, cx| {
                        this.show_skills = false;
                        cx.notify();
                    })))
                    .child(skills)
                    .into_any_element()
            } else {
                Button::new("show-skills")
                    .ghost()
                    .xsmall()
                    .label(format!("Show {skill_count} skills"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_skills = true;
                        cx.notify();
                    }))
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{McpServer, parse_mcp, short_label};

    #[test]
    fn account_labels_show_just_the_address() {
        assert_eq!(short_label("me@x.com (me@x.com's Organization)"), "me@x.com");
        assert_eq!(short_label("plain"), "plain");
    }

    #[test]
    fn mcp_servers_list_without_their_secrets() {
        let json = r#"{"mcpServers":{
            "remote":{"type":"http","url":"https://example.com/mcp?k=1","headers":{"Authorization":"Bearer SECRET"},"enabled":false},
            "local":{"type":"stdio","command":"/usr/bin/tool","args":["--token","SECRET"],"env":{"K":"SECRET"}},
            "bare":{"url":"http://host:8080/x"}}}"#;
        let servers = parse_mcp(json);
        assert_eq!(
            servers,
            [
                McpServer { name: "remote".into(), kind: "http".into(), target: "example.com".into(), enabled: false },
                McpServer { name: "local".into(), kind: "stdio".into(), target: "tool".into(), enabled: true },
                McpServer { name: "bare".into(), kind: "http".into(), target: "host:8080".into(), enabled: true },
            ]
        );
        assert!(!format!("{servers:?}").contains("SECRET"));
    }
}
