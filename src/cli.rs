//! Command-line parsing and help text.

/// Top-level command selected by the first argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Command {
    #[default]
    Menu,
    Run,
    Exec,
    Doctor,
    Check,
    Probe,
    Revert,
    Patch,
    Telemetry,
    Web,
    Proxy,
    Relay,
    Service,
    Install,
    Uninstall,
    Update,
    Status,
    Support,
    Wsl,
    Version,
    Help,
}

/// Parsed command-line arguments.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag mirrors one CLI switch"
)]
#[derive(Debug, Default)]
pub(crate) struct Args {
    pub(crate) command: Command,
    pub(crate) passthrough: Vec<String>,
    pub(crate) relay: Option<String>,
    /// `chai probe <url>`: the address to check.
    pub(crate) probe_url: Option<String>,
    pub(crate) patch_action: Option<String>,
    pub(crate) telemetry_action: Option<String>,
    pub(crate) strict: bool,
    pub(crate) service_action: Option<String>,
    pub(crate) relay_action: Option<String>,
    /// `chai relay add|remove <ip>`: the address the action applies to.
    pub(crate) relay_value: Option<String>,
    pub(crate) yes: bool,
    pub(crate) dry_run: bool,
    /// `chai web --persist`: leave the browser rules in place after exit.
    pub(crate) persist: bool,
    /// `chai web --group <name>`: write the rules for one browser group only.
    pub(crate) group: Option<String>,
    pub(crate) force: bool,
    pub(crate) port: Option<u16>,
    pub(crate) no_proxy: bool,
    pub(crate) plain: bool,
    pub(crate) json: bool,
    pub(crate) matrix: bool,
    pub(crate) google: bool,
    pub(crate) verbose: bool,
    pub(crate) check: bool,
    /// `chai doctor --fix`: repair the service and the WSL block.
    pub(crate) fix: bool,
    /// `chai wsl --all`: include stopped distributions, which starts them.
    pub(crate) all: bool,
    /// `chai doctor --from <file>`: replay a report written on another machine.
    pub(crate) from: Option<String>,
    /// `chai update --rollback`: put the binary from before the last update back.
    pub(crate) rollback: bool,
    /// `chai support --report`: write the machine-readable report instead.
    pub(crate) report: bool,
    pub(crate) system: bool,
    pub(crate) no_patch: bool,
    /// `chai patch --macos-disable-library-validation`: opt in to the
    /// Library Validation exception when re-signing an Electron bundle.
    pub(crate) disable_library_validation: bool,
    /// `chai install --no-verify`: skip the live request after installing.
    pub(crate) no_verify: bool,
    pub(crate) auto_update: Option<bool>,
    /// Hidden: keep the existing auto-update setting in the elevated copy.
    pub(crate) keep_auto_update: bool,
    pub(crate) hosts_clean: bool,
    pub(crate) dns_clean: bool,
    /// `chai relay scan --write <path>`: save the verified list.
    pub(crate) write: Option<String>,
    /// Hidden: relay choice forwarded to the elevated copy.
    pub(crate) relay_choice: Option<String>,
    /// True for actions started from the menu, so the relay question still runs.
    pub(crate) prompt_relay: bool,
    /// True in the elevated copy of `chai install`; hidden from the help.
    pub(crate) elevated: bool,
}

/// Parses `std::env::args`, treating unknown arguments as `agy` arguments.
pub(crate) fn parse_args() -> Result<Args, String> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    parse_from(&raw)
}

/// Parses one argument list; tests call it without touching the process.
#[expect(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    reason = "one match arm per switch; splitting hides the grammar"
)]
fn parse_from(raw: &[String]) -> Result<Args, String> {
    let mut args = Args::default();
    let mut index = 0;
    while index < raw.len() {
        let value = raw[index].clone();
        // Command words matter only before the top-level command is chosen.
        // After `relay apply`, `exec` or `run`, a word like `remove` is an
        // argument for that command, not the uninstall alias.
        let at_command = args.command == Command::Menu;
        match value.as_str() {
            "--" => {
                args.passthrough = raw[index + 1..].to_vec();
                break;
            }
            "doctor" if at_command => args.command = Command::Doctor,
            "check" if at_command => args.command = Command::Check,
            "probe" if at_command => {
                args.command = Command::Probe;
                if let Some(next) = raw.get(index + 1)
                    && !next.starts_with('-')
                {
                    args.probe_url = Some(next.clone());
                    index += 1;
                }
            }
            "status" if at_command => args.command = Command::Status,
            "support" | "diagnostics" if at_command => args.command = Command::Support,
            "run" if at_command => args.command = Command::Run,
            "exec" | "x" if at_command => args.command = Command::Exec,
            "menu" if at_command => args.command = Command::Menu,
            "install" | "setup" if at_command => args.command = Command::Install,
            "uninstall" | "remove" if at_command => args.command = Command::Uninstall,
            "update" | "upgrade" if at_command => args.command = Command::Update,
            "revert" | "restore" if at_command => args.command = Command::Revert,
            "patch" if at_command => {
                args.command = Command::Patch;
                if let Some(next) = raw.get(index + 1)
                    && !next.starts_with('-')
                {
                    args.patch_action = Some(next.clone());
                    index += 1;
                }
            }
            "wsl" if at_command => {
                args.command = Command::Wsl;
                args.service_action = take_action(raw, &mut index);
            }
            "relay" if at_command => {
                args.command = Command::Relay;
                args.relay_action = take_action(raw, &mut index);
                if matches!(
                    args.relay_action.as_deref(),
                    Some("add" | "remove" | "clear")
                ) && let Some(value) = raw.get(index + 1)
                    && !value.starts_with('-')
                {
                    args.relay_value = Some(value.clone());
                    index += 1;
                }
            }
            "service" if at_command => {
                args.command = Command::Service;
                args.service_action = take_action(raw, &mut index);
            }
            "telemetry" if at_command => {
                args.command = Command::Telemetry;
                args.telemetry_action = take_action(raw, &mut index);
            }
            "web" if at_command => args.command = Command::Web,
            "--dry-run" => args.dry_run = true,
            "--persist" => args.persist = true,
            "--force" => args.force = true,
            "--fix" => args.fix = true,
            "--all" => args.all = true,
            "--group" => {
                index += 1;
                match raw.get(index) {
                    Some(name) => args.group = Some(name.clone()),
                    None => return Err("--group requires a group name".to_owned()),
                }
            }
            "--from" => {
                index += 1;
                match raw.get(index) {
                    Some(path) => args.from = Some(path.clone()),
                    None => return Err("--from requires a path".to_owned()),
                }
            }
            "--rollback" => args.rollback = true,
            "--report" => args.report = true,
            "--port" => {
                index += 1;
                match raw.get(index).and_then(|value| value.parse::<u16>().ok()) {
                    Some(port) => args.port = Some(port),
                    None => return Err("--port requires a number".to_owned()),
                }
            }
            other if other.starts_with("--port=") => {
                args.port = Some(
                    other["--port=".len()..]
                        .parse::<u16>()
                        .map_err(|_| "--port requires a number".to_owned())?,
                );
            }
            "yes" | "--yes" | "-y" => args.yes = true,
            "proxy" if at_command => args.command = Command::Proxy,
            "version" | "--version" | "-V" if at_command => args.command = Command::Version,
            "help" | "--help" | "-h" if at_command => args.command = Command::Help,
            "--strict" => args.strict = true,
            "--no-proxy" => args.no_proxy = true,
            "--no-patch" => args.no_patch = true,
            "--macos-disable-library-validation" => args.disable_library_validation = true,
            "--no-verify" => args.no_verify = true,
            "--elevated" => args.elevated = true,
            "--auto-update" => args.auto_update = Some(true),
            "--no-auto-update" => args.auto_update = Some(false),
            "--keep-auto-update" => args.keep_auto_update = true,
            "--hosts-clean" => args.hosts_clean = true,
            "--dns-clean" => args.dns_clean = true,
            "--plain" | "--no-color" => args.plain = true,
            "--json" => args.json = true,
            "--matrix" => args.matrix = true,
            "--google" => args.google = true,
            "--check" => args.check = true,
            "--system" => args.system = true,
            "--verbose" | "-v" => args.verbose = true,
            "--write" => {
                index += 1;
                match raw.get(index) {
                    Some(path) => args.write = Some(path.clone()),
                    None => return Err("--write requires a path".to_owned()),
                }
            }
            "--relay" => {
                index += 1;
                match raw.get(index) {
                    Some(relay) => args.relay = Some(relay.clone()),
                    None => return Err("--relay requires a value".to_owned()),
                }
            }
            other if other.starts_with("--relay=") => {
                args.relay = Some(other["--relay=".len()..].to_owned());
            }
            "--relay-choice" => {
                index += 1;
                match raw.get(index) {
                    Some(choice) => args.relay_choice = Some(choice.clone()),
                    None => return Err("--relay-choice requires a value".to_owned()),
                }
            }
            other if other.starts_with("--relay-choice=") => {
                args.relay_choice = Some(other["--relay-choice=".len()..].to_owned());
            }
            _ => args.passthrough.push(value),
        }
        index += 1;
    }
    Ok(args)
}

/// Takes the next positional argument as a subcommand action.
fn take_action(raw: &[String], index: &mut usize) -> Option<String> {
    let next = raw.get(*index + 1)?;
    if next.starts_with('-') {
        return None;
    }
    *index += 1;
    Some(next.clone())
}

/// Prints the help screen.
pub(crate) fn print_help() {
    if crate::i18n::language() == crate::i18n::Language::Ru {
        print!("{}", crate::i18n::help(env!("CARGO_PKG_VERSION")));
        return;
    }
    println!(
        r"chai {}

A proxy and scoped DNS for AI CLIs and AI websites in a region-locked network.

Usage:
  chai                     open the menu: status, run agy, updates, uninstall
  chai run -- <agy args>   run agy directly through a session proxy
  chai exec <cmd> [args]   run any command through the proxy (claude, codex, ...)
  chai install [--no-verify]  install the background service (asks for sudo or UAC)
  chai uninstall           remove the service, resolver rules and shell block
  chai service [action]    status (default), start, stop, restart
  chai status              show what works right now
  chai support [--report]  save chai-support.txt, or a machine-readable report
  chai wsl [install|remove] [--all]  Windows: write the proxy block into WSL2 distros
                           (running only; --all includes stopped ones and starts them)
  chai update [--check]    check GitHub and install the latest release
  chai update --rollback   put the binary from before the last update back
  chai doctor [--json]     check the environment without changing anything
  chai doctor --fix        repair the service and the WSL proxy block
  chai doctor --from <f>   replay a `doctor --json` report without touching the network
  chai check [--json]      run agy models through the proxy and verify it works
  chai check --matrix      probe every browser domain on every relay and protocol
  chai check --google      check whether Google sends a relay to the captcha page
  chai probe <url> [--json]   check one URL through the same path and print its status
  chai web [--dry-run] [--persist] [--group <name>]   browser rules; --persist keeps them,
                           --group writes one surface (gemini, chatgpt, claude, ...)
  chai revert              restore files recorded in the journal
  chai patch [action]      inspect, back up or restore the agy binary
  chai telemetry [action]  status, off or restore telemetry switches for Codex CLI
                           and agy; --strict also disables Statsig feature gates
  chai relay               open the relay manager: view, add, edit, delete, check
  chai relay [action]      list, manage, update, scan, check, add, remove or clear
                           add/remove write the effective config and restart the service;
                           scan asks Smart DNS providers and verifies the result;
                           check <ip>... tests addresses found anywhere
  chai relay scan --write relays.txt   save a verified list for `relay_list`
  chai proxy               run only the proxy (for debugging)
  chai version             print the version
  chai help                print this help

The background service starts at boot, keeps the loopback proxy on the
configured port and, on macOS, the scoped DNS relay for browser access.

Flags:
  --relay <ip>    use a specific relay address
  --write <path>  save the verified list from `chai relay scan`
  --port <n>      DNS port for the service or web mode (default 53)
  --force         accept foreign resolver files and clean foreign hosts/DNS entries
  --yes           do not ask for confirmation
  --no-proxy      run agy or probe without the proxy
  --no-patch      install without patching agy
  --macos-disable-library-validation
                  macOS: add the Library Validation exception when patching an app
  --auto-update   install and check for updates once a day (no prompt)
  --no-auto-update  keep updates manual
  --plain         disable colours and symbols
  --verbose       print route details
  --check         only check for updates

Config: %APPDATA%\chai\config.conf (Windows), ~/.config/chai/config.conf (Unix)
Service config: /usr/local/etc/chai/config.conf (macOS), /etc/chai/config.conf (Linux),
                %ProgramData%\chai\config.conf (Windows)",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn the_elevated_relay_apply_keeps_its_verb_as_an_argument() {
        let args = parse_from(&words(&[
            "relay",
            "apply",
            "--elevated",
            "--system",
            "remove",
            "31.77.51.245",
        ]))
        .expect("parse");
        assert_eq!(args.command, Command::Relay);
        assert_eq!(args.relay_action.as_deref(), Some("apply"));
        assert!(args.elevated);
        assert!(args.system);
        assert_eq!(args.passthrough, words(&["remove", "31.77.51.245"]));
    }

    #[test]
    fn a_public_relay_remove_still_takes_the_address() {
        let args = parse_from(&words(&["relay", "remove", "31.77.51.245"])).expect("parse");
        assert_eq!(args.command, Command::Relay);
        assert_eq!(args.relay_action.as_deref(), Some("remove"));
        assert_eq!(args.relay_value.as_deref(), Some("31.77.51.245"));
    }

    #[test]
    fn a_command_word_after_exec_is_passed_to_the_program() {
        let args = parse_from(&words(&["exec", "remove", "--version"])).expect("parse");
        assert_eq!(args.command, Command::Exec);
        assert_eq!(args.passthrough, words(&["remove", "--version"]));
    }

    #[test]
    fn flags_before_the_command_do_not_block_it() {
        let args = parse_from(&words(&["--plain", "doctor", "--json"])).expect("parse");
        assert_eq!(args.command, Command::Doctor);
        assert!(args.plain);
        assert!(args.json);
    }

    #[test]
    fn a_forwarded_relay_choice_is_parsed_with_its_addresses() {
        let args = parse_from(&words(&[
            "install",
            "--yes",
            "--relay-choice=own",
            "--relay=45.91.138.24,91.218.247.249",
        ]))
        .expect("parse");
        assert_eq!(args.command, Command::Install);
        assert_eq!(args.relay_choice.as_deref(), Some("own"));
        assert_eq!(args.relay.as_deref(), Some("45.91.138.24,91.218.247.249"));
    }

    #[test]
    fn the_elevated_install_keeps_the_auto_update_setting() {
        let args = parse_from(&words(&["install", "--yes", "--keep-auto-update"])).expect("parse");
        assert!(args.keep_auto_update);
        assert_eq!(args.auto_update, None);
    }

    #[test]
    fn the_macos_library_validation_flag_is_parsed() {
        let args = parse_from(&words(&[
            "patch",
            "apply",
            "--macos-disable-library-validation",
        ]))
        .expect("parse");
        assert_eq!(args.command, Command::Patch);
        assert_eq!(args.patch_action.as_deref(), Some("apply"));
        assert!(args.disable_library_validation);
    }

    #[test]
    fn telemetry_actions_and_strict_are_parsed() {
        let args = parse_from(&words(&["telemetry", "off", "--strict"])).expect("parse");
        assert_eq!(args.command, Command::Telemetry);
        assert_eq!(args.telemetry_action.as_deref(), Some("off"));
        assert!(args.strict);
        assert!(!args.no_proxy);

        let args = parse_from(&words(&["telemetry"])).expect("parse");
        assert_eq!(args.command, Command::Telemetry);
        assert_eq!(args.telemetry_action, None);
        assert!(!args.strict);
    }
}
