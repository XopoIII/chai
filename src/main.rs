mod config;
mod egress;
mod journal;
mod provider;
mod proxy;
mod ui;

use std::collections::HashMap;
use std::process::{Command, ExitCode, Stdio};

use config::Config;

#[derive(PartialEq, Clone, Copy)]
enum Cmd {
    Run,
    Doctor,
    Revert,
    Proxy,
    Version,
    Help,
}

struct Args {
    cmd: Cmd,
    passthrough: Vec<String>,
    relay: Option<String>,
    no_proxy: bool,
    plain: bool,
    json: bool,
    verbose: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        cmd: Cmd::Run,
        passthrough: Vec::new(),
        relay: None,
        no_proxy: false,
        plain: false,
        json: false,
        verbose: false,
    };
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < raw.len() {
        let a = raw[i].clone();
        match a.as_str() {
            "--" => {
                args.passthrough = raw[i + 1..].to_vec();
                break;
            }
            "doctor" => args.cmd = Cmd::Doctor,
            "revert" | "restore" => args.cmd = Cmd::Revert,
            "proxy" => args.cmd = Cmd::Proxy,
            "version" | "--version" | "-V" => args.cmd = Cmd::Version,
            "help" | "--help" | "-h" => args.cmd = Cmd::Help,
            "--no-proxy" => args.no_proxy = true,
            "--plain" | "--no-color" => args.plain = true,
            "--json" => args.json = true,
            "--verbose" | "-v" => args.verbose = true,
            "--relay" => {
                i += 1;
                match raw.get(i) {
                    Some(v) => args.relay = Some(v.clone()),
                    None => return Err("--relay требует значение".to_string()),
                }
            }
            other if other.starts_with("--relay=") => {
                args.relay = Some(other["--relay=".len()..].to_string());
            }
            _ => args.passthrough.push(a),
        }
        i += 1;
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{}", e);
            return ExitCode::from(2);
        }
    };
    Config::write_default_if_missing();
    let style = ui::Style::detect(args.plain);
    match args.cmd {
        Cmd::Version => {
            println!("chai {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Cmd::Help => {
            print_help();
            ExitCode::SUCCESS
        }
        Cmd::Revert => revert(&style),
        Cmd::Proxy => run_proxy(&style, &args),
        Cmd::Doctor => doctor(&style, &args),
        Cmd::Run => run(&style, &args),
    }
}

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

fn render_checks(style: &ui::Style, json: bool, checks: &[Check]) {
    if json {
        let mut out = String::from("{\"checks\":[");
        for (n, c) in checks.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"name\":\"{}\",\"ok\":{},\"detail\":\"{}\"}}",
                json_escape(&c.name),
                c.ok,
                json_escape(&c.detail)
            ));
        }
        out.push_str("]}");
        println!("{}", out);
        return;
    }
    for c in checks {
        if c.ok {
            style.ok(&c.name, &c.detail);
        } else {
            style.err(&c.name, &c.detail);
        }
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn doctor(style: &ui::Style, args: &Args) -> ExitCode {
    let cfg = Config::load();
    if !args.json {
        style.banner("проверка окружения");
    }
    let mut checks = Vec::new();

    match provider::detect_agy() {
        Ok(a) => checks.push(Check {
            name: "agy".into(),
            ok: true,
            detail: format!(
                "v{} · {:.0} MB · {}",
                a.version,
                a.size as f64 / 1e6,
                a.path.display()
            ),
        }),
        Err(e) => checks.push(Check {
            name: "agy".into(),
            ok: false,
            detail: e,
        }),
    }

    let has_curl = provider::has_cmd("curl");
    checks.push(Check {
        name: "curl".into(),
        ok: has_curl,
        detail: if has_curl {
            "найден".into()
        } else {
            "не найден, проверки релея недоступны".into()
        },
    });

    checks.push(Check {
        name: "config".into(),
        ok: true,
        detail: config::config_path().display().to_string(),
    });

    checks.push(Check {
        name: "CLOUD_CODE_URL".into(),
        ok: true,
        detail: std::env::var("CLOUD_CODE_URL").unwrap_or_else(|_| {
            cfg.cloud_code_url
                .clone()
                .unwrap_or_else(|| "не задан".into())
        }),
    });

    let host = cfg
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".into());

    if has_curl {
        for ip in &cfg.relays {
            let chk = egress::probe(ip, &host, cfg.timeout);
            checks.push(Check {
                name: format!("relay {}", ip),
                ok: chk.ok,
                detail: if chk.ok {
                    format!("TLS ok · HTTP {} · {} ms", chk.code, chk.latency_ms)
                } else {
                    chk.error.unwrap_or_else(|| format!("HTTP {}", chk.code))
                },
            });
        }
    }

    checks.push(Check {
        name: "journal".into(),
        ok: true,
        detail: if journal::is_dirty() {
            "есть незавершённые изменения — выполни `chai revert`".into()
        } else {
            "чисто".into()
        },
    });

    render_checks(style, args.json, &checks);
    let failed = checks.iter().any(|c| !c.ok);
    if !args.json && !failed {
        println!();
        style.hint("всё готово: запусти `chai` без аргументов");
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn run_proxy(style: &ui::Style, args: &Args) -> ExitCode {
    let cfg = Config::load();
    Config::write_default_if_missing();
    let relays = match &args.relay {
        Some(r) => vec![r.clone()],
        None => cfg.relays.clone(),
    };
    let host = cfg
        .hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".into());

    let mut healthy: Vec<egress::RelayCheck> = Vec::new();
    for relay in &relays {
        let chk = egress::probe(relay, &host, cfg.timeout);
        if chk.ok {
            style.ok("релей", &format!("{} · {} ms", chk.ip, chk.latency_ms));
            healthy.push(chk);
        } else {
            style.warn(
                "релей",
                &format!(
                    "{} · {}",
                    chk.ip,
                    chk.error.unwrap_or_else(|| format!("HTTP {}", chk.code))
                ),
            );
        }
    }
    if healthy.is_empty() {
        style.err("релей", "ни один релей не прошёл проверку");
        return ExitCode::from(1);
    }
    healthy.sort_by_key(|c| c.latency_ms);
    let ordered: Vec<String> = healthy.iter().map(|c| c.ip.clone()).collect();

    let mut pins = HashMap::new();
    for h in &cfg.hosts {
        pins.insert(h.to_ascii_lowercase(), ordered.clone());
    }
    let p = match proxy::Proxy::start(pins) {
        Ok(p) => p,
        Err(e) => {
            style.err("прокси", &e.to_string());
            return ExitCode::from(1);
        }
    };
    println!("{}", p.url());
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

fn revert(style: &ui::Style) -> ExitCode {
    style.banner("откат изменений");
    match journal::restore_all() {
        Ok(list) if list.is_empty() => {
            style.ok("журнал", "нечего откатывать: изменений нет");
            ExitCode::SUCCESS
        }
        Ok(list) => {
            for p in list {
                style.ok("восстановлен", &p);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            style.err("откат", &e.to_string());
            ExitCode::from(1)
        }
    }
}

fn run(style: &ui::Style, args: &Args) -> ExitCode {
    let cfg = Config::load();
    Config::write_default_if_missing();
    style.banner("Antigravity CLI через сессионный прокси");

    let agy = match provider::detect_agy() {
        Ok(a) => a,
        Err(e) => {
            style.err("agy", &e);
            style.hint("установи Antigravity CLI и повтори");
            return ExitCode::from(1);
        }
    };
    style.ok(
        "agy",
        &format!(
            "v{} · {:.0} MB · {}",
            agy.version,
            agy.size as f64 / 1e6,
            agy.path.display()
        ),
    );

    if journal::is_dirty() {
        style.warn(
            "журнал",
            "найдены незавершённые изменения — восстанавливаю перед запуском",
        );
        let _ = journal::restore_all();
    }

    let mut proxy_handle: Option<proxy::Proxy> = None;

    if args.no_proxy {
        style.info("прокси", "отключён флагом --no-proxy");
    } else {
        if !provider::has_cmd("curl") {
            style.err("curl", "нужен для проверки релея, но не найден");
            return ExitCode::from(1);
        }
        let relays = match &args.relay {
            Some(r) => vec![r.clone()],
            None => cfg.relays.clone(),
        };
        let host = cfg
            .hosts
            .first()
            .cloned()
            .unwrap_or_else(|| "daily-cloudcode-pa.googleapis.com".into());

        let mut healthy: Vec<egress::RelayCheck> = Vec::new();
        for ip in &relays {
            let chk = egress::probe(ip, &host, cfg.timeout);
            if chk.ok {
                style.ok(
                    "релей",
                    &format!("{} · TLS ok · {} ms", chk.ip, chk.latency_ms),
                );
                healthy.push(chk);
            } else {
                style.warn(
                    "релей",
                    &format!(
                        "{} · {}",
                        chk.ip,
                        chk.error.unwrap_or_else(|| format!("HTTP {}", chk.code))
                    ),
                );
            }
        }

        if healthy.is_empty() {
            style.err("релей", "ни один релей не прошёл проверку");
            style.hint("укажи рабочий IP: chai --relay <ip>");
            return ExitCode::from(1);
        }

        healthy.sort_by_key(|c| c.latency_ms);
        let ordered: Vec<String> = healthy.iter().map(|c| c.ip.clone()).collect();
        let mut pins = HashMap::new();
        for h in &cfg.hosts {
            pins.insert(h.to_ascii_lowercase(), ordered.clone());
        }
        match proxy::Proxy::start(pins) {
            Ok(p) => {
                style.ok("прокси", &p.url());
                if args.verbose {
                    style.info("маршруты", &cfg.hosts.join(", "));
                }
                proxy_handle = Some(p);
            }
            Err(e) => {
                style.err("прокси", &e.to_string());
                return ExitCode::from(1);
            }
        }
    }

    if proxy_handle.is_some() {
        style.info("сессия", "agy стартует здесь же; Ctrl-C завершит всё");
    }
    println!();

    let mut cmd = Command::new(&agy.path);
    cmd.args(&args.passthrough);

    if let Some(p) = &proxy_handle {
        let url = p.url();
        for key in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            cmd.env(key, &url);
        }
        for key in ["NO_PROXY", "no_proxy"] {
            cmd.env(key, "localhost,127.0.0.1,::1");
        }
    }
    if std::env::var_os("CLOUD_CODE_URL").is_none() {
        if let Some(url) = &cfg.cloud_code_url {
            cmd.env("CLOUD_CODE_URL", url);
        }
    }
    cmd.stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());

    let status = cmd.status();
    let connections = proxy_handle
        .as_ref()
        .map(|p| p.connections.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(0);
    if let Some(p) = &proxy_handle {
        p.stop();
    }

    println!();
    match status {
        Ok(s) => {
            let code = s.code().unwrap_or(-1);
            style.ok("agy", &format!("завершился с кодом {}", code));
            if proxy_handle.is_some() {
                style.info("соединений", &connections.to_string());
            }
            style.ok("очистка", "прокси остановлен, системные файлы не менялись");
            if s.success() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(code.clamp(0, 255) as u8)
            }
        }
        Err(e) => {
            style.err("запуск", &e.to_string());
            ExitCode::from(1)
        }
    }
}

fn print_help() {
    println!(
        r#"chai {}

Одна команда: проверка, прокси только для Antigravity CLI и запуск agy.

Использование:
  chai                     запустить сессию agy через прокси
  chai -- <аргументы agy>  передать аргументы в agy (напр. -p "...")
  chai doctor [--json]     проверить окружение, ничего не меняя
  chai revert              откатить изменения по журналу
  chai proxy               запустить только прокси (для отладки)
  chai version             версия
  chai help                эта справка

Флаги:
  --relay <ip>    использовать конкретный релей
  --no-proxy      запустить agy без прокси
  --plain         без цвета и символов
  --verbose       подробный вывод

Конфиг: ~/.config/chai/config.conf"#,
        env!("CARGO_PKG_VERSION")
    );
}
