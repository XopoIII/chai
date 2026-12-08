//! Command-line parsing and help text.

/// Top-level command selected by the first argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Command {
    #[default]
    Run,
    Doctor,
    Check,
    Revert,
    Patch,
    Web,
    Proxy,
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
    pub(crate) patch_action: Option<String>,
    pub(crate) yes: bool,
    pub(crate) dry_run: bool,
    pub(crate) force: bool,
    pub(crate) port: Option<u16>,
    pub(crate) no_proxy: bool,
    pub(crate) plain: bool,
    pub(crate) json: bool,
    pub(crate) verbose: bool,
}

/// Parses `std::env::args`, treating unknown arguments as `agy` arguments.
pub(crate) fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut index = 0;
    while index < raw.len() {
        let value = raw[index].clone();
        match value.as_str() {
            "--" => {
                args.passthrough = raw[index + 1..].to_vec();
                break;
            }
            "doctor" => args.command = Command::Doctor,
            "check" => args.command = Command::Check,
            "revert" | "restore" => args.command = Command::Revert,
            "patch" => {
                args.command = Command::Patch;
                if let Some(next) = raw.get(index + 1)
                    && !next.starts_with('-')
                {
                    args.patch_action = Some(next.clone());
                    index += 1;
                }
            }
            "web" => args.command = Command::Web,
            "--dry-run" => args.dry_run = true,
            "--force" => args.force = true,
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
            "proxy" => args.command = Command::Proxy,
            "version" | "--version" | "-V" => args.command = Command::Version,
            "help" | "--help" | "-h" => args.command = Command::Help,
            "--no-proxy" => args.no_proxy = true,
            "--plain" | "--no-color" => args.plain = true,
            "--json" => args.json = true,
            "--verbose" | "-v" => args.verbose = true,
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
            _ => args.passthrough.push(value),
        }
        index += 1;
    }
    Ok(args)
}

/// Prints the help screen.
pub(crate) fn print_help() {
    println!(
        r#"chai {}

One command: check the environment, proxy only Antigravity traffic, run agy.

Usage:
  chai                     start an agy session through the proxy
  chai -- <agy args>       pass arguments to agy (for example -p "...")
  chai doctor [--json]     check the environment without changing anything
  chai check [--json]      run agy models through the proxy and verify it works
  chai revert              restore files recorded in the journal
  chai patch [action]      inspect, back up or restore the agy binary
                           actions: status (default), backup, restore, apply
                           restore needs --yes after closing agy
  chai web                 browser access for Gemini, ChatGPT and Claude
                           asks for sudo itself; Ctrl-C restores everything
  chai web --dry-run       validate relays and DNS without changing files
  chai proxy               run only the proxy (for debugging)
  chai version             print the version
  chai help                print this help

Flags:
  --relay <ip>    use a specific relay address
  --no-proxy      run agy without the proxy
  --plain         disable colours and symbols
  --verbose       print route details

Config: ~/.config/chai/config.conf"#,
        env!("CARGO_PKG_VERSION")
    );
}
