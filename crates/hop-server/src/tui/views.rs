use hop_core::Asset;
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use super::app::{AssetListItem, TuiApp};

pub fn draw(frame: &mut Frame<'_>, app: &TuiApp) {
    let status_height = if app.searching || !app.query.is_empty() || app.status_notice.is_some() {
        1
    } else {
        0
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(status_height),
            Constraint::Min(5),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(frame.area());

    draw_header(frame, chunks[0], app, chunks[3].height);
    draw_separator(frame, chunks[1]);
    if status_height > 0 {
        draw_status(frame, chunks[2], app);
    }
    draw_assets(frame, chunks[3], app);
    draw_separator(frame, chunks[4]);
    draw_help(frame, chunks[5], app);
}

fn draw_header(frame: &mut Frame<'_>, area: Rect, app: &TuiApp, list_height: u16) {
    let filtered = app.filtered_assets();
    let count = filtered.len();
    let count_text = if count == 1 {
        "1 asset".to_string()
    } else {
        format!("{count} assets")
    };
    let grouped = app.grouped_items();
    let all_fit = count == 0
        || (list_height > 0
            && last_visible_asset_index(&grouped, 0, list_height as usize)
                .is_some_and(|last| last + 1 >= count));
    let right_text = if list_height > 0 && !all_fit {
        let selected = app.selected.min(count.saturating_sub(1)) + 1;
        format!("{count_text}  {selected}/{count}")
    } else {
        count_text
    };

    let title_len = 5 + env!("CARGO_PKG_VERSION").len(); // "Hop " + version
    let padding = area
        .width
        .saturating_sub(title_len as u16 + display_width(&right_text) as u16 + 4);

    let line = Line::from(vec![
        Span::raw("  "),
        Span::styled(
            "Hop",
            Style::default()
                .fg(Color::Blue)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" v{}", env!("CARGO_PKG_VERSION")),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw(" ".repeat(padding as usize)),
        Span::styled(right_text, Style::default().fg(Color::DarkGray)),
        Span::raw("  "),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_separator(frame: &mut Frame<'_>, area: Rect) {
    let line = Line::from(Span::styled(
        " ".to_string() + &"─".repeat(area.width.saturating_sub(2) as usize) + " ",
        Style::default().fg(Color::DarkGray),
    ));
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_status(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let available = area.width.saturating_sub(4) as usize;
    let line = if app.searching {
        let content = truncate_to_width(&app.query, available);
        Line::from(vec![
            Span::raw("  "),
            Span::styled("›", Style::default().fg(Color::Yellow)),
            Span::raw(" "),
            Span::raw(content),
        ])
    } else if !app.query.is_empty() {
        let content = truncate_to_width(&app.query, available);
        Line::from(vec![
            Span::raw("  "),
            Span::styled("filter", Style::default().fg(Color::Yellow)),
            Span::raw(" "),
            Span::raw(content),
        ])
    } else {
        let notice = app.status_notice.as_deref().unwrap_or("");
        let content = truncate_to_width(notice, available);
        Line::from(vec![
            Span::raw("  "),
            Span::styled("•", Style::default().fg(Color::Cyan)),
            Span::raw(" "),
            Span::styled(content, Style::default().fg(Color::Gray)),
        ])
    };
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_assets(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    if app.show_help {
        draw_help_panel(frame, area);
        return;
    }
    let filtered = app.filtered_assets();
    let grouped = app.grouped_items();
    let available_lines = area.height as usize;

    if filtered.is_empty() {
        draw_empty_assets(frame, area, app);
        return;
    }
    if available_lines == 0 {
        return;
    }

    let selected = app.selected.min(filtered.len().saturating_sub(1));
    let scroll_offset = compute_scroll_offset(&grouped, filtered.len(), selected, available_lines);

    let mut lines: Vec<Line<'_>> = Vec::new();
    let mut asset_idx = 0usize;
    let mut active_group = "";
    let mut rendered_group = "";
    let mut rendered_any = false;

    for item in &grouped {
        match item {
            AssetListItem::Group(label) => {
                active_group = label.as_str();
            }
            AssetListItem::Asset(asset) => {
                let actual_idx = asset_idx;
                asset_idx += 1;
                if actual_idx < scroll_offset {
                    continue;
                }
                let is_selected = actual_idx == selected;
                if available_lines < 3 {
                    if lines.len() >= available_lines {
                        break;
                    }
                    let (line1, line2) = asset_lines(asset, is_selected, area.width);
                    lines.push(line1);
                    if lines.len() < available_lines {
                        lines.push(line2);
                    }
                } else {
                    let needs_header = !rendered_any || active_group != rendered_group;
                    let needed = if needs_header { 3 } else { 2 };
                    if lines.len() + needed > available_lines {
                        break;
                    }
                    if needs_header {
                        lines.push(group_line(active_group, area.width));
                        rendered_group = active_group;
                    }
                    let (line1, line2) = asset_lines(asset, is_selected, area.width);
                    lines.push(line1);
                    lines.push(line2);
                    rendered_any = true;
                }
            }
        }
    }

    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_help_panel(frame: &mut Frame<'_>, area: Rect) {
    let max_width = area.width.saturating_sub(4) as usize;
    let title_style = Style::default()
        .fg(Color::Yellow)
        .add_modifier(Modifier::BOLD);
    let label_style = Style::default().fg(Color::Cyan);
    let text_style = Style::default().fg(Color::Gray);
    let dim_style = Style::default().fg(Color::DarkGray);

    let rows: Vec<(&str, Style)> = vec![
        ("Direct Connect & Automation", title_style),
        ("  ssh -p <port> <asset>@<host>", text_style),
        ("  ssh -t -p <port> <user>@<host> <asset>", text_style),
        (
            "  ssh -p <port> <user>@<host> <asset> -- '<cmd>'",
            text_style,
        ),
        (
            "  ssh -p <port> <user>@<host> list [--plain | --json]",
            text_style,
        ),
        ("  ssh -p <port> <user>@<host> help", text_style),
        ("", text_style),
        ("ProxyJump & Plain Menu", title_style),
        (
            "  ssh -J <user>@<host>:<port> <target-user>@<asset>.hop",
            text_style,
        ),
        (
            "  TERM=dumb ssh -p <port> <user>@<host>   (or --plain)",
            text_style,
        ),
        ("", text_style),
        ("TUI Search", title_style),
        (
            "  /name (fuzzy, exact match prioritized)   /tag:<t> or /#<t>",
            label_style,
        ),
        ("", text_style),
        ("Press ?, Esc, or Enter to return to asset list", dim_style),
    ];

    let lines: Vec<Line<'static>> = rows
        .into_iter()
        .take(area.height as usize)
        .map(|(text, style)| {
            Line::from(vec![
                Span::raw("  "),
                Span::styled(truncate_to_width(text, max_width), style),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn group_line(label: &str, width: u16) -> Line<'static> {
    let content = format!(
        "  # {}",
        truncate_to_width(label, width.saturating_sub(4) as usize)
    );
    Line::from(Span::styled(
        content,
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    ))
}

fn draw_empty_assets(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let message = if app.query.is_empty() {
        "No assets configured".to_string()
    } else {
        format!("No assets match \"{}\"", app.query)
    };
    let content = truncate_to_width(&message, area.width.saturating_sub(4) as usize);
    let line = Line::from(vec![
        Span::raw("  "),
        Span::styled(content, Style::default().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn health_badge(asset: &Asset) -> (String, Color) {
    match asset.health.status.as_str() {
        "healthy" => match asset.health.latency_ms {
            Some(ms) if ms < 120 => (format!("{ms}ms"), Color::Green),
            Some(ms) => (format!("{ms}ms"), Color::Yellow),
            None => ("ok".to_string(), Color::Green),
        },
        "failed" => ("ERR".to_string(), Color::Red),
        _ => (String::new(), Color::DarkGray),
    }
}

fn asset_lines(asset: &Asset, selected: bool, width: u16) -> (Line<'static>, Line<'static>) {
    let marker = if selected { "▸" } else { " " };
    let credential = if asset.credential_id.is_some() {
        "managed"
    } else {
        "proxy-only"
    };
    let (health_text, health_color) = health_badge(asset);
    let addr = format!("{}:{}", asset.hostname, asset.port);
    let tags = if asset.tags.is_empty() {
        String::new()
    } else {
        format!("[{}]", asset.tags.join("]["))
    };

    let bg = if selected {
        Style::default().bg(Color::DarkGray)
    } else {
        Style::default()
    };

    // Line 1: "  ▸ name               14ms managed"
    let line1_width = width as usize;
    let prefix_width = 4;
    let right_margin = 2;
    let max_right = line1_width
        .saturating_sub(prefix_width)
        .saturating_sub(right_margin);
    let cred_str = truncate_to_width(credential, max_right);
    let cred_width = display_width(&cred_str);
    let (health_str, health_sep) =
        if !health_text.is_empty() && cred_width + 2 + display_width(&health_text) <= max_right {
            (health_text, "  ")
        } else {
            (String::new(), "")
        };
    let right_width = display_width(&health_str) + health_sep.len() + cred_width + right_margin;
    let display_label = asset
        .display_name
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(|label| format!("{} ({label})", asset.name))
        .unwrap_or_else(|| asset.name.clone());
    let name = truncate_to_width(
        &display_label,
        line1_width.saturating_sub(prefix_width + right_width),
    );
    let gap1 = line1_width.saturating_sub(prefix_width + display_width(&name) + right_width);

    let marker_style = if selected {
        bg.fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let name_style = if selected {
        bg.fg(Color::White).add_modifier(Modifier::BOLD)
    } else {
        bg.add_modifier(Modifier::BOLD)
    };
    let cred_style = bg;

    let mut line1_spans = vec![
        Span::styled("  ", bg),
        Span::styled(marker, marker_style),
        Span::styled(" ", bg),
        Span::styled(name, name_style),
        Span::styled(" ".repeat(gap1), bg),
    ];
    if !health_str.is_empty() {
        line1_spans.push(Span::styled(health_str, bg.fg(health_color)));
        line1_spans.push(Span::styled(health_sep, bg));
    }
    line1_spans.push(Span::styled(cred_str, cred_style));
    line1_spans.push(Span::styled("  ", bg));
    let line1 = Line::from(line1_spans);

    // Line 2: "    host:port                     [tags]"
    let line2_width = width as usize;
    let right = truncate_to_width(
        &tags,
        line2_width
            .saturating_sub(prefix_width)
            .saturating_sub(right_margin),
    );
    let right_width = display_width(&right) + right_margin;
    let addr = truncate_to_width(
        &addr,
        line2_width.saturating_sub(prefix_width + right_width),
    );
    let gap2 = line2_width.saturating_sub(prefix_width + display_width(&addr) + right_width);

    let addr_style = if selected {
        bg.fg(Color::White)
    } else {
        bg.fg(Color::DarkGray)
    };
    let tags_style = bg.fg(Color::Blue);

    let line2 = Line::from(vec![
        Span::styled("    ", bg),
        Span::styled(addr, addr_style),
        Span::styled(" ".repeat(gap2), bg),
        Span::styled(right, tags_style),
        Span::styled("  ", bg),
    ]);

    (line1, line2)
}

fn draw_help(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let key_style = Style::default().fg(Color::Cyan);
    let desc_style = Style::default().fg(Color::DarkGray);

    if app.show_help {
        let line = Line::from(vec![
            Span::raw("  "),
            Span::styled("? / Esc / Enter", key_style),
            Span::styled(" close  ", desc_style),
            Span::styled("q", key_style),
            Span::styled(" quit", desc_style),
        ]);
        frame.render_widget(Paragraph::new(line), area);
        return;
    }

    let mut spans = vec![
        Span::raw("  "),
        Span::styled("Enter", key_style),
        Span::styled(" connect  ", desc_style),
        Span::styled("/", key_style),
        Span::styled(" search  ", desc_style),
        Span::styled("↑↓", key_style),
        Span::styled(" select  ", desc_style),
    ];
    if !app.searching {
        spans.push(Span::styled("f", key_style));
        spans.push(Span::styled(" refresh  ", desc_style));
        spans.push(Span::styled("r", key_style));
        spans.push(Span::styled(" probe  ", desc_style));
        spans.push(Span::styled("?", key_style));
        spans.push(Span::styled(" help  ", desc_style));
    }
    if app.searching {
        spans.push(Span::styled("Esc", key_style));
        spans.push(Span::styled(" close  ", desc_style));
    }
    if app.searching || !app.query.is_empty() {
        spans.push(Span::styled("Ctrl+C", key_style));
        spans.push(Span::styled(" clear  ", desc_style));
    }
    spans.push(Span::styled("q", key_style));
    spans.push(Span::styled(" quit", desc_style));

    let line = Line::from(spans);
    frame.render_widget(Paragraph::new(line), area);
}

fn last_visible_asset_index(
    grouped: &[AssetListItem],
    start_idx: usize,
    available_lines: usize,
) -> Option<usize> {
    if available_lines == 0 {
        return None;
    }

    let mut asset_idx = 0usize;
    let mut active_group = "";
    let mut rendered_group = "";
    let mut used_lines = 0usize;
    let mut last_fit = None;

    for item in grouped {
        match item {
            AssetListItem::Group(label) => {
                active_group = label.as_str();
            }
            AssetListItem::Asset(_) => {
                let actual_idx = asset_idx;
                asset_idx += 1;
                if actual_idx < start_idx {
                    continue;
                }
                if available_lines < 3 {
                    let per_asset = available_lines.min(2);
                    if last_fit.is_some() && used_lines + per_asset > available_lines {
                        break;
                    }
                    used_lines += per_asset;
                    last_fit = Some(actual_idx);
                    if used_lines >= available_lines {
                        break;
                    }
                } else {
                    let needs_header = last_fit.is_none() || active_group != rendered_group;
                    let needed = if needs_header { 3 } else { 2 };
                    if used_lines + needed > available_lines {
                        break;
                    }
                    used_lines += needed;
                    rendered_group = active_group;
                    last_fit = Some(actual_idx);
                }
            }
        }
    }

    last_fit
}

fn compute_scroll_offset(
    grouped: &[AssetListItem],
    total_assets: usize,
    selected: usize,
    available_lines: usize,
) -> usize {
    if total_assets == 0 || available_lines == 0 {
        return 0;
    }
    let selected = selected.min(total_assets - 1);
    let mut offset = selected.saturating_sub(available_lines / 2);
    while offset < selected {
        if last_visible_asset_index(grouped, offset, available_lines)
            .is_some_and(|last| last >= selected)
        {
            break;
        }
        offset += 1;
    }
    offset
}

fn truncate_to_width(value: &str, max_width: usize) -> String {
    if display_width(value) <= max_width {
        return value.to_string();
    }
    if max_width == 0 {
        return String::new();
    }
    if max_width == 1 {
        return "…".to_string();
    }

    let mut output = String::new();
    let mut width = 0usize;
    for ch in value.chars() {
        let mut buf = [0; 4];
        let ch_width = display_width(ch.encode_utf8(&mut buf));
        if width + ch_width > max_width - 1 {
            break;
        }
        output.push(ch);
        width += ch_width;
    }
    output.push('…');
    output
}

fn display_width(value: &str) -> usize {
    Span::raw(value).width()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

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

    fn buffer_text(app: &TuiApp, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn active_filter_remains_visible_after_search_closes() {
        let mut app = TuiApp::new(vec![asset("web-prod-01"), asset("db-prod-01")]);
        app.query = "web".to_string();
        app.searching = false;

        let output = buffer_text(&app, 80, 12);

        assert!(output.contains("filter"));
        assert!(output.contains("web"));
    }

    #[test]
    fn empty_filtered_list_explains_that_no_assets_match() {
        let mut app = TuiApp::new(vec![asset("web-prod-01")]);
        app.query = "missing".to_string();

        let output = buffer_text(&app, 80, 12);

        assert!(output.contains("No assets match"));
        assert!(output.contains("missing"));
    }

    #[test]
    fn asset_lines_fit_within_available_width() {
        let mut long = asset("very-long-production-hostname-that-would-overlap-status");
        long.hostname = "very-long-hostname-for-a-private-network.example.internal".to_string();
        long.tags = vec![
            "production".to_string(),
            "critical".to_string(),
            "database".to_string(),
        ];
        long.credential_id = Some("managed".to_string());

        let (line1, line2) = asset_lines(&long, true, 40);

        assert!(line1.width() <= 40, "line1 width was {}", line1.width());
        assert!(line2.width() <= 40, "line2 width was {}", line2.width());
    }

    #[test]
    fn long_search_query_fits_status_line_width() {
        let mut app = TuiApp::new(vec![asset("web-prod-01")]);
        app.searching = true;
        app.query = "very-long-query-that-should-not-overflow-the-status-row".to_string();

        let output = buffer_text(&app, 40, 12);

        assert!(output.contains("very-long-query-that"));
        assert!(output.contains("…"));
    }

    #[test]
    fn list_shows_scroll_position_when_not_all_assets_fit() {
        let mut app = TuiApp::new((0..8).map(|idx| asset(&format!("asset-{idx}"))).collect());
        app.selected = 6;

        let output = buffer_text(&app, 80, 10);

        assert!(output.contains("7/8"));
    }

    #[test]
    fn grouped_headers_account_for_line_height_without_orphan_bottom_group_and_scroll_to_end() {
        let mut assets = vec![tagged_asset("openwrt", &["openwrt"])];
        for idx in 1..=7 {
            assets.push(tagged_asset(&format!("proxy-{idx}"), &["proxy"]));
        }
        for idx in 1..=3 {
            assets.push(tagged_asset(&format!("pve-{idx}"), &["pve"]));
        }
        assets.push(asset("untagged-1"));
        assets.push(asset("untagged-2"));
        assert_eq!(assets.len(), 13);

        // 30-row terminal -> 26-row list area: 3 group headers (3) + 11 assets (22) = 25 rows.
        // Only 1 row remains, so `untagged` must not render as an orphan header, and header
        // must indicate `1/13` because the 2 untagged assets overflow.
        let mut app = TuiApp::new(assets);
        let top_output = buffer_text(&app, 100, 30);
        assert!(top_output.contains("13 assets  1/13"));
        assert!(!top_output.contains("untagged"));
        assert!(top_output.contains("f refresh"));

        // Selecting the 12th and 13th assets must scroll `untagged` and both assets into view.
        app.selected = 11;
        let mid_output = buffer_text(&app, 100, 30);
        assert!(mid_output.contains("13 assets  12/13"));
        assert!(mid_output.contains("untagged"));
        assert!(mid_output.contains("▸ untagged-1"));

        app.selected = 12;
        let bottom_output = buffer_text(&app, 100, 30);
        assert!(bottom_output.contains("13 assets  13/13"));
        assert!(bottom_output.contains("untagged-1"));
        assert!(bottom_output.contains("▸ untagged-2"));
    }

    #[test]
    fn help_reflects_search_and_filter_state() {
        let mut app = TuiApp::new(vec![asset("web-prod-01")]);
        app.searching = true;
        app.query = "web".to_string();

        let output = buffer_text(&app, 80, 12);

        assert!(output.contains("Esc"));
        assert!(output.contains("close"));
        assert!(output.contains("Ctrl+C"));
        assert!(output.contains("clear"));
        assert!(!output.contains("refresh"));
    }

    #[test]
    fn group_header_uses_hash_prefix_to_distinguish_from_same_named_asset() {
        let mut item = tagged_asset("openwrt", &["openwrt"]);
        item.credential_id = Some("cred-1".to_string());
        let app = TuiApp::new(vec![item]);

        let output = buffer_text(&app, 80, 12);

        assert!(output.contains("  # openwrt"));
        assert!(output.contains("▸ openwrt"));
    }

    #[test]
    fn help_panel_shows_direct_list_proxyjump_and_fits_narrow_terminal() {
        let mut app = TuiApp::new(vec![asset("web-prod-01")]);
        let normal = buffer_text(&app, 80, 24);
        assert!(normal.contains("? help"));

        app.show_help = true;
        let help = buffer_text(&app, 80, 24);
        assert!(help.contains("Direct Connect"));
        assert!(help.contains("ssh -t -p <port> <user>@<host> <asset>"));
        assert!(help.contains("list [--plain | --json]"));
        assert!(help.contains("ssh -J <user>@<host>:<port>"));
        assert!(help.contains("? / Esc / Enter close"));

        let narrow = buffer_text(&app, 40, 12);
        for line in narrow.lines() {
            assert!(line.chars().count() <= 40, "line too wide: {line}");
        }
    }
}
