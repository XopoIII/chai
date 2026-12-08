use std::collections::HashMap;
use std::io::{Error, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

/// Локальный HTTP CONNECT-прокси.
///
/// TLS не расшифровывается: клиент сам делает handshake с настоящим
/// hostname, а мы лишь выбираем, на какой IP открыть TCP. Поэтому
/// сертификаты не подменяются, а релей видит только зашифрованный поток.
pub struct Proxy {
    pub port: u16,
    pub connections: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
}

impl Proxy {
    pub fn start(pins: HashMap<String, Vec<String>>) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;

        let running = Arc::new(AtomicBool::new(true));
        let connections = Arc::new(AtomicU64::new(0));
        let pins = Arc::new(pins);

        let r = running.clone();
        let c = connections.clone();
        let p = pins.clone();
        thread::spawn(move || {
            while r.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // На macOS accepted socket наследует non-blocking от listener.
                        // Возвращаем blocking, иначе туннель рвётся на WouldBlock.
                        let _ = stream.set_nonblocking(false);
                        let p2 = p.clone();
                        let c2 = c.clone();
                        thread::spawn(move || {
                            c2.fetch_add(1, Ordering::Relaxed);
                            let _ = handle(stream, &p2);
                        });
                    }
                    Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Proxy {
            port,
            connections,
            running,
        })
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

fn bad(msg: &str) -> Error {
    Error::other(msg)
}

fn debug_on() -> bool {
    std::env::var("CHAI_DEBUG")
        .map(|v| v == "1")
        .unwrap_or(false)
}

fn dbg(msg: &str) {
    if debug_on() {
        eprintln!("[chai-proxy] {}", msg);
    }
}

fn find_headers_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w[0] == b'\r' && w[1] == b'\n' && w[2] == b'\r' && w[3] == b'\n')
        .map(|i| i + 4)
}

fn split_host_port(target: &str) -> Option<(String, u16)> {
    let (host, port) = target.rsplit_once(':')?;
    let host = host.trim_matches(|c| c == '[' || c == ']').to_string();
    let port = port.parse::<u16>().ok()?;
    Some((host.to_ascii_lowercase(), port))
}

fn dial_ip(ip: &str, port: u16) -> std::io::Result<TcpStream> {
    let addr = if let Ok(parsed) = ip.parse::<IpAddr>() {
        SocketAddr::new(parsed, port)
    } else {
        format!("{}:{}", ip, port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| bad("адрес релея не разрешился"))?
    };
    TcpStream::connect_timeout(&addr, Duration::from_secs(10))
}

fn dial_host(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut last = bad("нет адресов");
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(10)) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn handle(mut client: TcpStream, pins: &HashMap<String, Vec<String>>) -> std::io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        let n = client.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_headers_end(&buf) {
            break pos;
        }
        if buf.len() > 32768 {
            return Ok(());
        }
    };

    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    let leftover = buf[end..].to_vec();
    let first = head.lines().next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    if !method.eq_ignore_ascii_case("CONNECT") {
        let _ = client.write_all(b"HTTP/1.1 405 Method Not Allowed\r\n\r\n");
        return Ok(());
    }
    let Some((host, port)) = split_host_port(target) else {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        return Ok(());
    };

    let relays = pins.get(&host).cloned().unwrap_or_default();
    dbg(&format!(
        "CONNECT {}:{} -> {}",
        host,
        port,
        if relays.is_empty() {
            "direct".to_string()
        } else {
            relays.join(",")
        }
    ));

    let upstream = if relays.is_empty() {
        dial_host(&host, port)
    } else {
        let mut last = bad("нет живых релеев");
        let mut connected = None;
        for ip in &relays {
            match dial_ip(ip, port) {
                Ok(s) => {
                    connected = Some(s);
                    break;
                }
                Err(e) => {
                    dbg(&format!("релей {} не отвечает: {}", ip, e));
                    last = e;
                }
            }
        }
        connected.ok_or(last)
    };

    let mut upstream = match upstream {
        Ok(s) => {
            let _ = s.set_nonblocking(false);
            s
        }
        Err(e) => {
            dbg(&format!("dial failed for {}: {}", host, e));
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n");
            return Ok(());
        }
    };

    client.set_read_timeout(None)?;
    client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
    if !leftover.is_empty() {
        upstream.write_all(&leftover)?;
    }

    let mut c2 = client.try_clone()?;
    let mut u2 = upstream.try_clone()?;
    let up = thread::spawn(move || {
        let r = std::io::copy(&mut c2, &mut u2);
        if debug_on() {
            eprintln!("[chai-proxy] client->upstream end: {:?}", r);
        }
        let _ = u2.shutdown(Shutdown::Both);
    });
    let down = std::io::copy(&mut upstream, &mut client);
    if debug_on() {
        eprintln!("[chai-proxy] upstream->client end: {:?}", down);
    }
    let _ = client.shutdown(Shutdown::Both);
    let _ = up.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_header_boundary() {
        let raw = b"CONNECT x:443 HTTP/1.1\r\nHost: x\r\n\r\nrest";
        let end = find_headers_end(raw).unwrap();
        assert_eq!(&raw[end..], b"rest");
        assert_eq!(&raw[..end - 4], b"CONNECT x:443 HTTP/1.1\r\nHost: x");
    }

    #[test]
    fn parses_host_port() {
        assert_eq!(
            split_host_port("example.com:443"),
            Some(("example.com".to_string(), 443))
        );
        assert_eq!(
            split_host_port("[::1]:8443"),
            Some(("::1".to_string(), 8443))
        );
        assert_eq!(split_host_port("nope"), None);
    }

    #[test]
    fn proxy_binds_loopback() {
        let p = Proxy::start(HashMap::new()).unwrap();
        assert!(p.url().starts_with("http://127.0.0.1:"));
        assert!(p.port > 0);
        p.stop();
    }
}
