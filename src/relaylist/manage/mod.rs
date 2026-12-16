//! The interactive relay screen: view, add, edit, check and remove relays.
//!
//! The screen edits the configured `relay =` list, which is the part the
//! service reads. Cached list candidates stay visible below it as read-only
//! rows. Saving closes the full-screen view first, so elevation prompts and
//! their output happen on the normal terminal, then reopens with fresh state.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::term::keys::Key;
use crate::ui::{Screen, Style};

mod draw;

#[cfg(test)]
mod tests;

use super::{Change, parse_relay, probe};

/// What a key press asks the loop to do outside the state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    None,
    Quit,
    Probe(usize),
    Apply(Change),
}

/// One of the three screens.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Mode {
    View,
    Input {
        /// `None` adds an address; `Some(index)` edits that configured row.
        slot: Option<usize>,
        text: String,
        cursor: usize,
        error: Option<String>,
    },
    ConfirmDelete {
        index: usize,
    },
}

/// Result of checking one relay on every browser surface.
#[derive(Debug, Clone)]
struct ProbeReport {
    address: String,
    rows: Vec<(String, bool, String)>,
}

/// Everything the screen shows and edits.
#[derive(Debug)]
struct Manager {
    path: PathBuf,
    relays: Vec<String>,
    extras: Vec<String>,
    selected: usize,
    mode: Mode,
    message: Option<(char, String)>,
    probe: Option<ProbeReport>,
    stats: BTreeMap<String, String>,
    aside: BTreeMap<String, (u64, String)>,
    smart_dns: bool,
    installed: bool,
    active: bool,
    timeout: u64,
}

impl Manager {
    fn load() -> Manager {
        let config = super::active_config();
        let status = crate::service::status();
        let mut manager = Manager {
            path: super::active_path(),
            relays: Vec::new(),
            extras: Vec::new(),
            selected: 0,
            mode: Mode::View,
            message: None,
            probe: None,
            stats: BTreeMap::new(),
            aside: BTreeMap::new(),
            smart_dns: config.smart_dns,
            installed: status.installed,
            active: status.active,
            timeout: config.timeout.min(8),
        };
        manager.fill(&config);
        manager
    }

    fn reload(&mut self) {
        let config = super::active_config();
        let status = crate::service::status();
        self.path = super::active_path();
        self.relays.clone_from(&config.relays);
        self.smart_dns = config.smart_dns;
        self.installed = status.installed;
        self.active = status.active;
        self.timeout = config.timeout.min(8);
        self.mode = Mode::View;
        self.probe = None;
        self.fill(&config);
        let count = self.relays.len();
        if count == 0 {
            self.selected = 0;
        } else if self.selected >= count {
            self.selected = count - 1;
        }
    }

    fn fill(&mut self, config: &crate::config::Config) {
        let merged = super::merged(config);
        self.extras = merged
            .iter()
            .filter(|address| !config.relays.iter().any(|known| known == *address))
            .cloned()
            .collect();
        self.stats.clear();
        for address in &merged {
            if let Some(text) = crate::relaystats::describe(address) {
                self.stats.insert(address.clone(), text);
            }
        }
        self.aside = crate::quarantine::aside()
            .into_iter()
            .map(|(address, seconds, reason)| (address, (seconds, reason)))
            .collect();
    }

    fn handle(&mut self, key: Key) -> Action {
        if key == Key::CtrlC {
            return Action::Quit;
        }
        match self.mode.clone() {
            Mode::View => self.handle_view(key),
            Mode::Input {
                slot,
                text,
                cursor,
                error,
            } => self.handle_input(key, slot, text, cursor, error),
            Mode::ConfirmDelete { index } => self.handle_delete(key, index),
        }
    }

    fn handle_view(&mut self, key: Key) -> Action {
        let count = self.relays.len();
        match key {
            Key::Up if count > 0 => {
                self.selected = if self.selected == 0 {
                    count - 1
                } else {
                    self.selected - 1
                };
                self.probe = None;
                self.message = None;
                Action::None
            }
            Key::Down if count > 0 => {
                self.selected = (self.selected + 1) % count;
                self.probe = None;
                self.message = None;
                Action::None
            }
            Key::Enter | Key::Char('c' | 'C') if count > 0 => Action::Probe(self.selected),
            Key::Char('e' | 'E') if count > 0 => {
                let text = self.relays[self.selected].clone();
                let cursor = text.len();
                self.mode = Mode::Input {
                    slot: Some(self.selected),
                    text,
                    cursor,
                    error: None,
                };
                self.message = None;
                Action::None
            }
            Key::Char('a' | 'A') => {
                self.mode = Mode::Input {
                    slot: None,
                    text: String::new(),
                    cursor: 0,
                    error: None,
                };
                self.message = None;
                Action::None
            }
            Key::Char('d' | 'D') if count > 0 => {
                self.mode = Mode::ConfirmDelete {
                    index: self.selected,
                };
                self.message = None;
                Action::None
            }
            Key::Char('q' | 'Q') | Key::Escape | Key::Left => Action::Quit,
            _ => Action::None,
        }
    }

    fn handle_input(
        &mut self,
        key: Key,
        slot: Option<usize>,
        mut text: String,
        mut cursor: usize,
        mut error: Option<String>,
    ) -> Action {
        match key {
            Key::Char(character) if character.is_ascii_digit() || character == '.' => {
                if text.len() < 15 {
                    text.insert(cursor, character);
                    cursor += 1;
                }
                error = None;
            }
            Key::Char(_) => {
                error = Some("only digits and dots are allowed".to_owned());
            }
            Key::Backspace => {
                if cursor > 0 {
                    cursor -= 1;
                    text.remove(cursor);
                }
                error = None;
            }
            Key::Delete => {
                if cursor < text.len() {
                    text.remove(cursor);
                }
                error = None;
            }
            Key::Left => cursor = cursor.saturating_sub(1),
            Key::Right if cursor < text.len() => cursor += 1,
            Key::Home => cursor = 0,
            Key::End => cursor = text.len(),
            Key::Escape => {
                self.mode = Mode::View;
                return Action::None;
            }
            Key::Enter => match validate_input(&text, slot, &self.relays) {
                Ok(Some(change)) => {
                    self.mode = Mode::View;
                    self.probe = None;
                    return Action::Apply(change);
                }
                Ok(None) => {
                    self.mode = Mode::View;
                    self.message = Some(('i', "the address is unchanged".to_owned()));
                    return Action::None;
                }
                Err(message) => {
                    error = Some(message);
                }
            },
            _ => {}
        }
        self.mode = Mode::Input {
            slot,
            text,
            cursor,
            error,
        };
        Action::None
    }

    fn handle_delete(&mut self, key: Key, index: usize) -> Action {
        match key {
            Key::Char('y' | 'Y') => {
                self.mode = Mode::View;
                if let Some(address) = self.relays.get(index).cloned() {
                    self.probe = None;
                    return Action::Apply(Change::Remove(address));
                }
                Action::None
            }
            Key::Char('n' | 'N') | Key::Escape | Key::Left | Key::Enter => {
                self.mode = Mode::View;
                Action::None
            }
            _ => Action::None,
        }
    }
}

/// Validates the input field and produces the edit it represents.
fn validate_input(
    text: &str,
    slot: Option<usize>,
    relays: &[String],
) -> Result<Option<Change>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("enter a public IPv4 address".to_owned());
    }
    if trimmed.contains('#') {
        return Err("comments are not allowed in the address field".to_owned());
    }
    let Some(address) = parse_relay(trimmed) else {
        return Err(format!("{trimmed} is not a public IPv4 address"));
    };
    match slot {
        None => {
            if relays.iter().any(|known| known == &address) {
                Err(format!("{address} is already configured"))
            } else {
                Ok(Some(Change::Add(address)))
            }
        }
        Some(index) => {
            let Some(old) = relays.get(index).cloned() else {
                return Err("the relay is no longer in the list".to_owned());
            };
            if old == address {
                return Ok(None);
            }
            if relays
                .iter()
                .enumerate()
                .any(|(position, known)| position != index && known == &address)
            {
                return Err(format!("{address} is already configured"));
            }
            Ok(Some(Change::Replace { old, new: address }))
        }
    }
}

/// Runs the full-screen manager; `None` when the terminal cannot host it.
pub(super) fn run(style: &Style) -> Option<ExitCode> {
    let mut screen = Screen::open()?;
    let mut manager = Manager::load();
    loop {
        manager.draw(style);
        let key = Screen::key();
        match manager.handle(key) {
            Action::None => {}
            Action::Quit => return Some(ExitCode::SUCCESS),
            Action::Probe(index) => {
                let Some(address) = manager.relays.get(index).cloned() else {
                    continue;
                };
                manager.message = Some(('i', format!("checking {address} ...")));
                manager.draw(style);
                let rows = probe::probe_groups(&address, manager.timeout)
                    .into_iter()
                    .map(|(group, result)| {
                        (group.to_owned(), result.ok, probe::probe_detail(&result))
                    })
                    .collect::<Vec<_>>();
                let healthy = rows.iter().filter(|(_, ok, _)| *ok).count();
                let total = rows.len();
                manager.message = Some((
                    if healthy > 0 { 'o' } else { '!' },
                    format!("{address}: {healthy} of {total} surfaces answered"),
                ));
                manager.probe = Some(ProbeReport { address, rows });
            }
            Action::Apply(change) => {
                drop(screen);
                let result = super::apply_change(style, &change);
                screen = Screen::open()?;
                manager.reload();
                manager.message = Some(match result {
                    Ok(()) => ('o', format!("{} and applied", change.summary())),
                    Err(error) => ('x', format!("not applied: {error}")),
                });
            }
        }
    }
}
