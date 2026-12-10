//! `chai` with no arguments: a small menu over every other command.

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use crate::cli::{Args, Command};
use crate::commands;
use crate::config::Config;
use crate::service;
use crate::ui::Style;

/// Opens the menu, or prints the status screen when stdin is not a terminal.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    if !std::io::stdin().is_terminal() {
        commands::status::show(style, args.verbose, args.json);
        return ExitCode::SUCCESS;
    }
    loop {
        let state = service::status();
        heading(style, state);
        menu(style, state);
        let Some(choice) = ask(style, "select") else {
            break;
        };
        match choice.trim() {
            "1" | "run" => {
                let _ = commands::run::run(style, args);
            }
            "2" | "web" => {
                let _ = commands::web::run(style, args);
            }
            "3" | "status" => {
                commands::status::show(style, args.verbose, args.json);
            }
            "4" | "start" | "stop" => toggle_service(style),
            "5" | "install" => {
                let _ = commands::install::install(style, &flags(Command::Install));
            }
            "6" | "update" => {
                let _ = commands::update::run(style, &flags(Command::Update));
            }
            "7" | "doctor" => {
                let _ = commands::doctor::run(style, args);
            }
            "8" | "patch" => {
                let _ = commands::patch::run(style, Some("apply"), true);
            }
            "9" | "support" => {
                let _ = commands::support::run(style, args);
            }
            "10" | "revert" => {
                let _ = commands::revert::run(style);
            }
            "11" | "uninstall" | "remove" => {
                let _ = commands::install::uninstall(style, &flags(Command::Uninstall));
            }
            "0" | "q" | "quit" | "exit" => break,
            "" => {}
            other => {
                style.warn("menu", &format!("unknown choice: {other}"));
            }
        }
        println!();
    }
    ExitCode::SUCCESS
}

/// One line with the product name and the service state.
fn heading(style: &Style, state: service::Status) {
    let port = Config::load().proxy_port;
    let detail = if !state.installed {
        format!("{} {}", style.mark('i'), style.dim("not installed"))
    } else if state.active {
        format!(
            "{} running {}",
            style.mark('o'),
            style.dim(&format!("· proxy 127.0.0.1:{port}"))
        )
    } else {
        format!("{} {}", style.mark('!'), style.yellow("not serving"))
    };
    style.title(&format!("chai {}", env!("CARGO_PKG_VERSION")), &detail);
}

fn menu(style: &Style, state: service::Status) {
    style.section("RUN");
    style.item("1", "Antigravity CLI");
    style.item("2", "Browser access (this session)");
    println!();
    style.section("SERVICE");
    style.item("3", "Status");
    style.item(
        "4",
        if state.active {
            "Stop the background service"
        } else {
            "Start the background service"
        },
    );
    style.item(
        "5",
        if state.installed {
            "Reinstall the background service"
        } else {
            "Install the background service (starts at boot)"
        },
    );
    println!();
    style.section("MAINTAIN");
    style.item("6", "Check for updates");
    style.item("7", "Doctor (read-only diagnostics)");
    style.item("8", "Patch Antigravity CLI (optional, backup kept)");
    style.item("9", "Save a support file");
    style.item("10", "Revert recorded changes");
    println!();
    style.item("11", "Uninstall everything and remove all files");
    style.item("0", "Quit");
    println!();
}

fn toggle_service(style: &Style) {
    if !service::is_installed() {
        style.info("service", "not installed; choose 5 first");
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
        ..Args::default()
    }
}

fn ask(style: &Style, prompt: &str) -> Option<String> {
    let mark = if style.plain() { ">" } else { "›" };
    print!("  {prompt} {mark} ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    match std::io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line),
    }
}
