use anyhow::Result;
use hop_core::{Asset, ASSET_HEALTH_FAILED, ASSET_HEALTH_HEALTHY, ASSET_PROTOCOL_SSH};
use serde::Serialize;

use crate::tui::app::{asset_group_label, is_connectable_asset, ordered_assets};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HopSshCommand {
    Help,
    List(ListFormat),
    PlainMenu,
    Target {
        asset: String,
        remote_command: Option<Vec<u8>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFormat {
    Table,
    Plain,
    Json,
}

#[derive(Debug, Clone, Serialize)]
pub struct ListedAsset {
    pub name: String,
    pub group: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub address: String,
    pub hostname: String,
    pub port: i64,
    pub protocol: String,
    pub tags: Vec<String>,
    pub direct_connect: bool,
    pub proxy_jump: bool,
    pub tcp_forward: bool,
    pub health: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<i64>,
}

impl From<&Asset> for ListedAsset {
    fn from(asset: &Asset) -> Self {
        Self {
            name: asset.name.clone(),
            group: asset_group_label(asset),
            display_name: asset
                .display_name
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned),
            address: format!("{}:{}", asset.hostname, asset.port),
            hostname: asset.hostname.clone(),
            port: asset.port,
            protocol: asset.protocol.clone(),
            tags: asset.tags.clone(),
            direct_connect: is_connectable_asset(asset),
            proxy_jump: asset.protocol == ASSET_PROTOCOL_SSH,
            tcp_forward: true,
            health: asset.health.status.clone(),
            latency_ms: asset.health.latency_ms,
        }
    }
}

pub fn parse_ssh_command(raw: &[u8]) -> std::result::Result<Option<HopSshCommand>, String> {
    let Ok(text) = std::str::from_utf8(raw) else {
        return Ok(None);
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let (cmd, rest) = match trimmed.find(char::is_whitespace) {
        Some(idx) => (&trimmed[..idx], trimmed[idx..].trim()),
        None => (trimmed, ""),
    };

    if matches!(cmd, "help" | "--help" | "-h") && rest.is_empty() {
        return Ok(Some(HopSshCommand::Help));
    }

    if cmd == "list" {
        return match rest {
            "" => Ok(Some(HopSshCommand::List(ListFormat::Table))),
            "--plain" => Ok(Some(HopSshCommand::List(ListFormat::Plain))),
            "--json" => Ok(Some(HopSshCommand::List(ListFormat::Json))),
            "--help" | "-h" => Ok(Some(HopSshCommand::Help)),
            _ => Err("hop: invalid list option; usage: list [--plain | --json]".to_string()),
        };
    }

    if (cmd == "--plain" && rest.is_empty()) || (cmd == "menu" && rest == "--plain") {
        return Ok(Some(HopSshCommand::PlainMenu));
    }

    let remote_command = if rest.is_empty() || rest == "--" {
        None
    } else if let Some(after) = rest.strip_prefix("--") {
        if after.chars().next().is_some_and(char::is_whitespace) {
            let inner = after.trim_start();
            (!inner.is_empty()).then(|| inner.as_bytes().to_vec())
        } else {
            Some(rest.as_bytes().to_vec())
        }
    } else {
        Some(rest.as_bytes().to_vec())
    };

    Ok(Some(HopSshCommand::Target {
        asset: cmd.to_string(),
        remote_command,
    }))
}

fn format_health_short(asset: &Asset) -> String {
    match asset.health.status.as_str() {
        ASSET_HEALTH_HEALTHY => asset
            .health
            .latency_ms
            .map(|ms| format!("{ms}ms"))
            .unwrap_or_else(|| "ok".to_string()),
        ASSET_HEALTH_FAILED => "ERR".to_string(),
        _ => "unknown".to_string(),
    }
}

pub fn format_asset_list(assets: &[Asset], format: ListFormat) -> Result<String> {
    let ordered = ordered_assets(assets);
    let listed: Vec<ListedAsset> = ordered.iter().map(ListedAsset::from).collect();

    match format {
        ListFormat::Json => {
            #[derive(Serialize)]
            struct Payload<'a> {
                version: &'static str,
                assets: &'a [ListedAsset],
            }
            let json = serde_json::to_string_pretty(&Payload {
                version: env!("CARGO_PKG_VERSION"),
                assets: &listed,
            })?;
            Ok(format!("{json}\n"))
        }
        ListFormat::Plain => {
            let mut out = String::new();
            for (asset, item) in ordered.iter().zip(listed.iter()) {
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    item.name,
                    item.group,
                    item.address,
                    item.protocol,
                    if item.direct_connect { "yes" } else { "no" },
                    if item.proxy_jump { "yes" } else { "no" },
                    format_health_short(asset),
                ));
            }
            Ok(out)
        }
        ListFormat::Table => {
            if listed.is_empty() {
                return Ok("No authorized assets.\n".to_string());
            }
            let rows: Vec<[String; 7]> = ordered
                .iter()
                .zip(listed.iter())
                .map(|(asset, item)| {
                    [
                        item.name.clone(),
                        item.group.clone(),
                        item.address.clone(),
                        item.protocol.clone(),
                        if item.direct_connect { "yes" } else { "no" }.to_string(),
                        if item.proxy_jump { "yes" } else { "no" }.to_string(),
                        format_health_short(asset),
                    ]
                })
                .collect();
            let headers = [
                "NAME",
                "GROUP",
                "ADDRESS",
                "PROTOCOL",
                "DIRECT",
                "PROXYJUMP",
                "HEALTH",
            ];
            let mut widths: [usize; 7] = headers.map(str::len);
            for row in &rows {
                for (idx, col) in row.iter().enumerate() {
                    widths[idx] = widths[idx].max(col.len());
                }
            }
            let mut out = String::new();
            for (idx, header) in headers.iter().enumerate() {
                if idx > 0 {
                    out.push_str("  ");
                }
                if idx + 1 == headers.len() {
                    out.push_str(header);
                } else {
                    out.push_str(&format!("{header:<width$}", width = widths[idx]));
                }
            }
            out.push('\n');
            for row in &rows {
                for (idx, col) in row.iter().enumerate() {
                    if idx > 0 {
                        out.push_str("  ");
                    }
                    if idx + 1 == row.len() {
                        out.push_str(col);
                    } else {
                        out.push_str(&format!("{col:<width$}", width = widths[idx]));
                    }
                }
                out.push('\n');
            }
            Ok(out)
        }
    }
}

pub fn format_ssh_help() -> String {
    format!(
        "Hop v{} - SSH Jump Server Commands\n\
\n\
Direct connect (managed SSH assets):\n\
  ssh -p <port> <asset>@<host>\n\
  ssh -t -p <port> <user>@<host> <asset>\n\
\n\
Remote command execution:\n\
  ssh -p <port> <asset>@<host> '<cmd>'\n\
  ssh -p <port> <user>@<host> <asset> -- '<cmd>'\n\
\n\
List authorized assets (no secrets exposed):\n\
  ssh -p <port> <user>@<host> list\n\
  ssh -p <port> <user>@<host> list --plain\n\
  ssh -p <port> <user>@<host> list --json\n\
\n\
ProxyJump & TCP forwarding:\n\
  ssh -J <user>@<host>:<port> <target-user>@<asset>.hop\n\
  ssh -N -L <local>:<asset>.hop:<target-port> -p <port> <user>@<host>\n\
\n\
Plain numbered menu (no alternate screen):\n\
  TERM=dumb ssh -p <port> <user>@<host>\n\
  ssh -t -p <port> <user>@<host> --plain\n\
\n\
Interactive TUI:\n\
  ssh -p <port> <user>@<host>  (keys: Enter connect, / search, f refresh, r probe, ? help, q quit)\n",
        env!("CARGO_PKG_VERSION")
    )
}

#[derive(Debug)]
pub enum PlainMenuAction {
    None,
    Connect(Box<Asset>),
    Refresh,
    Quit,
}

#[derive(Debug, Clone)]
pub struct PlainMenuState {
    assets: Vec<Asset>,
    line_buf: String,
    pty_requested: bool,
    last_was_cr: bool,
}

impl PlainMenuState {
    pub fn new(assets: Vec<Asset>, pty_requested: bool) -> Self {
        Self {
            assets: ordered_assets(&assets),
            line_buf: String::new(),
            pty_requested,
            last_was_cr: false,
        }
    }

    pub fn set_assets(&mut self, assets: Vec<Asset>) {
        self.assets = ordered_assets(&assets);
        self.line_buf.clear();
    }

    fn newline(&self) -> &'static str {
        if self.pty_requested {
            "\r\n"
        } else {
            "\n"
        }
    }

    fn prompt(&self) -> &'static str {
        "Select asset number or name (r=refresh, h=help, q=quit): "
    }

    pub fn render_menu(&self) -> Vec<u8> {
        let nl = self.newline();
        let mut out = String::new();
        out.push_str(&format!(
            "Hop v{} (plain menu){nl}",
            env!("CARGO_PKG_VERSION")
        ));
        out.push_str(&format!(
            "Tips: ssh -t -p <port> <user>@<host> <asset> | list [--plain|--json] | ssh -J <user>@<host>:<port> <target-user>@<asset>.hop{nl}{nl}"
        ));
        if self.assets.is_empty() {
            out.push_str(&format!("No authorized assets.{nl}{nl}"));
        } else {
            for (idx, asset) in self.assets.iter().enumerate() {
                let group = asset_group_label(asset);
                let mode = if is_connectable_asset(asset) {
                    "managed"
                } else if asset.protocol == ASSET_PROTOCOL_SSH {
                    "proxy-only"
                } else {
                    "tcp-only"
                };
                let health = format_health_short(asset);
                out.push_str(&format!(
                    "  {}) {}  [{}]  {}:{}  {}  {}  {}{nl}",
                    idx + 1,
                    asset.name,
                    group,
                    asset.hostname,
                    asset.port,
                    asset.protocol,
                    mode,
                    health,
                ));
            }
            out.push_str(nl);
        }
        out.push_str(self.prompt());
        out.into_bytes()
    }

    pub fn format_notice(&self, message: &str) -> Vec<u8> {
        let nl = self.newline();
        format!("{message}{nl}{}", self.prompt()).into_bytes()
    }

    pub fn handle_bytes(&mut self, bytes: &[u8]) -> (PlainMenuAction, Vec<u8>) {
        let nl = self.newline();
        let mut out = String::new();
        for &byte in bytes {
            if byte == b'\n' && self.last_was_cr {
                self.last_was_cr = false;
                continue;
            }
            self.last_was_cr = false;
            match byte {
                b'\x03' | b'\x04' => {
                    out.push_str(nl);
                    return (PlainMenuAction::Quit, out.into_bytes());
                }
                b'\r' | b'\n' => {
                    if byte == b'\r' {
                        self.last_was_cr = true;
                    }
                    if self.pty_requested {
                        out.push_str(nl);
                    }
                    let submitted = self.line_buf.trim().to_string();
                    self.line_buf.clear();
                    if submitted.is_empty() {
                        out.push_str(self.prompt());
                        continue;
                    }
                    if matches!(
                        submitted.to_ascii_lowercase().as_str(),
                        "q" | "quit" | "exit"
                    ) {
                        return (PlainMenuAction::Quit, out.into_bytes());
                    }
                    if matches!(submitted.to_ascii_lowercase().as_str(), "r" | "refresh") {
                        return (PlainMenuAction::Refresh, out.into_bytes());
                    }
                    if matches!(submitted.to_ascii_lowercase().as_str(), "h" | "help" | "?") {
                        let help = format_ssh_help();
                        if self.pty_requested {
                            out.push_str(&help.replace('\n', "\r\n"));
                        } else {
                            out.push_str(&help);
                        }
                        out.push_str(nl);
                        out.push_str(self.prompt());
                        continue;
                    }
                    if let Ok(num) = submitted.parse::<usize>() {
                        if num >= 1 && num <= self.assets.len() {
                            return (
                                PlainMenuAction::Connect(Box::new(self.assets[num - 1].clone())),
                                out.into_bytes(),
                            );
                        }
                    }
                    if let Some(asset) = self
                        .assets
                        .iter()
                        .find(|asset| asset.name.eq_ignore_ascii_case(&submitted))
                    {
                        return (
                            PlainMenuAction::Connect(Box::new(asset.clone())),
                            out.into_bytes(),
                        );
                    }
                    out.push_str(&format!(
                        "Unknown selection '{submitted}'. Enter 1-{} or asset name.{nl}{}",
                        self.assets.len(),
                        self.prompt()
                    ));
                }
                b'\x08' | b'\x7f' => {
                    if self.line_buf.pop().is_some() && self.pty_requested {
                        out.push_str("\x08 \x08");
                    }
                }
                b if (0x20..0x7f).contains(&b) => {
                    let ch = b as char;
                    self.line_buf.push(ch);
                    if self.pty_requested {
                        out.push(ch);
                    }
                }
                _ => {}
            }
        }
        (PlainMenuAction::None, out.into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use hop_core::{AssetHealth, ASSET_PROTOCOL_TCP};

    use super::*;

    fn sample_asset(name: &str, protocol: &str, cred: Option<&str>, tags: &[&str]) -> Asset {
        Asset {
            id: format!("id-{name}"),
            name: name.to_string(),
            protocol: protocol.to_string(),
            hostname: "10.0.0.10".to_string(),
            port: 22,
            display_name: None,
            description: None,
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            credential_id: cred.map(ToOwned::to_owned),
            via_asset_id: None,
            allow_tcp_forwarding: true,
            created_at: None,
            updated_at: None,
            health: AssetHealth::unknown(format!("id-{name}")),
        }
    }

    #[test]
    fn parses_help_list_plain_and_target_commands() {
        assert_eq!(parse_ssh_command(b""), Ok(None));
        assert_eq!(parse_ssh_command(b"   "), Ok(None));
        assert_eq!(parse_ssh_command(b"help"), Ok(Some(HopSshCommand::Help)));
        assert_eq!(parse_ssh_command(b"--help"), Ok(Some(HopSshCommand::Help)));
        assert_eq!(parse_ssh_command(b"-h"), Ok(Some(HopSshCommand::Help)));
        assert_eq!(
            parse_ssh_command(b"list"),
            Ok(Some(HopSshCommand::List(ListFormat::Table)))
        );
        assert_eq!(
            parse_ssh_command(b"list --plain"),
            Ok(Some(HopSshCommand::List(ListFormat::Plain)))
        );
        assert_eq!(
            parse_ssh_command(b"list --json"),
            Ok(Some(HopSshCommand::List(ListFormat::Json)))
        );
        assert!(parse_ssh_command(b"list --bogus").is_err());
        assert_eq!(
            parse_ssh_command(b"--plain"),
            Ok(Some(HopSshCommand::PlainMenu))
        );
        assert_eq!(
            parse_ssh_command(b"menu --plain"),
            Ok(Some(HopSshCommand::PlainMenu))
        );
        assert_eq!(
            parse_ssh_command(b"openwrt"),
            Ok(Some(HopSshCommand::Target {
                asset: "openwrt".to_string(),
                remote_command: None,
            }))
        );
        assert_eq!(
            parse_ssh_command(b"openwrt -- uname -a"),
            Ok(Some(HopSshCommand::Target {
                asset: "openwrt".to_string(),
                remote_command: Some(b"uname -a".to_vec()),
            }))
        );
        assert_eq!(
            parse_ssh_command(b"openwrt --"),
            Ok(Some(HopSshCommand::Target {
                asset: "openwrt".to_string(),
                remote_command: None,
            }))
        );
        assert_eq!(
            parse_ssh_command(b"openwrt uname -a"),
            Ok(Some(HopSshCommand::Target {
                asset: "openwrt".to_string(),
                remote_command: Some(b"uname -a".to_vec()),
            }))
        );
    }

    #[test]
    fn list_formats_include_capabilities_and_omit_credentials() {
        let mut managed = sample_asset(
            "openwrt",
            ASSET_PROTOCOL_SSH,
            Some("secret-cred-id"),
            &["openwrt"],
        );
        managed.health.status = ASSET_HEALTH_HEALTHY.to_string();
        managed.health.latency_ms = Some(4);
        let proxy_only = sample_asset("bastion", ASSET_PROTOCOL_SSH, None, &["edge"]);
        let tcp = sample_asset("db", ASSET_PROTOCOL_TCP, None, &[]);
        let assets = vec![tcp, proxy_only, managed];

        let table = format_asset_list(&assets, ListFormat::Table).unwrap();
        assert!(table.contains("NAME"));
        assert!(table.contains("PROXYJUMP"));
        assert!(table.contains("openwrt"));
        assert!(table.contains("4ms"));
        assert!(!table.contains("secret-cred-id"));
        assert!(!table.contains("credential"));

        let plain = format_asset_list(&assets, ListFormat::Plain).unwrap();
        assert!(plain.contains("bastion\tedge\t10.0.0.10:22\tssh\tno\tyes\tunknown\n"));
        assert!(plain.contains("openwrt\topenwrt\t10.0.0.10:22\tssh\tyes\tyes\t4ms\n"));
        assert!(plain.contains("db\tuntagged\t10.0.0.10:22\ttcp\tno\tno\tunknown\n"));
        assert!(!plain.contains("secret-cred-id"));

        let json_raw = format_asset_list(&assets, ListFormat::Json).unwrap();
        assert!(!json_raw.contains("secret-cred-id"));
        assert!(!json_raw.contains("credential_id"));
        let parsed: serde_json::Value = serde_json::from_str(&json_raw).unwrap();
        assert_eq!(parsed["assets"].as_array().unwrap().len(), 3);
        assert_eq!(parsed["assets"][1]["name"], "openwrt");
        assert_eq!(parsed["assets"][1]["direct_connect"], true);
        assert_eq!(parsed["assets"][1]["proxy_jump"], true);
        assert_eq!(parsed["assets"][2]["name"], "db");
        assert_eq!(parsed["assets"][2]["direct_connect"], false);
        assert_eq!(parsed["assets"][2]["proxy_jump"], false);
    }

    #[test]
    fn help_mentions_direct_list_proxyjump_and_plain() {
        let help = format_ssh_help();
        assert!(help.contains("ssh -t -p <port> <user>@<host> <asset>"));
        assert!(help.contains("list --plain"));
        assert!(help.contains("list --json"));
        assert!(help.contains("ssh -J <user>@<host>:<port>"));
        assert!(help.contains("TERM=dumb"));
    }

    #[test]
    fn plain_menu_renders_without_alt_screen_and_handles_cr_lf_crlf() {
        let assets = vec![
            sample_asset("openwrt", ASSET_PROTOCOL_SSH, Some("c1"), &["openwrt"]),
            sample_asset("pve", ASSET_PROTOCOL_SSH, Some("c2"), &["pve"]),
        ];
        let mut menu = PlainMenuState::new(assets.clone(), true);
        let initial = String::from_utf8(menu.render_menu()).unwrap();
        assert!(initial.contains("1) openwrt"));
        assert!(initial.contains("2) pve"));
        assert!(!initial.contains("\x1b[?1049h"));
        assert!(!initial.contains("\x1b[2J"));

        for input in [b"1\r".as_slice(), b"1\n".as_slice(), b"1\r\n".as_slice()] {
            let mut m = PlainMenuState::new(assets.clone(), true);
            let (action, _) = m.handle_bytes(input);
            assert!(matches!(action, PlainMenuAction::Connect(asset) if asset.name == "openwrt"));
        }

        let (action, _) = menu.handle_bytes(b"pve\n");
        assert!(matches!(action, PlainMenuAction::Connect(asset) if asset.name == "pve"));

        let (action, _) = menu.handle_bytes(b"q\r");
        assert!(matches!(action, PlainMenuAction::Quit));
    }
}
