//! chai — one command that runs Antigravity CLI through a session-only proxy.
//!
//! The binary never touches system files: it starts a loopback CONNECT proxy,
//! points the child process at it, and exits when the child exits.

mod checks;
mod cli;
mod commands;
mod config;
mod dns;
mod egress;
mod journal;
mod patch;
mod provider;
mod proxy;
mod sha256;
mod signals;
mod ui;
mod web;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args = match cli::parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let style = ui::Style::detect(args.plain);
    match args.command {
        cli::Command::Version => {
            println!("chai {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        cli::Command::Help => {
            cli::print_help();
            ExitCode::SUCCESS
        }
        cli::Command::Doctor => commands::doctor::run(&style, &args),
        cli::Command::Check => commands::check::run(&style, &args),
        cli::Command::Revert => commands::revert::run(&style),
        cli::Command::Patch => commands::patch::run(&style, args.patch_action.as_deref(), args.yes),
        cli::Command::Web => commands::web::run(&style, &args),
        cli::Command::Proxy => commands::proxy::run(&style, &args),
        cli::Command::Run => commands::run::run(&style, &args),
    }
}
