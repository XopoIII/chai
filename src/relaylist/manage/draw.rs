//! Rendering the relay manager screen.

use std::fmt::Write as _;
use std::io::Write as _;

use crate::theme::Role;
use crate::ui::{Screen, Style};

use super::{Manager, Mode};

impl Manager {
    pub(super) fn draw(&self, style: &Style) {
        let mut out = String::new();
        self.draw_header(style, &mut out);
        self.draw_relays(style, &mut out);
        self.draw_extras(style, &mut out);
        self.draw_probe(style, &mut out);
        self.draw_mode(style, &mut out);
        self.draw_message(style, &mut out);
        out.push('\n');
        let hint = match &self.mode {
            Mode::View => {
                "up/down move · enter/c check · e edit · d delete · a add · esc/left back"
            }
            Mode::Input { .. } => "type an address · arrows move · enter save · esc cancel",
            Mode::ConfirmDelete { .. } => "y delete · n cancel",
        };
        let _ = writeln!(out, "  {}", style.paint(Role::Muted, false, hint));
        Screen::clear();
        print!("{out}");
        let _ = std::io::stdout().flush();
    }

    fn draw_header(&self, style: &Style, out: &mut String) {
        let state = if !self.installed {
            "service: not installed"
        } else if self.active {
            "service: running"
        } else {
            "service: installed, not running"
        };
        let _ = writeln!(
            out,
            "  {}  {}",
            style.paint(Role::Accent, true, "RELAYS"),
            style.paint(Role::Muted, false, state)
        );
        let path = format!("config: {}", self.path.display());
        let _ = writeln!(out, "  {}\n", style.paint(Role::Muted, false, &path));
    }

    fn draw_relays(&self, style: &Style, out: &mut String) {
        let pointer = if style.animated() { "\u{25b8}" } else { ">" };
        let _ = writeln!(
            out,
            "  {}\n",
            style.paint(Role::Muted, false, "CONFIGURED RELAYS")
        );
        if self.relays.is_empty() {
            let _ = writeln!(
                out,
                "    {}\n",
                style.paint(
                    Role::Muted,
                    false,
                    "none configured; press a to add a public IPv4 address"
                )
            );
            return;
        }
        for (index, address) in self.relays.iter().enumerate() {
            let detail = self.describe(address);
            let role = self.detail_role(address);
            let row = if index == self.selected {
                let mut line = format!("  {pointer} {address:<18} {detail}");
                let width = style.width().saturating_sub(1);
                let used = line.chars().count();
                if used < width {
                    line.push_str(&" ".repeat(width - used));
                }
                style.paint_selected(&line)
            } else {
                format!(
                    "    {} {}",
                    style.paint(Role::Strong, true, &format!("{address:<18}")),
                    style.paint(role, false, &detail)
                )
            };
            out.push_str(&row);
            out.push('\n');
        }
        out.push('\n');
    }

    fn draw_extras(&self, style: &Style, out: &mut String) {
        if self.extras.is_empty() {
            return;
        }
        let _ = writeln!(
            out,
            "  {}\n",
            style.paint(
                Role::Muted,
                false,
                "OTHER CANDIDATES (read-only, from relay_list or Smart DNS)"
            )
        );
        for address in &self.extras {
            let detail = self.describe(address);
            let role = self.detail_role(address);
            let _ = writeln!(
                out,
                "    {} {}",
                style.paint(Role::Text, false, &format!("{address:<18}")),
                style.paint(role, false, &detail)
            );
        }
        out.push('\n');
    }

    fn draw_probe(&self, style: &Style, out: &mut String) {
        let Some(report) = &self.probe else {
            return;
        };
        let unicode = style.animated();
        let _ = writeln!(
            out,
            "  {}\n",
            style.paint(Role::Muted, false, &format!("CHECK {}", report.address))
        );
        for (group, ok, detail) in &report.rows {
            let (mark, role) = match (unicode, ok) {
                (true, true) => ("\u{2713}", Role::Ok),
                (true, false) => ("\u{2717}", Role::Warn),
                (false, true) => ("ok", Role::Ok),
                (false, false) => ("!!", Role::Warn),
            };
            let _ = writeln!(
                out,
                "    {} {} {}",
                style.paint(role, true, mark),
                style.paint(Role::Strong, true, &format!("{group:<12}")),
                style.paint(role, false, detail)
            );
        }
        out.push('\n');
    }

    fn draw_mode(&self, style: &Style, out: &mut String) {
        match &self.mode {
            Mode::View => {}
            Mode::Input {
                slot,
                text,
                cursor,
                error,
            } => {
                let _ = writeln!(
                    out,
                    "\n  {}",
                    style.paint(
                        Role::Accent,
                        true,
                        if slot.is_some() {
                            "EDIT RELAY"
                        } else {
                            "ADD RELAY"
                        }
                    )
                );
                let (before, after) = text.split_at((*cursor).min(text.len()));
                let _ = writeln!(
                    out,
                    "    address  {} {}{}{}",
                    style.paint(Role::Muted, false, ">"),
                    style.paint(Role::Strong, true, before),
                    style.paint(Role::Accent, true, "|"),
                    style.paint(Role::Strong, true, after)
                );
                let _ = writeln!(
                    out,
                    "    {}",
                    style.paint(
                        Role::Muted,
                        false,
                        "public IPv4 address; TCP port 443 is used automatically"
                    )
                );
                if let Some(message) = error {
                    let _ = writeln!(out, "    {}", style.paint(Role::Err, false, message));
                }
                let _ = writeln!(
                    out,
                    "    {}\n",
                    style.paint(Role::Muted, false, "enter save · esc cancel")
                );
            }
            Mode::ConfirmDelete { index } => {
                let address = self.relays.get(*index).map_or("", String::as_str);
                let _ = writeln!(out, "\n  {}", style.paint(Role::Warn, true, "DELETE RELAY"));
                let _ = writeln!(
                    out,
                    "    Remove {} from the config?",
                    style.paint(Role::Strong, true, address)
                );
                if self.relays.len() == 1 && !self.smart_dns {
                    let _ = writeln!(
                        out,
                        "    {}",
                        style.paint(
                            Role::Warn,
                            false,
                            "this is the last relay and smart_dns = no: no relay will remain"
                        )
                    );
                }
                let _ = writeln!(
                    out,
                    "    {}\n",
                    style.paint(Role::Muted, false, "[y] delete · [n] cancel")
                );
            }
        }
    }

    fn draw_message(&self, style: &Style, out: &mut String) {
        let Some((kind, text)) = &self.message else {
            return;
        };
        let (mark, role) = match kind {
            'o' => ("\u{2713}", Role::Ok),
            '!' => ("!", Role::Warn),
            'x' => ("\u{2717}", Role::Err),
            _ => ("\u{b7}", Role::Muted),
        };
        let mark = if style.animated() { mark } else { "*" };
        let _ = writeln!(
            out,
            "\n  {} {}",
            style.paint(role, true, mark),
            style.paint(role, false, text)
        );
    }

    fn describe(&self, address: &str) -> String {
        if let Some((seconds, reason)) = self.aside.get(address) {
            return format!(
                "set aside for {} min · {reason}",
                seconds.div_ceil(60).max(1)
            );
        }
        self.stats
            .get(address)
            .cloned()
            .unwrap_or_else(|| "not checked yet".to_owned())
    }

    fn detail_role(&self, address: &str) -> Role {
        if self.aside.contains_key(address) {
            return Role::Warn;
        }
        match self.stats.get(address) {
            None => Role::Muted,
            Some(stats) if stats.contains("0 fail") => Role::Ok,
            Some(_) => Role::Warn,
        }
    }
}
