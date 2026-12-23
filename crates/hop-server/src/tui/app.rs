use std::cell::RefCell;
use std::io::Write;

use anyhow::Result;
use hop_core::Asset;
use nucleo_matcher::{
    pattern::{AtomKind, CaseMatching, Normalization, Pattern},
    Config, Matcher,
};
use ratatui::{
    crossterm::{
        cursor::{Hide, MoveTo, Show},
        execute,
        style::ResetColor,
        terminal::{Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
    },
    layout::Rect,
    TerminalOptions, Viewport,
};

use super::{
    backend::{SshTerminal, TerminalHandle},
    input::{InputAdapter, TuiInput},
    views,
};

#[derive(Debug)]
pub enum TuiAction {
    None,
    Quit,
    Refresh,
    ProbeAll,
    Connect(Box<Asset>),
}

pub struct TuiResources {
    pub terminal: SshTerminal,
    output: TerminalHandle,
    pub app: TuiApp,
    pub input: InputAdapter,
}

impl TuiResources {
    pub fn new(width: u16, height: u16, assets: Vec<Asset>) -> Result<Self> {
        Self::from_terminal_handle(TerminalHandle::new(), width, height, assets)
    }

    fn from_terminal_handle(
        handle: TerminalHandle,
        width: u16,
        height: u16,
        assets: Vec<Asset>,
    ) -> Result<Self> {
        let output = handle.clone();
        let backend = ratatui::backend::CrosstermBackend::new(handle);
        let terminal = ratatui::Terminal::with_options(
            backend,
            TerminalOptions {
                viewport: Viewport::Fixed(Rect {
                    x: 0,
                    y: 0,
                    width: width.max(40),
                    height: height.max(10),
                }),
            },
        )?;
        Ok(Self {
            terminal,
            output,
            app: TuiApp::new(assets),
            input: InputAdapter::default(),
        })
    }

    pub fn set_assets(&mut self, assets: Vec<Asset>) {
        self.app.set_assets(assets);
    }

    pub fn update_asset_health(&mut self, updated: &Asset) -> bool {
        self.app.update_asset_health(updated)
    }

    pub fn enter_screen(&mut self) -> Result<Vec<u8>> {
        self.terminal.backend_mut().write_all(b"\x1b[?2026h")?;
        execute!(
            self.terminal.backend_mut(),
            EnterAlternateScreen,
            Hide,
            ResetColor,
            Clear(ClearType::All),
            MoveTo(0, 0)
        )?;
        self.terminal.clear()?;
        self.terminal.draw(|frame| views::draw(frame, &self.app))?;
        self.terminal.backend_mut().write_all(b"\x1b[?2026l")?;
        Ok(self.take_output()?)
    }

    pub fn leave_screen(&mut self) -> Result<Vec<u8>> {
        execute!(
            self.terminal.backend_mut(),
            Clear(ClearType::All),
            MoveTo(0, 0),
            ResetColor,
            Show,
            LeaveAlternateScreen
        )?;
        self.terminal.backend_mut().flush()?;
        Ok(self.take_output()?)
    }

    pub fn resume_after_target(&mut self) -> Result<Vec<u8>> {
        self.enter_screen()
    }

    pub fn resize(&mut self, width: u16, height: u16) -> Result<Vec<u8>> {
        self.terminal.backend_mut().write_all(b"\x1b[?2026h")?;
        self.terminal.resize(Rect {
            x: 0,
            y: 0,
            width: width.max(40),
            height: height.max(10),
        })?;
        self.terminal.draw(|frame| views::draw(frame, &self.app))?;
        self.terminal.backend_mut().write_all(b"\x1b[?2026l")?;
        Ok(self.take_output()?)
    }

    pub fn render(&mut self) -> Result<Vec<u8>> {
        self.terminal.backend_mut().write_all(b"\x1b[?2026h")?;
        self.terminal.draw(|frame| views::draw(frame, &self.app))?;
        self.terminal.backend_mut().write_all(b"\x1b[?2026l")?;
        Ok(self.take_output()?)
    }

    pub fn handle_bytes(&mut self, bytes: &[u8]) -> Result<(TuiAction, Vec<u8>)> {
        let mut action = TuiAction::None;
        for input in self.input.parse(bytes) {
            action = self.app.handle_input(input);
            if !matches!(action, TuiAction::None) {
                break;
            }
        }
        let output = self.render()?;
        Ok((action, output))
    }

    fn take_output(&mut self) -> std::io::Result<Vec<u8>> {
        self.terminal.backend_mut().flush()?;
        Ok(self.output.take_output())
    }
}

#[derive(Clone)]
pub struct TuiApp {
    assets: Vec<Asset>,
    filtered_cache: RefCell<FilteredAssetCache>,
    pub query: String,
    pub selected: usize,
    pub searching: bool,
    pub show_help: bool,
    pub status_notice: Option<String>,
}

#[derive(Clone, Debug)]
pub enum AssetListItem {
    Group(String),
    Asset(Box<Asset>),
}

#[derive(Clone)]
struct FilteredAssetCache {
    query: String,
    assets: Vec<Asset>,
}

pub fn is_connectable_asset(asset: &Asset) -> bool {
    asset.protocol == hop_core::ASSET_PROTOCOL_SSH && asset.credential_id.is_some()
}

pub fn ordered_assets(assets: &[Asset]) -> Vec<Asset> {
    let mut ordered = assets.to_vec();
    ordered.sort_by(|left, right| {
        asset_group_sort_key(left)
            .cmp(&asset_group_sort_key(right))
            .then_with(|| left.name.cmp(&right.name))
    });
    ordered
}

impl TuiApp {
    pub fn new(assets: Vec<Asset>) -> Self {
        let filtered_assets = assets.clone();
        let mut app = Self {
            assets,
            filtered_cache: RefCell::new(FilteredAssetCache {
                query: String::new(),
                assets: filtered_assets,
            }),
            query: String::new(),
            selected: 0,
            searching: false,
            show_help: false,
            status_notice: None,
        };
        app.select_default_index();
        app
    }

    pub fn set_assets(&mut self, assets: Vec<Asset>) {
        let selected_id = if self.assets.is_empty() {
            None
        } else {
            self.selected_asset().map(|asset| asset.id)
        };
        self.assets = assets;
        let refreshed = self.compute_filtered_assets();
        *self.filtered_cache.borrow_mut() = FilteredAssetCache {
            query: self.query.clone(),
            assets: refreshed,
        };
        let ordered = self.ordered_filtered_assets();
        if let Some(id) = selected_id {
            if let Some(pos) = ordered.iter().position(|asset| asset.id == id) {
                self.selected = pos;
                return;
            }
        }
        self.selected = preferred_asset_index(&ordered, &self.query);
    }

    pub fn update_asset_health(&mut self, updated: &Asset) -> bool {
        let mut changed = false;
        if let Some(asset) = self.assets.iter_mut().find(|asset| asset.id == updated.id) {
            if asset.health != updated.health {
                asset.health = updated.health.clone();
                changed = true;
            }
        }
        if let Some(asset) = self
            .filtered_cache
            .borrow_mut()
            .assets
            .iter_mut()
            .find(|asset| asset.id == updated.id)
        {
            if asset.health != updated.health {
                asset.health = updated.health.clone();
                changed = true;
            }
        }
        changed
    }

    pub fn filtered_assets(&self) -> Vec<Asset> {
        if self.filtered_cache.borrow().query == self.query {
            return self.filtered_cache.borrow().assets.clone();
        }

        let assets = self.compute_filtered_assets();
        *self.filtered_cache.borrow_mut() = FilteredAssetCache {
            query: self.query.clone(),
            assets: assets.clone(),
        };
        assets
    }

    fn compute_filtered_assets(&self) -> Vec<Asset> {
        let trimmed = self.query.trim();
        if trimmed.is_empty() {
            return self.assets.clone();
        }
        if let Some(tag) = tag_query(trimmed) {
            return self
                .assets
                .iter()
                .filter(|asset| {
                    asset
                        .tags
                        .iter()
                        .any(|asset_tag| asset_tag.eq_ignore_ascii_case(tag))
                })
                .cloned()
                .collect();
        }
        let names: Vec<String> = self.assets.iter().map(|asset| asset.name.clone()).collect();
        let mut matcher = Matcher::new(Config::DEFAULT);
        let pattern = Pattern::new(
            trimmed,
            CaseMatching::Ignore,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );
        let matched = pattern.match_list(names, &mut matcher);
        matched
            .into_iter()
            .filter_map(|(name, _)| self.assets.iter().find(|asset| asset.name == name).cloned())
            .collect()
    }

    fn ordered_filtered_assets(&self) -> Vec<Asset> {
        ordered_assets(&self.filtered_assets())
    }

    fn select_default_index(&mut self) {
        let ordered = self.ordered_filtered_assets();
        self.selected = preferred_asset_index(&ordered, &self.query);
    }

    pub fn grouped_items(&self) -> Vec<AssetListItem> {
        let mut items = Vec::new();
        let mut current_group = String::new();
        for asset in self.ordered_filtered_assets() {
            let group = asset_group_label(&asset);
            if group != current_group {
                current_group = group.clone();
                items.push(AssetListItem::Group(group));
            }
            items.push(AssetListItem::Asset(Box::new(asset)));
        }
        items
    }

    pub fn selected_asset(&self) -> Option<Asset> {
        let items = self.ordered_filtered_assets();
        items
            .get(self.selected.min(items.len().saturating_sub(1)))
            .cloned()
    }

    pub fn handle_input(&mut self, input: TuiInput) -> TuiAction {
        if self.show_help {
            match input {
                TuiInput::Char('?') | TuiInput::Escape | TuiInput::Enter | TuiInput::CtrlC => {
                    self.show_help = false;
                }
                TuiInput::Char('q') => return TuiAction::Quit,
                TuiInput::Char('/') => {
                    self.show_help = false;
                    self.searching = true;
                    self.status_notice = None;
                    self.query.clear();
                    self.select_default_index();
                }
                _ => {}
            }
            return TuiAction::None;
        }
        match input {
            TuiInput::Char('q') if !self.searching => return TuiAction::Quit,
            TuiInput::Char('?') if !self.searching => {
                self.show_help = true;
                self.status_notice = None;
            }
            TuiInput::Char('f') | TuiInput::Char('F') if !self.searching => {
                return TuiAction::Refresh;
            }
            TuiInput::Refresh => return TuiAction::Refresh,
            TuiInput::Char('r') | TuiInput::Char('R') if !self.searching => {
                return TuiAction::ProbeAll;
            }
            TuiInput::Char('/') if !self.searching => {
                self.searching = true;
                self.status_notice = None;
                self.query.clear();
                self.select_default_index();
            }
            TuiInput::Char(ch) if self.searching => {
                self.query.push(ch);
                self.select_default_index();
            }
            TuiInput::Backspace if self.searching => {
                self.query.pop();
                self.select_default_index();
            }
            TuiInput::Escape => {
                self.searching = false;
            }
            TuiInput::CtrlC => {
                self.query.clear();
                self.searching = false;
                self.status_notice = None;
                self.select_default_index();
            }
            TuiInput::Up => {
                self.status_notice = None;
                self.selected = self.selected.saturating_sub(1);
            }
            TuiInput::Down => {
                self.status_notice = None;
                let len = self.filtered_assets().len();
                if len > 0 {
                    self.selected = (self.selected + 1).min(len - 1);
                }
            }
            TuiInput::Enter => {
                if let Some(asset) = self.selected_asset() {
                    return TuiAction::Connect(Box::new(asset));
                }
            }
            _ => {}
        }
        TuiAction::None
    }
}

fn preferred_asset_index(ordered: &[Asset], query: &str) -> usize {
    if ordered.is_empty() {
        return 0;
    }
    let trimmed = query.trim();
    if !trimmed.is_empty() && tag_query(trimmed).is_none() {
        if let Some(pos) = ordered
            .iter()
            .position(|asset| asset.name == trimmed && is_connectable_asset(asset))
        {
            return pos;
        }
        if let Some(pos) = ordered.iter().position(|asset| {
            asset.name.eq_ignore_ascii_case(trimmed) && is_connectable_asset(asset)
        }) {
            return pos;
        }
        if let Some(pos) = ordered.iter().position(|asset| asset.name == trimmed) {
            return pos;
        }
        if let Some(pos) = ordered
            .iter()
            .position(|asset| asset.name.eq_ignore_ascii_case(trimmed))
        {
            return pos;
        }
    }
    ordered.iter().position(is_connectable_asset).unwrap_or(0)
}

fn tag_query(query: &str) -> Option<&str> {
    let query = query.trim();
    if let Some(value) = query.strip_prefix('#') {
        let trimmed = value.trim();
        return (!trimmed.is_empty()).then_some(trimmed);
    }
    let (prefix, value) = query.split_once(':')?;
    prefix
        .eq_ignore_ascii_case("tag")
        .then(|| value.trim())
        .filter(|value| !value.is_empty())
}

fn first_non_empty_tag(asset: &Asset) -> Option<&str> {
    asset
        .tags
        .iter()
        .map(|tag| tag.trim())
        .find(|tag| !tag.is_empty())
}

fn asset_group_sort_key(asset: &Asset) -> (bool, &str) {
    match first_non_empty_tag(asset) {
        Some(tag) => (false, tag),
        None => (true, ""),
    }
}

pub fn asset_group_label(asset: &Asset) -> String {
    first_non_empty_tag(asset)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| "untagged".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> Asset {
        tagged_asset(name, &[])
    }

    fn tagged_asset(name: &str, tags: &[&str]) -> Asset {
        Asset {
            id: name.to_string(),
            name: name.to_string(),
            protocol: hop_core::ASSET_PROTOCOL_SSH.to_string(),
            hostname: "127.0.0.1".to_string(),
            port: 22,
            display_name: None,
            description: None,
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            credential_id: None,
            via_asset_id: None,
            allow_tcp_forwarding: true,
            created_at: None,
            updated_at: None,
            health: hop_core::AssetHealth::unknown(name),
        }
    }

    fn test_tui() -> TuiResources {
        let handle = TerminalHandle::new_for_test();
        TuiResources::from_terminal_handle(handle, 80, 24, vec![asset("web-prod-01")]).unwrap()
    }

    #[test]
    fn enter_screen_switches_to_clean_alternate_screen() {
        let mut tui = test_tui();

        let output = tui.enter_screen().unwrap();

        assert!(output
            .windows(b"\x1b[?1049h".len())
            .any(|w| w == b"\x1b[?1049h"));
        assert!(output.windows(b"\x1b[2J".len()).any(|w| w == b"\x1b[2J"));
        assert!(String::from_utf8_lossy(&output).contains("web-prod-01"));
    }

    #[test]
    fn leave_screen_restores_main_screen_for_target_session() {
        let mut tui = test_tui();
        tui.enter_screen().unwrap();

        let output = tui.leave_screen().unwrap();

        assert!(output
            .windows(b"\x1b[?25h".len())
            .any(|w| w == b"\x1b[?25h"));
        assert!(output.windows(b"\x1b[2J".len()).any(|w| w == b"\x1b[2J"));
        assert!(
            output.windows(b"\x1b[H".len()).any(|w| w == b"\x1b[H")
                || output
                    .windows(b"\x1b[1;1H".len())
                    .any(|w| w == b"\x1b[1;1H")
        );
        assert!(output
            .windows(b"\x1b[?1049l".len())
            .any(|w| w == b"\x1b[?1049l"));
    }

    #[test]
    fn resume_after_target_forces_full_redraw() {
        let mut tui = test_tui();
        tui.enter_screen().unwrap();

        let output = tui.resume_after_target().unwrap();

        assert!(output
            .windows(b"\x1b[?1049h".len())
            .any(|w| w == b"\x1b[?1049h"));
        assert!(output.windows(b"\x1b[2J".len()).any(|w| w == b"\x1b[2J"));
        assert!(String::from_utf8_lossy(&output).contains("web-prod-01"));
    }

    #[test]
    fn fuzzy_filter_selects_assets() {
        let mut app = TuiApp::new(vec![asset("web-prod-01"), asset("db-prod-01")]);
        app.query = "web".to_string();
        assert_eq!(app.filtered_assets()[0].name, "web-prod-01");
    }

    #[test]
    fn cached_filter_refreshes_when_query_changes() {
        let mut app = TuiApp::new(vec![asset("web-prod-01"), asset("db-prod-01")]);

        assert_eq!(app.filtered_assets().len(), 2);
        app.query = "db".to_string();
        assert_eq!(app.filtered_assets()[0].name, "db-prod-01");
    }

    #[test]
    fn tag_query_filters_assets_by_tag() {
        let mut app = TuiApp::new(vec![
            tagged_asset("web-prod-01", &["prod", "web"]),
            tagged_asset("db-dev-01", &["dev", "db"]),
        ]);

        app.query = "tag:prod".to_string();

        assert_eq!(app.filtered_assets().len(), 1);
        assert_eq!(app.filtered_assets()[0].name, "web-prod-01");
    }

    #[test]
    fn grouped_items_include_tag_headers() {
        let app = TuiApp::new(vec![
            tagged_asset("web-prod-01", &["prod", "web"]),
            tagged_asset("db-dev-01", &["dev", "db"]),
        ]);

        let groups = app.grouped_items();

        assert!(groups
            .iter()
            .any(|item| matches!(item, AssetListItem::Group(label) if label == "dev")));
        assert!(groups
            .iter()
            .any(|item| matches!(item, AssetListItem::Group(label) if label == "prod")));
    }

    #[test]
    fn selected_asset_follows_grouped_display_order() {
        let app = TuiApp::new(vec![
            tagged_asset("z-last", &["prod"]),
            tagged_asset("a-first", &["dev"]),
        ]);

        assert_eq!(app.selected_asset().unwrap().name, "a-first");
    }

    #[test]
    fn enter_returns_selected_asset() {
        let mut app = TuiApp::new(vec![asset("web-prod-01")]);
        let action = app.handle_input(TuiInput::Enter);
        match action {
            TuiAction::Connect(asset) => assert_eq!(asset.name, "web-prod-01"),
            _ => panic!("expected connect"),
        }
    }

    #[test]
    fn refresh_keys_trigger_refresh_outside_search_and_allow_typing_f_when_searching() {
        let mut app = TuiApp::new(vec![asset("web-prod-01")]);
        assert!(matches!(
            app.handle_input(TuiInput::Char('f')),
            TuiAction::Refresh
        ));
        assert!(matches!(
            app.handle_input(TuiInput::Char('F')),
            TuiAction::Refresh
        ));
        assert!(matches!(
            app.handle_input(TuiInput::Refresh),
            TuiAction::Refresh
        ));

        let _ = app.handle_input(TuiInput::Char('/'));
        assert!(matches!(
            app.handle_input(TuiInput::Char('f')),
            TuiAction::None
        ));
        assert_eq!(app.query, "f");
        assert!(matches!(
            app.handle_input(TuiInput::Refresh),
            TuiAction::Refresh
        ));
    }

    #[test]
    fn set_assets_preserves_selected_asset_when_new_assets_insert_above() {
        let mut app = TuiApp::new(vec![
            tagged_asset("openwrt", &["openwrt"]),
            tagged_asset("pve", &["pve"]),
        ]);
        app.selected = 1;
        assert_eq!(app.selected_asset().unwrap().name, "pve");

        app.set_assets(vec![
            tagged_asset("openwrt", &["openwrt"]),
            tagged_asset("hk-edge", &["proxy"]),
            tagged_asset("pve", &["pve"]),
        ]);

        assert_eq!(app.selected, 2);
        assert_eq!(app.selected_asset().unwrap().name, "pve");
    }

    #[test]
    fn untagged_group_sorts_after_all_tagged_groups_including_tags_after_u() {
        let app = TuiApp::new(vec![
            asset("raw-box"),
            tagged_asset("west-node", &["west"]),
            tagged_asset("blank-tag-box", &["   "]),
            tagged_asset("alpha-node", &["alpha"]),
        ]);

        let groups: Vec<String> = app
            .grouped_items()
            .into_iter()
            .filter_map(|item| match item {
                AssetListItem::Group(label) => Some(label),
                AssetListItem::Asset(_) => None,
            })
            .collect();

        assert_eq!(groups, vec!["alpha", "west", "untagged"]);
    }

    fn managed_asset(name: &str, tags: &[&str]) -> Asset {
        let mut item = tagged_asset(name, tags);
        item.credential_id = Some("cred-1".to_string());
        item
    }

    fn tcp_asset(name: &str, tags: &[&str]) -> Asset {
        let mut item = tagged_asset(name, tags);
        item.protocol = hop_core::ASSET_PROTOCOL_TCP.to_string();
        item
    }

    #[test]
    fn default_selection_skips_leading_non_connectable_assets() {
        let app = TuiApp::new(vec![
            tcp_asset("a-tcp", &["alpha"]),
            tagged_asset("b-proxy-only", &["alpha"]),
            managed_asset("c-ssh", &["beta"]),
        ]);

        assert_eq!(app.selected, 2);
        assert_eq!(app.selected_asset().unwrap().name, "c-ssh");
    }

    #[test]
    fn search_prioritizes_exact_connectable_asset_over_fuzzy_and_group_name() {
        let mut app = TuiApp::new(vec![
            managed_asset("alpha-openwrt", &["openwrt"]),
            managed_asset("openwrt", &["openwrt"]),
            tcp_asset("openwrt-tcp", &["openwrt"]),
        ]);

        for input in "/openwrt".chars() {
            app.handle_input(TuiInput::Char(input));
        }

        assert_eq!(app.selected_asset().unwrap().name, "openwrt");
    }

    #[test]
    fn search_skips_non_connectable_first_match_when_no_exact_match() {
        let mut app = TuiApp::new(vec![
            tcp_asset("a-web-tcp", &["web"]),
            managed_asset("b-web-ssh", &["web"]),
        ]);

        for input in "/web".chars() {
            app.handle_input(TuiInput::Char(input));
        }

        assert_eq!(app.selected_asset().unwrap().name, "b-web-ssh");
    }

    #[test]
    fn hash_tag_query_filters_assets_by_tag() {
        let mut app = TuiApp::new(vec![
            managed_asset("router-1", &["openwrt"]),
            managed_asset("db-1", &["db"]),
        ]);
        app.query = "#openwrt".to_string();
        assert_eq!(app.filtered_assets().len(), 1);
        assert_eq!(app.filtered_assets()[0].name, "router-1");
    }

    #[test]
    fn handle_bytes_confirms_with_cr_lf_and_crlf_in_menu_and_search() {
        let assets = vec![
            managed_asset("alpha", &["a"]),
            managed_asset("openwrt", &["openwrt"]),
        ];
        for bytes in [b"\r".as_slice(), b"\n".as_slice(), b"\r\n".as_slice()] {
            let mut tui = TuiResources::from_terminal_handle(
                TerminalHandle::new_for_test(),
                80,
                24,
                assets.clone(),
            )
            .unwrap();
            let (action, output) = tui.handle_bytes(bytes).unwrap();
            assert!(matches!(action, TuiAction::Connect(asset) if asset.name == "alpha"));
            assert!(output
                .windows(b"\x1b[?2026h".len())
                .any(|w| w == b"\x1b[?2026h"));
            assert!(output
                .windows(b"\x1b[?2026l".len())
                .any(|w| w == b"\x1b[?2026l"));
        }

        for suffix in [b"\r".as_slice(), b"\n".as_slice(), b"\r\n".as_slice()] {
            let mut tui = TuiResources::from_terminal_handle(
                TerminalHandle::new_for_test(),
                80,
                24,
                assets.clone(),
            )
            .unwrap();
            let mut input = b"/openwrt".to_vec();
            input.extend_from_slice(suffix);
            let (action, _) = tui.handle_bytes(&input).unwrap();
            assert!(matches!(action, TuiAction::Connect(asset) if asset.name == "openwrt"));
        }
    }

    #[test]
    fn update_asset_health_updates_in_place_without_moving_selection_or_notice() {
        let mut app = TuiApp::new(vec![
            managed_asset("first", &["a"]),
            managed_asset("second", &["b"]),
        ]);
        app.selected = 1;
        app.searching = true;
        app.query = "".to_string();
        app.status_notice = Some("keep me".to_string());

        let mut probed = managed_asset("first", &["a"]);
        probed.health.status = hop_core::ASSET_HEALTH_HEALTHY.to_string();
        probed.health.latency_ms = Some(7);

        assert!(app.update_asset_health(&probed));
        assert!(!app.update_asset_health(&probed));
        assert_eq!(app.selected, 1);
        assert_eq!(app.selected_asset().unwrap().name, "second");
        assert!(app.searching);
        assert_eq!(app.status_notice.as_deref(), Some("keep me"));
        assert_eq!(app.filtered_assets()[0].health.latency_ms, Some(7));
    }

    #[test]
    fn question_mark_toggles_help_panel() {
        let mut app = TuiApp::new(vec![managed_asset("web-prod-01", &[])]);
        assert!(!app.show_help);

        assert!(matches!(
            app.handle_input(TuiInput::Char('?')),
            TuiAction::None
        ));
        assert!(app.show_help);

        assert!(matches!(app.handle_input(TuiInput::Enter), TuiAction::None));
        assert!(!app.show_help);

        app.handle_input(TuiInput::Char('?'));
        assert!(app.show_help);
        assert!(matches!(
            app.handle_input(TuiInput::Char('q')),
            TuiAction::Quit
        ));
    }
}
