//! chai — one command that runs Antigravity CLI and AI websites.
//!
//! Without arguments it opens a menu. `chai install` puts a background service
//! in place that keeps the loopback proxy and the scoped DNS relay alive after
//! the terminal closes; every file it writes is journaled and removable.

mod asar;
mod atomic;
mod auth;
mod catalog;
mod catalog_dns;
mod checks;
mod cli;
mod cli_copy;
mod clock;
mod commands;
mod config;
mod daemon;
mod deny;
mod diagnosis;
mod dns;
mod egress;
#[cfg(windows)]
mod elevate;
mod environment;
mod events;
mod foreign;
mod geo;
mod google;
mod gopclntab;
mod i18n;
mod idepatch;
mod inspect;
mod journal;
mod keepalive;
mod legacy;
mod logs;
mod lspatch;
mod matrix;
mod modelstamp;
mod nops;
mod patch;
mod path_resolve;
mod pe;
mod plan;
mod planner;
mod process;
mod prompt;
mod provider;
mod providerlist;
mod proxy;
mod quarantine;
#[cfg(windows)]
mod registry;
mod relaylist;
mod relaystats;
mod replace;
mod resolver;
mod route;
mod service;
mod sha256;
#[cfg(not(windows))]
mod shellenv;
mod signals;
mod smartdns;
mod snapshot;
mod system_proxy;
#[cfg(windows)]
mod task;
mod telemetry;
mod term;
mod theme;
mod tun;
mod tunnel;
mod tunroute;
mod ui;
mod unified;
mod unified_cli;
mod users;
mod vendor;
mod warp;
mod watch;
mod web;
mod wsl;

use std::process::ExitCode;

fn main() -> ExitCode {
    let code = run();
    // Only Windows changes anything here (the UTF-8 code page), and leaving it
    // behind would surprise the shell that started chai.
    term::restore();
    code
}

fn run() -> ExitCode {
    let args = match cli::parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    config::set_system_mode(args.system);
    lspatch::resign::set_allow_disable_library_validation(args.disable_library_validation);
    let config = config::Config::load();
    warp::configure(config.warp_proxy.as_deref());
    let style = ui::Style::detect(args.plain);
    let command = if args.command == cli::Command::Menu && !args.passthrough.is_empty() {
        cli::Command::Run
    } else {
        args.command
    };
    match command {
        cli::Command::Menu => commands::menu::run(&style, &args),
        cli::Command::Run => commands::run::run(&style, &args),
        cli::Command::Exec => commands::exec::run(&style, &args),
        cli::Command::Status => {
            commands::status::show(&style, args.verbose, args.json);
            ExitCode::SUCCESS
        }
        cli::Command::Support => commands::support::run(&style, &args),
        cli::Command::Wsl => commands::wsl::run(&style, args.service_action.as_deref(), args.all),
        cli::Command::Install => commands::install::install(&style, &args),
        cli::Command::Uninstall => commands::install::uninstall(&style, &args),
        cli::Command::Update => commands::update::run(&style, &args),
        cli::Command::Service => {
            commands::service::run(&style, args.service_action.as_deref(), &args)
        }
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
        cli::Command::Probe => commands::probe::run(&style, &args),
        cli::Command::Revert => commands::revert::run(&style),
        cli::Command::Patch => commands::patch::run(&style, args.patch_action.as_deref(), args.yes),
        cli::Command::Web => commands::web::run(&style, &args),
        cli::Command::Proxy => commands::proxy::run(&style, &args),
        cli::Command::Telemetry => {
            commands::telemetry::run(&style, args.telemetry_action.as_deref(), args.strict)
        }
        cli::Command::Relay => relaylist::run(&style, args.relay_action.as_deref(), &args),
    }
}
