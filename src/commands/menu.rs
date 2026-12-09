//! `chai` with no arguments: a small menu over every other command.

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use crate::cli::{Args, Command};
use crate::commands;
use crate::service;
use crate::ui::Style;

/// Opens the menu, or prints the status panel when stdin is not a terminal.
pub(crate) fn run(style: &Style, args: &Args) -> ExitCode {
    if !std::io::stdin().is_terminal() {
        commands::status::show(style);
        return ExitCode::SUCCESS;
    }
    style.banner("menu");
    commands::status::show(style);
    loop {
        print_menu();
        let Some(choice) = ask("select") else {
            break;
        };
        match choice.trim() {
            "1" | "run" => {
                let _ = commands::run::run(style, args);
            }
            "2" | "status" => {
                commands::status::show(style);
            }
            "3" | "update" => {
                let _ = commands::update::run(style, &flags(Command::Update));
            }
            "4" | "start" | "stop" => toggle_service(style),
            "5" | "install" => {
                let _ = commands::install::install(style, &flags(Command::Install));
            }
            "6" | "web" => {
                let _ = commands::web::run(style, args);
            }
            "7" | "doctor" => {
                let _ = commands::doctor::run(style, args);
            }
            "8" | "revert" => {
                let _ = commands::revert::run(style);
            }
            "9" | "uninstall" | "remove" => {
                let _ = commands::install::uninstall(style, &flags(Command::Uninstall));
            }
            "10" | "support" => {
                let _ = commands::support::run(style);
            }
            "11" | "patch" => {
                let _ = commands::patch::run(style, Some("apply"), true);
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

fn print_menu() {
    let state = service::status();
    let toggle = if state.active {
        "Stop the background service"
    } else {
        "Start the background service"
    };
    let install = if state.installed {
        "Reinstall the background service"
    } else {
        "Install the background service (starts at boot)"
    };
    println!(
        "  {}",
        if state.active {
            "service: running"
        } else {
            "service: stopped"
        }
    );
    println!();
    println!("   1  Run Antigravity CLI");
    println!("   2  Status and what works");
    println!("   3  Check for updates");
    println!("   4  {toggle}");
    println!("   5  {install}");
    println!("   6  Browser access for this session");
    println!("   7  Doctor (read-only diagnostics)");
    println!("   8  Revert recorded changes");
    println!("   9  Uninstall everything and remove all files");
    println!("  10  Save a support file");
    println!("  11  Patch Antigravity CLI (optional, backup kept)");
    println!("   0  Quit");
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

fn ask(prompt: &str) -> Option<String> {
    print!("  {prompt} › ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    match std::io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line),
    }
}
