//! Settings › MCP server (Android port): let an AI agent (any MCP client) drive the app over the
//! network, from Termux on the same device or from a computer on the same Wi-Fi. The page gives
//! each of the agents it knows its own setup ([`Agent::setups`]) and some prompts to start from.
//!
//! The page only shows and edits [`McpServerPage`]; the host that offers it (the Android app)
//! runs the server, reads the settings each frame and writes back what the server is doing.
//! Hosts that don't set `SolveApp::mcp_server` show no such page.

use web_time::Instant;

use serde::{Deserialize, Serialize};

use super::*;
use solidcraft_ui_text::tr;

/// The port the server listens on unless the user picks another.
pub const DEFAULT_PORT: u16 = 27880;
/// The name the server goes by in the client's configuration.
pub const SERVER_NAME: &str = "solidcraft";

/// What the user chose; the host keeps it across launches.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpServerSettings {
    /// The server is running.
    pub enabled: bool,
    pub port: u16,
    /// Listen on the network (Wi-Fi), not just for apps on this device.
    pub network: bool,
    /// Turn it on when the app starts, as it was left.
    pub at_start: bool,
    /// What a client must send as `Authorization: Bearer <token>`.
    pub token: String,
    /// The agent the page shows the setup for.
    pub agent: Agent,
    /// List every tool to the agent, not only the core ones, which reach every command too.
    pub all_tools: bool,
}

/// The token stays out of whatever prints the settings (a log, a crash report).
impl std::fmt::Debug for McpServerSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let token = if self.token.is_empty() { "none" } else { "hidden" };
        f.debug_struct("McpServerSettings")
            .field("enabled", &self.enabled)
            .field("port", &self.port)
            .field("network", &self.network)
            .field("at_start", &self.at_start)
            .field("token", &token)
            .field("agent", &self.agent)
            .field("all_tools", &self.all_tools)
            .finish()
    }
}

impl Default for McpServerSettings {
    fn default() -> Self {
        McpServerSettings {
            enabled: false,
            port: DEFAULT_PORT,
            network: false,
            at_start: false,
            token: String::new(),
            agent: Agent::default(),
            all_tools: false,
        }
    }
}

/// What the server is doing; the host writes it every frame.
#[derive(Clone, Debug, Default)]
pub struct McpServerStatus {
    /// The port it listens on, once it does.
    pub listening: Option<u16>,
    /// Why it isn't (the port is taken, …).
    pub error: Option<String>,
    /// This device's address on the network, when it has one.
    pub lan: Option<String>,
    /// The folder the agent may read and write files in.
    pub folder: String,
    /// MCP sessions open (clients connected).
    pub sessions: usize,
    pub requests: u64,
    pub last_request: Option<Instant>,
    /// Requests refused for a missing or wrong token.
    pub refused: u64,
}

/// The page's state: the settings, the server's status and what the page asks the host for.
#[derive(Debug, Default)]
pub struct McpServerPage {
    pub settings: McpServerSettings,
    pub status: McpServerStatus,
    /// A new token was asked for (Advanced); the host makes one and clears this.
    pub new_token: bool,
    port_text: String,
    show_token: bool,
    copied: Option<(&'static str, Instant)>,
    /// The sample prompt shown.
    prompt: usize,
}

impl McpServerPage {
    pub fn new(settings: McpServerSettings) -> Self {
        McpServerPage { port_text: settings.port.to_string(), settings, ..Default::default() }
    }
}

/// The address a client uses: this device's own for an app on it (Termux), else its network one.
pub fn url(host: &str, port: u16) -> String {
    format!("http://{host}:{port}/mcp")
}

/// The agents the page has a setup for. Each names the fields of an HTTP server in its own way
/// (its own documentation, read December 2026); [`Agent::Other`] is for any other client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    #[default]
    ClaudeCode,
    Codex,
    GeminiCli,
    Cursor,
    VsCode,
    OpenCode,
    Windsurf,
    Zed,
    /// Also an agent only a later release knows, so its settings still load.
    #[serde(other)]
    Other,
}

/// One way to set an agent up: text to copy, and where it goes.
pub struct Setup {
    /// Names its Copy button (`prefs:mcp:copy:<key>`).
    pub key: &'static str,
    pub goes: Goes,
    pub text: String,
}

/// Where a [`Setup`]'s text goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goes {
    /// A command for any terminal that adds the server for good.
    Add,
    /// A command for a POSIX shell, for one session.
    Once,
    /// The agent's settings file.
    File(&'static str),
    /// The header any client sends.
    Header,
}

impl Agent {
    pub const ALL: [Agent; 9] =
        [Agent::ClaudeCode, Agent::Codex, Agent::GeminiCli, Agent::Cursor, Agent::VsCode, Agent::OpenCode, Agent::Windsurf, Agent::Zed, Agent::Other];

    fn name(self) -> &'static str {
        match self {
            Agent::ClaudeCode => "Claude Code",
            Agent::Codex => "Codex",
            Agent::GeminiCli => "Gemini CLI",
            Agent::Cursor => "Cursor",
            Agent::VsCode => "VS Code",
            Agent::OpenCode => "OpenCode",
            Agent::Windsurf => "Windsurf",
            Agent::Zed => "Zed",
            Agent::Other => tr("mcp.agent_other"),
        }
    }

    /// What to copy to connect this agent to the server at `url`.
    pub fn setups(self, url: &str, token: &str) -> Vec<Setup> {
        let file = |name, text| Setup { key: "file", goes: Goes::File(name), text };
        let add = |text| Setup { key: "command", goes: Goes::Add, text };
        let bearer = format!("Bearer {token}");
        let headers = |indent: &str| format!("{{\n{indent}  \"Authorization\": {}\n{indent}}}", json(&bearer));
        // One server of a JSON settings file, with the fields in the order a person reads them
        // (serde_json would sort them).
        let server = |outer: &str, fields: &[(&str, String)]| {
            let fields: Vec<String> = fields.iter().map(|(k, v)| format!("      \"{k}\": {v}")).collect();
            format!("{{\n  \"{outer}\": {{\n    \"{SERVER_NAME}\": {{\n{}\n    }}\n  }}\n}}", fields.join(",\n"))
        };
        let headers = headers("      ");
        match self {
            Agent::ClaudeCode => vec![
                add(format!("claude mcp add --transport http {SERVER_NAME} {url} --header \"Authorization: {bearer}\"")),
                Setup {
                    key: "session",
                    goes: Goes::Once,
                    text: format!(
                        "claude --mcp-config '{{\"mcpServers\":{{\"{SERVER_NAME}\":{{\"type\":\"http\",\"url\":{},\"headers\":{{\"Authorization\":{}}}}}}}}}'",
                        json(url),
                        json(&bearer)
                    ),
                },
                file(".mcp.json", server("mcpServers", &[("type", json("http")), ("url", json(url)), ("headers", headers)])),
            ],
            // A call may take longer than Codex's own limit of a minute: the server answers
            // "still running" only after a few.
            Agent::Codex => vec![file(
                "~/.codex/config.toml",
                format!(
                    "[mcp_servers.{SERVER_NAME}]\nurl = {}\nhttp_headers = {{ \"Authorization\" = {} }}\ntool_timeout_sec = 600",
                    json(url),
                    json(&bearer)
                ),
            )],
            Agent::GeminiCli => vec![
                add(format!("gemini mcp add --transport http --header \"Authorization: {bearer}\" {SERVER_NAME} {url}")),
                file("~/.gemini/settings.json", server("mcpServers", &[("httpUrl", json(url)), ("headers", headers)])),
            ],
            Agent::Cursor => vec![file("~/.cursor/mcp.json", server("mcpServers", &[("url", json(url)), ("headers", headers)]))],
            Agent::VsCode => {
                vec![file(".vscode/mcp.json", server("servers", &[("type", json("http")), ("url", json(url)), ("headers", headers)]))]
            }
            Agent::OpenCode => vec![file(
                "opencode.json",
                server(
                    "mcp",
                    &[("type", json("remote")), ("url", json(url)), ("enabled", "true".into()), ("oauth", "false".into()), ("headers", headers)],
                ),
            )],
            Agent::Windsurf => vec![file("mcp_config.json", server("mcpServers", &[("serverUrl", json(url)), ("headers", headers)]))],
            Agent::Zed => vec![file("settings.json", server("context_servers", &[("url", json(url)), ("headers", headers)]))],
            Agent::Other => vec![Setup { key: "header", goes: Goes::Header, text: format!("Authorization: {bearer}") }],
        }
    }
}

/// `s` as a JSON string, which is a TOML one too.
fn json(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

/// The sample prompts: the label's id, and what it asks for. The text goes to the agent, so it is
/// in English in every language, as the server's own instructions are; what is in brackets is for
/// the person to fill in.
const PROMPTS: &[(&str, &str)] = &[
    (
        "mcp.prompt_build",
        "Build a new part in SolidCraft: [what it is, its sizes in mm, holes and what goes in them, the material and how it will be made].\n\n\
         First work out the numbers and tell me the checks the part has to pass, each with the value you expect. Name every feature, and make \
         the sizes I may want to change parameters. Build it, run the checks, and fix what fails until they all pass.",
    ),
    (
        "mcp.prompt_edit",
        "Change the design that is open in SolidCraft: [what to change, and what has to stay as it is].\n\n\
         Look at the design with `inspect_design` before you change anything. Edit the features that are there instead of building over them, \
         and start no new design. When you are done, compare the size and volume before and after, and list the features you changed.",
    ),
    (
        "mcp.prompt_check",
        "Check the design that is open in SolidCraft, without changing it: [the thinnest wall allowed in mm, and the clearance the moving parts need].\n\n\
         Run `inspect.interference` for parts that overlap, `inspect.thickness` for thin walls and `inspect.holes` for the holes. Look for \
         features with errors or warnings as well. Give me a table of what you found, with the place and the value of each, worst first.",
    ),
    (
        "mcp.prompt_print",
        "Get the design that is open in SolidCraft ready for 3D printing: [the printer's build size, the nozzle and the material].\n\n\
         Check that every body is solid, that its walls are thick enough for the nozzle and that it fits the printer. Choose the face each \
         body prints on with `body.print_faces`, then export a 3MF file with `file.export` and `lay_on_print_faces`. Tell me the file's name \
         and anything that needs supports.",
    ),
];

/// The rules every sample prompt ends with: how to work with this server.
fn prompt(text: &str, folder: &str) -> String {
    let folder = if folder.is_empty() { "the agent's folder".to_string() } else { format!("`{folder}`") };
    format!(
        "{text}\n\nHow to work:\n\
         - Call `skill_reference` with {{\"skill\": \"solidcraft-modeling\"}} first and follow it.\n\
         - Find a command and its parameters with `find_commands`. Do anything with more than a few steps in one `run_script` program.\n\
         - Check with numbers (`measure`, `body_topology`, the `inspect` commands), not only with a screenshot.\n\
         - If a call answers \"still running\", call `pending` until it is done. Do not send the call again.\n\
         - Save and export only in {folder}. Do not close the design or undo my own steps."
    )
}

/// A port typed into the field, when it is one a server may listen on.
fn parse_port(text: &str) -> Option<u16> {
    text.trim().parse::<u16>().ok().filter(|p| *p >= 1024)
}

/// Seconds since `t`, as the status line says it.
fn ago(t: Instant) -> String {
    let s = t.elapsed().as_secs();
    if s < 60 { format!("{s} s") } else { format!("{} min", s / 60) }
}

/// The page in Settings.
pub(super) fn show(app: &mut SolveApp, ui: &mut egui::Ui) {
    let Some(mut page) = app.mcp_server.take() else { return };
    draw(&mut page, ui);
    app.mcp_server = Some(page);
}

/// A copyable block of text: the text, wrapped and selectable, with a Copy button under it.
fn copy_block(ui: &mut egui::Ui, page: &mut McpServerPage, key: &'static str, text: &str) {
    let t = Tokens::get();
    egui::Frame::NONE
        .fill(t.control_fill)
        .stroke(t.control_border_stroke(t.control_border))
        .corner_radius(t.control_radius)
        .inner_margin(egui::Margin::symmetric(t.form_inset as i8, t.space_6 as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(egui::Label::new(egui::RichText::new(text).font(egui::FontId::monospace(t.font_body)).color(t.form_ink)).wrap().selectable(true));
        });
    let copied = page.copied.is_some_and(|(k, at)| k == key && at.elapsed().as_secs() < 3);
    let label = if copied { tr("mcp.copied") } else { tr("mcp.copy") };
    let response = ui_kit::button(ui, label, ui_kit::Button::Normal);
    crate::scenario::publish_handle(&format!("prefs:mcp:copy:{key}"), response.rect.center());
    if response.clicked() {
        ui.ctx().copy_text(text.to_string());
        page.copied = Some((key, Instant::now()));
    }
    if copied {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
}

fn draw(page: &mut McpServerPage, ui: &mut egui::Ui) {
    let t = Tokens::get();
    let labels = t.space_24 * 6.0 + t.space_6;
    ui_kit::settings_heading(ui, tr("prefs.mcp_server"), tr("mcp.intro"));

    ui_kit::settings_section(ui, "mcp_server", tr("mcp.server"), |ui| {
        let response = ui_kit::checkbox(ui, tr("mcp.enable"), &mut page.settings.enabled);
        crate::scenario::publish_handle("prefs:mcp:enable", response.rect.center());
        if !page.settings.enabled {
            ui_kit::text(ui, tr("mcp.off_note"), ui_kit::Text::Hint("mcp_off"));
            return;
        }
        ui_kit::settings_block(ui, tr("mcp.connect_from"), labels, |ui| {
            let mut from = usize::from(page.settings.network);
            if ui_kit::segmented(ui, &mut from, &[tr("mcp.this_device"), tr("mcp.other_computer")], Default::default()) {
                page.settings.network = from == 1;
            }
        });
        ui_kit::settings_block(ui, tr("mcp.agent"), labels, |ui| {
            let names = Agent::ALL.map(Agent::name);
            let mut chosen = Agent::ALL.iter().position(|a| *a == page.settings.agent).unwrap_or(0);
            ui_kit::dropdown(ui, "mcp_agent", &mut chosen, &names);
            page.settings.agent = Agent::ALL.get(chosen).copied().unwrap_or_default();
        });
        let host = if page.settings.network { page.status.lan.clone() } else { Some("127.0.0.1".to_string()) };
        let port = page.status.listening.unwrap_or(page.settings.port);
        match (&page.status.error, page.status.listening, &host) {
            (Some(error), _, _) => {
                ui_kit::text(ui, error, ui_kit::Text::Error("mcp_error"));
            }
            (None, Some(_), Some(host)) => {
                let url = url(host, port);
                ui_kit::text(ui, tr("mcp.url"), ui_kit::Text::Heading("mcp_url"));
                copy_block(ui, page, "url", &url);
                let setups = page.settings.agent.setups(&url, &page.settings.token);
                for setup in &setups {
                    let heading = match setup.goes {
                        Goes::Add => tr("mcp.run_add").to_string(),
                        Goes::Once => tr("mcp.run_once").to_string(),
                        Goes::File(name) if setups.len() > 1 => solidcraft_ui_text::format("mcp.or_file", &[("file", name)]),
                        Goes::File(name) => solidcraft_ui_text::format("mcp.to_file", &[("file", name)]),
                        Goes::Header => tr("mcp.header").to_string(),
                    };
                    ui_kit::text(ui, &heading, ui_kit::Text::Heading(setup.key));
                    copy_block(ui, page, setup.key, &setup.text);
                }
                if setups.iter().any(|s| matches!(s.goes, Goes::File(_))) {
                    ui_kit::text(ui, tr("mcp.merge_note"), ui_kit::Text::Hint("mcp_merge_note"));
                }
                let note = if page.settings.network { tr("mcp.command_note_network") } else { tr("mcp.command_note_device") };
                ui_kit::text(ui, note, ui_kit::Text::Hint("mcp_command_note"));
            }
            (None, Some(_), None) => {
                ui_kit::text(ui, tr("mcp.no_network"), ui_kit::Text::Error("mcp_no_network"));
            }
            (None, None, _) => {
                ui_kit::text(ui, tr("mcp.starting"), ui_kit::Text::Hint("mcp_starting"));
            }
        }
        let status = if page.status.listening.is_none() {
            String::new()
        } else if page.status.sessions == 0 {
            tr("mcp.waiting").to_string()
        } else {
            let last = page.status.last_request.map(ago).unwrap_or_default();
            solidcraft_ui_text::format("mcp.connected", &[("n", &page.status.sessions.to_string()), ("ago", &last)])
        };
        if !status.is_empty() {
            ui_kit::text(ui, &status, ui_kit::Text::Note("mcp_status"));
            if page.status.last_request.is_some() {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        if page.status.refused > 0 {
            let refused = solidcraft_ui_text::format("mcp.refused", &[("n", &page.status.refused.to_string())]);
            ui_kit::text(ui, &refused, ui_kit::Text::Report("mcp_refused", true));
        }
    });

    if !page.settings.enabled {
        return;
    }
    ui_kit::settings_section(ui, "mcp_prompts", tr("mcp.prompts"), |ui| {
        ui_kit::text(ui, tr("mcp.prompts_note"), ui_kit::Text::Hint("mcp_prompts_note"));
        ui_kit::settings_block(ui, tr("mcp.prompt"), labels, |ui| {
            let names: Vec<&str> = PROMPTS.iter().map(|(label, _)| solidcraft_ui_text::tr_by_id(label)).collect();
            ui_kit::dropdown(ui, "mcp_prompt", &mut page.prompt, &names);
        });
        if let Some((_, text)) = PROMPTS.get(page.prompt) {
            let text = prompt(text, &page.status.folder);
            copy_block(ui, page, "prompt", &text);
        }
    });
    ui_kit::settings_section(ui, "mcp_advanced", tr("mcp.advanced"), |ui| {
        ui_kit::settings_block_hint(ui, tr("mcp.port"), tr("mcp.port_note"), labels, |ui| {
            ui.horizontal(|ui| {
                let (enter, _) =
                    ui_kit::settings_control_width(ui, t.space_24 * 4.0, |ui| ui_kit::text_field(ui, &mut page.port_text, &DEFAULT_PORT.to_string()));
                let valid = parse_port(&page.port_text);
                let changed = valid.is_some_and(|p| p != page.settings.port);
                let response = ui_kit::button(ui, tr("mcp.use_port"), ui_kit::Button::Enabled(changed));
                if changed && (enter || response.clicked()) {
                    page.settings.port = valid.unwrap_or(DEFAULT_PORT);
                }
            });
            if parse_port(&page.port_text).is_none() {
                ui_kit::text(ui, tr("mcp.port_invalid"), ui_kit::Text::Report("mcp_port_invalid", true));
            }
        });
        ui_kit::settings_block_hint(ui, tr("mcp.token"), tr("mcp.token_note"), labels, |ui| {
            ui.horizontal(|ui| {
                let shown = if page.show_token { page.settings.token.clone() } else { "•".repeat(12) };
                ui_kit::text(ui, &shown, ui_kit::Text::MonoCell);
            });
            ui.horizontal(|ui| {
                let label = if page.show_token { tr("mcp.hide") } else { tr("mcp.show") };
                if ui_kit::button(ui, label, ui_kit::Button::Normal).clicked() {
                    page.show_token = !page.show_token;
                }
                if ui_kit::button(ui, tr("mcp.new_token"), ui_kit::Button::Normal).clicked() {
                    page.new_token = true;
                }
            });
        });
        ui_kit::checkbox(ui, tr("mcp.at_start"), &mut page.settings.at_start);
        let response = ui_kit::checkbox(ui, tr("mcp.all_tools"), &mut page.settings.all_tools);
        crate::scenario::publish_handle("prefs:mcp:all_tools", response.rect.center());
        ui_kit::text(ui, tr("mcp.all_tools_note"), ui_kit::Text::Hint("mcp_all_tools_note"));
        if !page.status.folder.is_empty() {
            ui_kit::settings_block_hint(ui, tr("mcp.folder"), tr("mcp.folder_note"), labels, |ui| {
                ui_kit::text(ui, &page.status.folder, ui_kit::Text::MonoNote("mcp_folder"));
            });
        }
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const URL: &str = "http://192.168.1.20:27880/mcp";

    /// The JSON an agent's settings file gets.
    fn file(agent: Agent) -> (&'static str, serde_json::Value) {
        let setups = agent.setups(URL, "abc123");
        let setup = setups.iter().find(|s| s.key == "file").unwrap();
        let Goes::File(name) = setup.goes else { panic!("{agent:?}: not a file") };
        (name, serde_json::from_str(&setup.text).unwrap_or_else(|e| panic!("{agent:?}: {e}: {}", setup.text)))
    }

    #[test]
    fn the_claude_commands_are_one_line_each() {
        assert_eq!(url("192.168.1.20", 27880), URL);
        let setups = Agent::ClaudeCode.setups(URL, "abc123");
        assert_eq!(
            setups[0].text,
            "claude mcp add --transport http solidcraft http://192.168.1.20:27880/mcp --header \"Authorization: Bearer abc123\""
        );
        assert!(!setups[1].text.contains('\n'));
        let json = setups[1].text.strip_prefix("claude --mcp-config '").and_then(|c| c.strip_suffix('\'')).unwrap();
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(v, file(Agent::ClaudeCode).1, "the same server for a session and in the file");
    }

    #[test]
    fn each_agent_gets_the_fields_its_own_documentation_names() {
        let auth = serde_json::json!({"Authorization": "Bearer abc123"});
        for (agent, name, outer, server) in [
            (Agent::ClaudeCode, ".mcp.json", "mcpServers", serde_json::json!({"type": "http", "url": URL, "headers": auth})),
            (Agent::GeminiCli, "~/.gemini/settings.json", "mcpServers", serde_json::json!({"httpUrl": URL, "headers": auth})),
            (Agent::Cursor, "~/.cursor/mcp.json", "mcpServers", serde_json::json!({"url": URL, "headers": auth})),
            (Agent::VsCode, ".vscode/mcp.json", "servers", serde_json::json!({"type": "http", "url": URL, "headers": auth})),
            (
                Agent::OpenCode,
                "opencode.json",
                "mcp",
                serde_json::json!({"type": "remote", "url": URL, "enabled": true, "oauth": false, "headers": auth}),
            ),
            (Agent::Windsurf, "mcp_config.json", "mcpServers", serde_json::json!({"serverUrl": URL, "headers": auth})),
            (Agent::Zed, "settings.json", "context_servers", serde_json::json!({"url": URL, "headers": auth})),
        ] {
            assert_eq!(file(agent), (name, serde_json::json!({outer: {"solidcraft": server}})), "{agent:?}");
        }
        let codex = Agent::Codex.setups(URL, "abc123");
        assert_eq!(codex[0].goes, Goes::File("~/.codex/config.toml"));
        assert_eq!(
            codex[0].text,
            "[mcp_servers.solidcraft]\nurl = \"http://192.168.1.20:27880/mcp\"\n\
             http_headers = { \"Authorization\" = \"Bearer abc123\" }\ntool_timeout_sec = 600"
        );
        assert_eq!(
            Agent::GeminiCli.setups(URL, "abc123")[0].text,
            "gemini mcp add --transport http --header \"Authorization: Bearer abc123\" solidcraft http://192.168.1.20:27880/mcp"
        );
        assert_eq!(Agent::Other.setups(URL, "abc123")[0].text, "Authorization: Bearer abc123");
    }

    #[test]
    fn stored_settings_load_whatever_release_wrote_them() {
        // As an earlier release stored them: no agent, no choice of tools.
        let old = r#"{"enabled":true,"port":27881,"network":true,"at_start":true,"token":"abc"}"#;
        let s: McpServerSettings = serde_json::from_str(old).unwrap();
        assert_eq!((s.port, s.token.as_str(), s.agent, s.all_tools), (27881, "abc", Agent::ClaudeCode, false));
        for agent in Agent::ALL {
            let s = McpServerSettings { agent, ..s.clone() };
            assert_eq!(serde_json::from_str::<McpServerSettings>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
        }
        let later: McpServerSettings = serde_json::from_str(r#"{"token":"abc","agent":"an_agent_of_2030"}"#).unwrap();
        assert_eq!((later.token.as_str(), later.agent), ("abc", Agent::Other), "the token is kept");
    }

    #[test]
    fn printing_the_settings_hides_the_token() {
        let page = McpServerPage::new(McpServerSettings { token: "feedface".into(), ..Default::default() });
        let shown = format!("{page:?}");
        assert!(shown.contains("hidden") && !shown.contains("feedface"), "{shown}");
    }

    #[test]
    fn the_sample_prompts_name_no_agent_and_keep_to_the_folder() {
        for (label, text) in PROMPTS {
            assert_ne!(solidcraft_ui_text::tr_by_id(label), *label, "its label is in the catalogue");
            let text = prompt(text, "/agent/folder");
            for word in ["skill_reference", "run_script", "pending", "`/agent/folder`", "["] {
                assert!(text.contains(word), "{label}: no {word}");
            }
            for agent in Agent::ALL.iter().filter(|a| **a != Agent::Other) {
                assert!(!text.contains(agent.name()), "{label} names {agent:?}");
            }
        }
        assert!(prompt("x", "").contains("the agent's folder"));
    }

    #[test]
    fn only_unprivileged_ports_are_taken() {
        assert_eq!(parse_port(" 8080 "), Some(8080));
        assert_eq!(parse_port("80"), None);
        assert_eq!(parse_port("70000"), None);
        assert_eq!(parse_port("x"), None);
    }

    #[test]
    fn the_page_shows_the_url_and_each_agents_setup_once_listening() {
        let mut h = crate::scenario::Harness::new();
        let mut page = McpServerPage::new(McpServerSettings { enabled: true, token: "feedface".into(), ..Default::default() });
        page.status.listening = Some(DEFAULT_PORT);
        h.app.mcp_server = Some(Box::new(page));
        crate::prefs::open_at(&mut h.app, crate::prefs::PAGE_MCP);
        h.frames(4);
        assert!(crate::scenario::handle_at("prefs:mcp:enable").is_some());
        assert!(crate::scenario::handle_at("prefs:mcp:copy:url").is_some());
        for agent in Agent::ALL {
            h.app.mcp_server.as_mut().unwrap().settings.agent = agent;
            h.frames(2);
            assert_eq!(h.app.mcp_server.as_ref().unwrap().settings.agent, agent, "the list shows the agent chosen");
            for setup in agent.setups("http://127.0.0.1:27880/mcp", "feedface") {
                assert!(crate::scenario::handle_at(&format!("prefs:mcp:copy:{}", setup.key)).is_some(), "{agent:?}: {}", setup.key);
            }
        }
        assert!(crate::scenario::handle_at("prefs:mcp:copy:prompt").is_some());
        assert!(crate::scenario::handle_at("prefs:mcp:all_tools").is_some());
    }
}
