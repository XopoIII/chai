//! `chai` with no arguments: a small menu over every other command.
//!
//! The items are data, not two hand-written lists: the screen, the keys and the
//! action a choice triggers all come from one table, so they cannot drift.

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use crate::cli::{Args, Command};
use crate::commands;
use crate::config::Config;
use crate::service;
use crate::term::keys::{self, Key, Raw};
use crate::ui::{Screen, Style};

/// What a menu line does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Run,
    Web,
    Relay,
    Status,
    Toggle,
    Install,
    Update,
    Doctor,
    Patch,
    Support,
    Revert,
    Uninstall,
    Quit,
}

/// One menu line: the key, what it does, and the action behind it.
#[derive(Debug)]
struct Item {
    key: &'static str,
    label: &'static str,
    detail: &'static str,
    action: Action,
}

const RUN: &[Item] = &[
    Item {
        key: "1",
        label: "Antigravity CLI",
        detail: "run agy through this session's proxy",
        action: Action::Run,
    },
    Item {
        key: "2",
        label: "Browser access",
        detail: "scoped DNS rules for the AI sites",
        action: Action::Web,
    },
];

const SERVICE: &[Item] = &[
    Item {
        key: "3",
        label: "Relays",
        detail: "view, add, edit or delete relays",
        action: Action::Relay,
    },
    Item {
        key: "4",
        label: "Status",
        detail: "what works right now",
        action: Action::Status,
    },
    Item {
        key: "5",
        label: "Start the service",
        detail: "the proxy and the DNS rules",
        action: Action::Toggle,
    },
    Item {
        key: "6",
        label: "Install the service",
        detail: "copy the binary and start at boot",
        action: Action::Install,
    },
];

const MAINTAIN: &[Item] = &[
    Item {
        key: "7",
        label: "Check for updates",
        detail: "download and replace the binary",
        action: Action::Update,
    },
    Item {
        key: "8",
        label: "Doctor",
        detail: "read-only diagnostics",
        action: Action::Doctor,
    },
    Item {
        key: "9",
        label: "Patch Antigravity",
        detail: "optional, a backup is kept",
        action: Action::Patch,
    },
    Item {
        key: "10",
        label: "Save a support file",
        detail: "one file for a bug report",
        action: Action::Support,
    },
    Item {
        key: "11",
        label: "Revert changes",
        detail: "undo what chai wrote",
        action: Action::Revert,
    },
];

const REMOVE: &[Item] = &[Item {
    key: "12",
    label: "Uninstall everything",
    detail: "remove the service and every file",
    action: Action::Uninstall,
}];

const EXIT: &[Item] = &[Item {
    key: "0",
    label: "Quit",
    detail: "close the menu",
    action: Action::Quit,
}];

/// The groups of the menu, in the order they are printed.
const GROUPS: [(&str, &[Item]); 4] = [
    ("RUN", RUN),
    ("SERVICE", SERVICE),
    ("MAINTAIN", MAINTAIN),
    ("REMOVE", REMOVE),
];

/// Every item in the order the menu shows it.
fn items() -> impl Iterator<Item = &'static Item> {
    RUN.iter()
        .chain(SERVICE)
        .chain(MAINTAIN)
        .chain(REMOVE)
        .chain(EXIT)
}

/// Opens the menu, or prints the status screen when no terminal is attached.
///
/// A terminal gets the arrow-key screen; a terminal that cannot enter raw mode,
/// and `--plain`, get the numbered prompt over the same items.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        commands::status::show(style, args.verbose, args.json);
        return ExitCode::SUCCESS;
    }
    if !style.animated() {
        return numbered(style, args);
    }
    interactive(style, args).unwrap_or_else(|| numbered(style, args))
}

/// The interactive screen: arrows move, Enter selects, q quits.
fn interactive(style: &Style, args: &Args) -> Option<ExitCode> {
    let count = items().count();
    let port = Config::load().proxy_port;
    let mut selected = 0usize;
    let mut state = service::status();
    let mut local = style.clone();
    let mut screen = Screen::open()?;
    loop {
        local.refresh_size();
        Screen::clear();
        heading(&local, state, port);
        menu_selected(&local, state, port, selected);
        let key = Screen::key();
        match key {
            Key::Up => selected = (selected + count - 1) % count,
            Key::Down => selected = (selected + 1) % count,
            Key::Char('q') | Key::Escape | Key::CtrlC => return Some(ExitCode::SUCCESS),
            _ => {
                let item = match key {
                    Key::Enter => items().nth(selected),
                    Key::Char(digit) if digit.is_ascii_digit() => {
                        let value = digit
                            .to_digit(10)
                            .and_then(|value| u8::try_from(value).ok());
                        items().find(|item| item.key.parse::<u8>().ok() == value)
                    }
                    _ => None,
                };
                let Some(item) = item else {
                    continue;
                };
                let action = item.action;
                drop(screen);
                if !perform(&local, args, action) {
                    return Some(ExitCode::SUCCESS);
                }
                if action != Action::Relay {
                    wait_for_back(&local);
                }
                state = service::status();
                screen = Screen::open()?;
            }
        }
    }
}

/// The menu over typed answers, kept for `--plain` and a console without raw keys.
fn numbered(style: &Style, args: &Args) -> ExitCode {
    let port = Config::load().proxy_port;
    loop {
        let state = service::status();
        heading(style, state, port);
        menu(style, state, port);
        let Some(choice) = ask(style, "select") else {
            break;
        };
        let choice = choice.trim().to_ascii_lowercase();
        if choice.is_empty() {
            continue;
        }
        let Some(action) = resolve(&choice) else {
            style.warn("menu", &format!("unknown choice: {choice}"));
            style.blank();
            continue;
        };
        if !perform(style, args, action) {
            break;
        }
        style.blank();
    }
    ExitCode::SUCCESS
}

/// Turns a typed key or name into an action.
fn resolve(choice: &str) -> Option<Action> {
    for item in items() {
        if item.key == choice {
            return Some(item.action);
        }
    }
    let action = match choice {
        "run" => Action::Run,
        "web" | "browser" => Action::Web,
        "relay" | "relays" => Action::Relay,
        "status" => Action::Status,
        "start" | "stop" | "restart" => Action::Toggle,
        "install" | "setup" => Action::Install,
        "update" | "upgrade" => Action::Update,
        "doctor" => Action::Doctor,
        "patch" => Action::Patch,
        "support" | "diagnostics" => Action::Support,
        "revert" | "restore" => Action::Revert,
        "uninstall" | "remove" => Action::Uninstall,
        "q" | "quit" | "exit" => Action::Quit,
        _ => return None,
    };
    Some(action)
}

/// Keeps an action's output on screen until the user navigates back.
fn wait_for_back(style: &Style) {
    style.blank();
    style.hint("press left, Esc or Enter to return to menu");
    let raw = Raw::new();
    if raw.is_some() {
        loop {
            match keys::read() {
                Key::Left
                | Key::Escape
                | Key::Enter
                | Key::Backspace
                | Key::CtrlC
                | Key::Char('q' | 'Q' | 'b' | 'B') => break,
                _ => {}
            }
        }
    } else {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
    }
}

/// Runs the chosen action and reports whether the menu should stay open.
fn perform(style: &Style, args: &Args, action: Action) -> bool {
    match action {
        Action::Run => {
            let _ = commands::run::run(style, args);
        }
        Action::Web => {
            let _ = commands::web::run(style, args);
        }
        Action::Relay => {
            let _ = crate::relaylist::manage(style);
        }
        Action::Status => {
            commands::status::show(style, args.verbose, args.json);
        }
        Action::Toggle => toggle_service(style),
        Action::Install => {
            let _ = commands::install::install(style, &flags(Command::Install));
        }
        Action::Update => {
            let _ = commands::update::run(style, &flags(Command::Update));
        }
        Action::Doctor => {
            let _ = commands::doctor::run(style, args);
        }
        Action::Patch => {
            let _ = commands::patch::run(style, Some("apply"), true);
        }
        Action::Support => {
            let _ = commands::support::run(style, args);
        }
        Action::Revert => {
            let _ = commands::revert::run(style);
        }
        Action::Uninstall => {
            let _ = commands::install::uninstall(style, &flags(Command::Uninstall));
        }
        Action::Quit => return false,
    }
    true
}

/// One line with the product name and the service state.
fn heading(style: &Style, state: service::Status, port: u16) {
    let (kind, detail) = if !state.installed {
        ('i', "not installed".to_owned())
    } else if state.active {
        ('o', format!("running \u{b7} proxy 127.0.0.1:{port}"))
    } else {
        ('!', "installed \u{b7} not serving".to_owned())
    };
    style.heading(kind, &detail);
}

/// The groups of the menu, in the order they are printed.
fn menu(style: &Style, state: service::Status, port: u16) {
    for (index, (title, items)) in GROUPS.iter().enumerate() {
        if index > 0 {
            style.blank();
        }
        style.section(title);
        for item in *items {
            style.entry(item.key, label(item, state), &detail(item, state, port));
        }
    }
    style.blank();
    for item in EXIT {
        style.entry(item.key, item.label, item.detail);
    }
    if !style.plain() {
        style.blank();
        style.hint("type a number or a name \u{b7} q quits");
    }
    style.blank();
}

/// The same groups with the selection drawn as a bar.
fn menu_selected(style: &Style, state: service::Status, port: u16, selected: usize) {
    let compact = style.compact();
    let mut index = 0;
    for (position, (title, group)) in GROUPS.iter().enumerate() {
        if position > 0 && !compact {
            style.blank();
        }
        style.section(title);
        for item in *group {
            draw_item(style, item, state, port, index == selected, compact);
            index += 1;
        }
    }
    if !compact {
        style.blank();
    }
    for item in EXIT {
        draw_item(style, item, state, port, index == selected, compact);
        index += 1;
    }
    if !compact {
        style.blank();
    }
    style.hint("arrows move \u{b7} enter selects \u{b7} q quits");
}

/// One menu line, highlighted when it is the cursor.
fn draw_item(
    style: &Style,
    item: &Item,
    state: service::Status,
    port: u16,
    selected: bool,
    compact: bool,
) {
    let detail = detail(item, state, port);
    let text = if compact { "" } else { detail.as_str() };
    if selected {
        style.entry_selected(item.key, label(item, state), text);
    } else {
        style.entry(item.key, label(item, state), text);
    }
}

/// The label of a line whose name depends on the service state.
fn label(item: &Item, state: service::Status) -> &'static str {
    match item.action {
        Action::Toggle if state.active => "Stop the service",
        Action::Install if state.installed => "Reinstall the service",
        _ => item.label,
    }
}

/// The description of a line whose text depends on the service state.
fn detail(item: &Item, state: service::Status, port: u16) -> String {
    match item.action {
        Action::Toggle if state.active => "stop the proxy and the DNS rules".to_owned(),
        Action::Toggle => format!("proxy 127.0.0.1:{port}"),
        Action::Install if state.installed => "refresh the binary and the unit".to_owned(),
        _ => item.detail.to_owned(),
    }
}

fn toggle_service(style: &Style) {
    if !service::is_installed() {
        style.info("service", "not installed; choose 6 first");
        return;
    }
    let result = if service::is_active() {
        style.info("service", "stopping");
        service::stop()
    } else {
        style.info("service", "starting");
        service::start()
    };
    match result {
        Ok(()) => {
            if service::is_active() {
                style.ok("service", "running");
            } else {
                style.info("service", "stopped");
            }
        }
        Err(error) => style.err("service", &error),
    }
}

fn flags(command: Command) -> Args {
    Args {
        command,
        yes: true,
        prompt_relay: true,
        ..Args::default()
    }
}

fn ask(style: &Style, prompt: &str) -> Option<String> {
    let mark = if style.plain() { ">" } else { "\u{203a}" };
    print!("  {} {mark} ", crate::i18n::tr(prompt));
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    match std::io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_names_resolve_to_the_same_action() {
        assert_eq!(resolve("1"), Some(Action::Run));
        assert_eq!(resolve("run"), Some(Action::Run));
        assert_eq!(resolve("3"), Some(Action::Relay));
        assert_eq!(resolve("relays"), Some(Action::Relay));
        assert_eq!(resolve("9"), Some(Action::Patch));
        assert_eq!(resolve("10"), Some(Action::Support));
        assert_eq!(resolve("q"), Some(Action::Quit));
        assert_eq!(resolve("nonsense"), None);
    }
}

#[cfg(test)]
mod item_tests {
    use super::*;

    #[test]
    fn every_menu_key_is_unique_and_numeric() {
        let mut keys: Vec<u8> = items().map(|item| item.key.parse().unwrap()).collect();
        assert_eq!(keys.len(), items().count());
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), items().count());
    }
}
