use crate::app::App;
use lilas_proto::theme;
use lilas_proto::{BridgeCmd, CheckStatus};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Gauge, List, ListItem, Paragraph, Sparkline, Tabs, Wrap};
use ratatui::Frame;

fn c(rgb: (u8, u8, u8)) -> Color {
    Color::Rgb(rgb.0, rgb.1, rgb.2)
}

pub fn render(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let root = Block::default().style(Style::default().bg(c(theme::BG)).fg(c(theme::TEXT)));
    f.render_widget(root, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(2),
        ])
        .split(area);

    render_header(f, app, chunks[0]);
    match app.active_tab {
        0 => render_sec_tab(f, app, chunks[1]),
        1 => render_bridge_tab(f, app, chunks[1]),
        2 => render_mesh_tab(f, app, chunks[1]),
        _ => render_obd_tab(f, app, chunks[1]),
    }
    render_footer(f, app, chunks[2]);
}

fn render_header(f: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(44),
            Constraint::Length(14),
            Constraint::Length(28),
        ])
        .split(area);

    let titles = vec![
        Line::from(" [1] SEC LAB "),
        Line::from(" [2] BRIDGE "),
        Line::from(" [3] MALLA "),
        Line::from(" [4] OBD/MOTO "),
    ];
    let tabs = Tabs::new(titles)
        .select(app.active_tab)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(c(theme::LILAC)))
                .title(format!(" lilas-deck v{} · Vrubel ", env!("CARGO_PKG_VERSION"))),
        )
        .style(Style::default().fg(c(theme::MUTED)))
        .highlight_style(
            Style::default()
                .fg(c(theme::BG))
                .bg(c(theme::LILAC))
                .add_modifier(Modifier::BOLD),
        );
    f.render_widget(tabs, cols[0]);

    let bat_color = match app.local_health.battery_pct {
        Some(p) if p <= 15 => c(theme::ERR),
        Some(p) if p <= 35 => c(theme::WARN),
        Some(_) => c(theme::OK),
        None => c(theme::MUTED),
    };
    let bat = Paragraph::new(Line::from(Span::styled(
        format!(" {} ", app.local_health.battery_badge()),
        Style::default().fg(bat_color).add_modifier(Modifier::BOLD),
    )))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(bat_color))
            .title(" Pila "),
    );
    f.render_widget(bat, cols[1]);

    let badge_color = if app.connected {
        if app.link_mode.contains("LAN") {
            c(theme::OK)
        } else {
            c(theme::CYAN)
        }
    } else {
        c(theme::ERR)
    };
    let rec = app
        .last_frame
        .as_ref()
        .map(|fr| if fr.recording { " ● REC" } else { "" })
        .unwrap_or("");
    let badge = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" {} ", app.link_mode),
            Style::default().fg(badge_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(rec, Style::default().fg(c(theme::ERR)).add_modifier(Modifier::BOLD)),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(badge_color))
            .title(" Enlace "),
    );
    f.render_widget(badge, cols[2]);
}

fn render_sec_tab(f: &mut Frame, app: &mut App, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(6)])
        .split(area);
    app.sec_view_height = rows[1].height.saturating_sub(2).max(6);

    let bar_line = if app.editing_target {
        Line::from(vec![
            Span::styled(
                " Editar objetivo (Enter=OK, Esc=cancelar): ",
                Style::default().fg(c(theme::WARN)).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{}▏", app.target_input),
                Style::default().fg(c(theme::CYAN)).add_modifier(Modifier::BOLD),
            ),
        ])
    } else {
        Line::from(vec![
            Span::raw(" Tool [t]: "),
            Span::styled(
                app.sec_tool_name(),
                Style::default().fg(c(theme::LILAC)).add_modifier(Modifier::BOLD),
            ),
            Span::raw("  |  Objetivo [o /]: "),
            Span::styled(
                &app.sec_target,
                Style::default().fg(c(theme::OK)).add_modifier(Modifier::BOLD),
            ),
            Span::raw("  |  [s] Ejecutar  [K] Detener  [w] .md  [W] Obsidian  [c] Limpiar"),
        ])
    };

    let border_col = if app.editing_target {
        c(theme::WARN)
    } else {
        c(theme::LILAC)
    };
    let bar = Paragraph::new(bar_line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_col))
            .title(" Sec Lab Runner (9 herramientas Kali en lena -> lab Tailscale) "),
    );
    f.render_widget(bar, rows[0]);

    let text: Vec<Line> = app
        .sec_logs
        .iter()
        .map(|s| {
            if s.contains(">>>") || s.contains("<<<") {
                Line::from(Span::styled(s.as_str(), Style::default().fg(c(theme::CYAN))))
            } else if s.contains("[err]") || s.contains("Error") || s.contains("rechazado") {
                Line::from(Span::styled(s.as_str(), Style::default().fg(c(theme::ERR))))
            } else if s.contains("open") || s.contains("200") || s.contains("Status: 200") {
                Line::from(Span::styled(s.as_str(), Style::default().fg(c(theme::OK))))
            } else {
                Line::from(s.as_str())
            }
        })
        .collect();
    let logs = Paragraph::new(text)
        .scroll((app.sec_scroll, 0))
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(c(theme::BORDER)))
                .title(" Salida en vivo (stdout + stderr desde lena | i/k scroll) "),
        );
    f.render_widget(logs, rows[1]);
}

fn render_bridge_tab(f: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(6)])
        .split(area);

    let (auto_txt, auto_col) = if app.bridge_auto_exec {
        ("ON", c(theme::OK))
    } else {
        ("OFF", c(theme::WARN))
    };
    let bar = Paragraph::new(Line::from(vec![
        Span::raw(" Auto-Exec [a]: "),
        Span::styled(auto_txt, Style::default().fg(auto_col).add_modifier(Modifier::BOLD)),
        Span::raw("  |  [v] Clip alice->lena  |  [u] mpv video (clip)  |  [m] mpv audio (clip)  |  [Enter] Re-ejecutar"),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(c(theme::CYAN)))
            .title(" Bridge & Media Activo (lena <-> alice sin SSH) "),
    );
    f.render_widget(bar, rows[0]);

    let mut items: Vec<ListItem> = app
        .bridge_history
        .iter()
        .enumerate()
        .map(|(idx, (cmd, res))| {
            let label = match cmd {
                BridgeCmd::PlayVideo { url } => format!("[VIDEO] {url}"),
                BridgeCmd::PlayAudio { url } => format!("[AUDIO] {url}"),
                BridgeCmd::OpenPdf { path } => format!("[PDF]   {path}"),
                BridgeCmd::Clipboard { text } => {
                    let preview: String = text.chars().take(48).collect();
                    format!("[CLIP]  {preview}")
                }
            };
            let prefix = if idx == app.bridge_selected { "▶ " } else { "  " };
            let style = if idx == app.bridge_selected {
                Style::default()
                    .fg(c(theme::LILAC))
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(c(theme::TEXT))
            };
            ListItem::new(Line::from(vec![
                Span::styled(format!("{prefix}{label}  ->  "), style),
                Span::styled(res.as_str(), Style::default().fg(c(theme::MUTED))),
            ]))
        })
        .collect();

    if items.is_empty() {
        items.push(ListItem::new(Span::styled(
            "  Sin eventos aun. En lena usa: alice-play <url> | alice-audio <url> | alice-pdf <pdf> | alice-clip",
            Style::default().fg(c(theme::MUTED)),
        )));
    }
    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(c(theme::BORDER)))
            .title(" Historial de puente (i/k seleccionar) "),
    );
    f.render_widget(list, rows[1]);
}

fn render_mesh_tab(f: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(10), Constraint::Min(7)])
        .split(area);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(rows[0]);

    let lh = &app.local_health;
    let local_lines = vec![
        Line::from(Span::styled(
            format!("Nodo Local ({})", lh.hostname),
            Style::default().fg(c(theme::LILAC)).add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("  Bateria  : {} ({})", lh.battery_badge(), if lh.battery_status.is_empty() { "N/D" } else { &lh.battery_status })),
        Line::from(format!("  RAM      : {} / {} MiB", lh.mem_used_mb, lh.mem_total_mb)),
        Line::from(format!("  Carga 1m : {:.2}", lh.load_1m)),
        Line::from("  Obsidian : Super+o (nvim en lab-host)"),
    ];
    let local_card = Paragraph::new(local_lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(c(theme::LILAC)))
                .title(" alice (local) "),
        );
    f.render_widget(local_card, cols[0]);

    let mut rem_lines = vec![
        Line::from(Span::styled(
            "Nodo Remoto (lena)",
            Style::default().fg(c(theme::CYAN)).add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("  Daemon   : {}", app.peer_addr)),
        Line::from(format!("  Enlace   : {}", app.link_mode)),
    ];
    if let Some(ref fr) = app.last_frame {
        let n = &fr.node;
        rem_lines.push(Line::from(format!(
            "  RAM      : {} / {} MiB  |  Carga: {:.2}",
            n.mem_used_mb, n.mem_total_mb, n.load_1m
        )));
        rem_lines.push(Line::from(format!(
            "  Bateria  : {}  |  Temp: {}",
            n.battery_pct.map(|b| format!("{b}%")).unwrap_or_else(|| "N/D".into()),
            n.temp_c.map(|t| format!("{t:.1} °C")).unwrap_or_else(|| "N/D".into())
        )));
    } else {
        rem_lines.push(Line::from("  Esperando tramas desde lilas-daemon..."));
    }
    let rem_card = Paragraph::new(rem_lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(c(theme::CYAN)))
                .title(" lena (remoto) "),
        );
    f.render_widget(rem_card, cols[1]);

    let lab_items: Vec<ListItem> = app
        .lab_ports
        .iter()
        .map(|(port, name, latency)| {
            let (tag, col) = match latency {
                Some(ms) => (format!("[UP {:>3}ms]", ms), c(theme::OK)),
                None => ("[DOWN/N/D]".into(), c(theme::WARN)),
            };
            ListItem::new(Line::from(vec![
                Span::styled(format!(" {tag} "), Style::default().fg(col).add_modifier(Modifier::BOLD)),
                Span::styled(format!("127.0.0.1:{port} "), Style::default().fg(c(theme::CYAN))),
                Span::raw(*name),
            ]))
        })
        .collect();
    let lab_list = List::new(lab_items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(c(theme::BORDER)))
            .title(" Servicios lab-host Sec Lab (Tailscale-only | pulsa [l] para sondear) "),
    );
    f.render_widget(lab_list, rows[1]);
}

fn render_obd_tab(f: &mut Frame, app: &App, area: Rect) {
    let Some(ref frame) = app.last_frame else {
        let p = Paragraph::new(
            "Esperando tramas de telemetria desde lilas-daemon...\n\nAsegurate de ejecutar lilas-on en lena.",
        )
        .block(Block::default().borders(Borders::ALL).title(" Telemetria OBD-II / Moto "));
        f.render_widget(p, area);
        return;
    };

    if let Some(ref moto) = frame.moto {
        render_moto_panel(f, app, moto, &frame.source, area);
        return;
    }

    let Some(ref obd) = frame.obd else {
        return;
    };

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5),
            Constraint::Length(7),
            Constraint::Min(6),
        ])
        .split(area);

    let top = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(34),
            Constraint::Percentage(26),
            Constraint::Percentage(40),
        ])
        .split(rows[0]);

    let rpm_ratio = (obd.rpm / 7000.0).clamp(0.0, 1.0) as f64;
    let rpm_gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(c(theme::LILAC)))
                .title(format!(" RPM ({}) ", frame.source)),
        )
        .gauge_style(Style::default().fg(c(theme::LILAC)).bg(c(theme::SURFACE)))
        .ratio(rpm_ratio)
        .label(format!("{:.0} RPM", obd.rpm));
    f.render_widget(rpm_gauge, top[0]);

    let spd_ratio = (obd.speed_kmh as f64 / 200.0).clamp(0.0, 1.0);
    let spd_gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(c(theme::CYAN)))
                .title(" Velocidad "),
        )
        .gauge_style(Style::default().fg(c(theme::CYAN)).bg(c(theme::SURFACE)))
        .ratio(spd_ratio)
        .label(format!("{} km/h", obd.speed_kmh));
    f.render_widget(spd_gauge, top[1]);

    let ltft_col = if obd.ltft_pct.abs() > 10.0 {
        c(theme::ERR)
    } else if obd.ltft_pct.abs() > 7.0 {
        c(theme::WARN)
    } else {
        c(theme::OK)
    };
    let cards = Paragraph::new(vec![
        Line::from(vec![
            Span::raw(" ECT: "),
            Span::styled(
                format!("{} °C", obd.ect_c),
                Style::default().fg(c(theme::WARN)).add_modifier(Modifier::BOLD),
            ),
            Span::raw("   Vbat: "),
            Span::styled(
                format!("{:.1} V", obd.voltage_v),
                Style::default().fg(c(theme::OK)).add_modifier(Modifier::BOLD),
            ),
            Span::raw("   MAF: "),
            Span::styled(format!("{:.1} g/s", obd.maf_gps), Style::default().fg(c(theme::CYAN))),
        ]),
        Line::from(vec![
            Span::raw(" STFT: "),
            Span::styled(format!("{:+.1}%", obd.stft_pct), Style::default().fg(c(theme::TEXT))),
            Span::raw("   LTFT: "),
            Span::styled(
                format!("{:+.1}%", obd.ltft_pct),
                Style::default().fg(ltft_col).add_modifier(Modifier::BOLD),
            ),
            Span::raw("   TPS: "),
            Span::styled(
                format!("{:.0}%", obd.throttle_pct),
                Style::default().fg(c(theme::PINK)),
            ),
        ]),
    ])
    .block(Block::default().borders(Borders::ALL).title(" Sensores Clave "));
    f.render_widget(cards, top[2]);

    let mid = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(rows[1]);

    let rpm_data: Vec<u64> = app.rpm_history.iter().copied().collect();
    let rpm_spark = Sparkline::default()
        .block(Block::default().borders(Borders::ALL).title(" Historial RPM "))
        .style(Style::default().fg(c(theme::LILAC)))
        .data(&rpm_data);
    f.render_widget(rpm_spark, mid[0]);

    let ltft_data: Vec<u64> = app.ltft_history.iter().copied().collect();
    let ltft_spark = Sparkline::default()
        .block(Block::default().borders(Borders::ALL).title(" Tendencia LTFT (centro=0%) "))
        .style(Style::default().fg(ltft_col))
        .max(100)
        .data(&ltft_data);
    f.render_widget(ltft_spark, mid[1]);

    let bot = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(rows[2]);

    let chk_items: Vec<ListItem> = frame
        .checklist
        .iter()
        .map(|it| {
            let (tag, col) = match it.status {
                CheckStatus::Ok => ("[OK]  ", c(theme::OK)),
                CheckStatus::Warn => ("[WARN]", c(theme::WARN)),
                CheckStatus::Fail => ("[FAIL]", c(theme::ERR)),
            };
            ListItem::new(Line::from(vec![
                Span::styled(tag, Style::default().fg(col).add_modifier(Modifier::BOLD)),
                Span::raw(format!(" {}: {}", it.label, it.detail)),
            ]))
        })
        .collect();
    let chk_list =
        List::new(chk_items).block(Block::default().borders(Borders::ALL).title(" Checklist Pre-Compra "));
    f.render_widget(chk_list, bot[0]);

    let mut dtc_items: Vec<ListItem> = obd
        .dtcs
        .iter()
        .map(|d| {
            let tag = if d.pending { "PEND" } else { "ACT " };
            let col = if d.pending { c(theme::WARN) } else { c(theme::ERR) };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("[{tag}] {} ", d.code),
                    Style::default().fg(col).add_modifier(Modifier::BOLD),
                ),
                Span::raw(d.description.clone()),
            ]))
        })
        .collect();
    if dtc_items.is_empty() {
        dtc_items.push(ListItem::new(Span::styled(
            "Sin codigos DTC activos ni pendientes.",
            Style::default().fg(c(theme::OK)),
        )));
    }
    let dtc_list = List::new(dtc_items).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Codigos DTC (d: leer | p: perfil | r: grabar | x: .md) "),
    );
    f.render_widget(dtc_list, bot[1]);
}

fn render_moto_panel(
    f: &mut Frame,
    app: &App,
    moto: &lilas_proto::MotoSnapshot,
    source: &str,
    area: Rect,
) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(6), Constraint::Length(6), Constraint::Min(5)])
        .split(area);

    let rpm_ratio = (moto.rpm as f64 / 9500.0).clamp(0.0, 1.0);
    let rpm_bar = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(c(theme::PINK)))
                .title(format!(" VENTO BLAST 125 · RPM ({source}) ")),
        )
        .gauge_style(Style::default().fg(c(theme::PINK)).bg(c(theme::SURFACE)))
        .ratio(rpm_ratio)
        .label(format!("{} RPM", moto.rpm));
    f.render_widget(rpm_bar, rows[0]);

    let info = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                format!("  VELOCIDAD: {} km/h   ", moto.speed_kmh),
                Style::default().fg(c(theme::CYAN)).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("ESTATOR: {:.1} V   ", moto.voltage_v),
                Style::default().fg(c(theme::OK)).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("CULATA: {} °C", moto.head_temp_c),
                Style::default().fg(c(theme::WARN)).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::raw("  TESTIGOS: "),
            Span::styled(
                if moto.neutral { "[ NEUTRO ] " } else { "  neutro   " },
                Style::default().fg(if moto.neutral { c(theme::OK) } else { c(theme::MUTED) }),
            ),
            Span::styled(
                if moto.left_signal { "[ <- IZQ ] " } else { "  <- izq   " },
                Style::default().fg(if moto.left_signal { c(theme::WARN) } else { c(theme::MUTED) }),
            ),
            Span::styled(
                if moto.right_signal { "[ DER -> ] " } else { "  der ->   " },
                Style::default().fg(if moto.right_signal { c(theme::WARN) } else { c(theme::MUTED) }),
            ),
            Span::styled(
                if moto.high_beam { "[ ALTA ]" } else { "  alta  " },
                Style::default().fg(if moto.high_beam { c(theme::CYAN) } else { c(theme::MUTED) }),
            ),
        ]),
    ])
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Tablero Digital (ESP32 A3144 / PC817 / MAX6675) "),
    );
    f.render_widget(info, rows[1]);

    let rpm_data: Vec<u64> = app.rpm_history.iter().copied().collect();
    let spark = Sparkline::default()
        .block(Block::default().borders(Borders::ALL).title(" Curva RPM (p: cambiar perfil) "))
        .style(Style::default().fg(c(theme::LILAC)))
        .data(&rpm_data);
    f.render_widget(spark, rows[2]);
}

fn render_footer(f: &mut Frame, app: &App, area: Rect) {
    let hints = match app.active_tab {
        0 => "t:tool  o:preset  /:editar  s:ejecutar  K:detener  w:.md  W:Obsidian  c:limpiar",
        1 => "a:auto-exec  v:clip->lena  u:mpv video  m:mpv audio  Enter:re-ejecutar",
        2 => "l:sondear puertos lab lab-host  |  Super+o:Obsidian nvim",
        _ => "p:perfil  d:DTC  r:grabar .jsonl  x:exportar .md",
    };
    let p = Paragraph::new(Line::from(vec![
        Span::styled(" 1-4/Tab ", Style::default().fg(c(theme::LILAC)).add_modifier(Modifier::BOLD)),
        Span::raw(format!("{hints}  ")),
        Span::styled("q ", Style::default().fg(c(theme::ERR)).add_modifier(Modifier::BOLD)),
        Span::raw("salir  |  "),
        Span::styled(&app.status_msg, Style::default().fg(c(theme::WARN))),
    ]));
    f.render_widget(p, area);
}
