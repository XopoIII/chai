//! TCP dialing for relay and direct tunnel targets.

use std::io::{Error, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Upper bound on one dial, in seconds.
const DIAL: u64 = 10;

pub(super) fn address(address: &str, port: u16) -> std::io::Result<TcpStream> {
    if let Some(proxy) = crate::warp::proxy() {
        return socks5(proxy, address, port);
    }
    let socket = if let Ok(parsed) = address.parse::<IpAddr>() {
        SocketAddr::new(parsed, port)
    } else {
        format!("{address}:{port}")
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| Error::other("relay address did not resolve"))?
    };
    TcpStream::connect_timeout(&socket, Duration::from_secs(DIAL))
}

/// Opens a relay TCP connection through the configured loopback SOCKS5 proxy
/// (an external WARP MASQUE client).
fn socks5(proxy: SocketAddr, address: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut stream = TcpStream::connect_timeout(&proxy, Duration::from_secs(DIAL))?;
    let timeout = Some(Duration::from_secs(DIAL));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    // Greeting: version 5, one method, no authentication.
    stream.write_all(&[0x05, 0x01, 0x00])?;
    let mut greeting = [0u8; 2];
    stream.read_exact(&mut greeting)?;
    if greeting != [0x05, 0x00] {
        return Err(Error::other("WARP SOCKS5 proxy refused the handshake"));
    }
    let mut request = vec![0x05, 0x01, 0x00];
    match address.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            request.push(0x01);
            request.extend_from_slice(&ip.octets());
        }
        Ok(IpAddr::V6(ip)) => {
            request.push(0x04);
            request.extend_from_slice(&ip.octets());
        }
        Err(_) => {
            if address.len() > 255 {
                return Err(Error::other("relay host name is too long for SOCKS5"));
            }
            request.push(0x03);
            request.push(address.len() as u8);
            request.extend_from_slice(address.as_bytes());
        }
    }
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request)?;
    let mut reply = [0u8; 4];
    stream.read_exact(&mut reply)?;
    if reply[0] != 0x05 || reply[1] != 0x00 {
        return Err(Error::other(format!(
            "WARP SOCKS5 proxy could not reach {address}:{port} (code {})",
            reply[1]
        )));
    }
    let extra = match reply[3] {
        0x01 => 4 + 2,
        0x04 => 16 + 2,
        0x03 => {
            let mut length = [0u8; 1];
            stream.read_exact(&mut length)?;
            usize::from(length[0]) + 2
        }
        _ => {
            return Err(Error::other(
                "WARP SOCKS5 proxy returned an invalid address",
            ));
        }
    };
    let mut bind = vec![0u8; extra];
    stream.read_exact(&mut bind)?;
    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)?;
    Ok(stream)
}

pub(super) fn direct(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut last = Error::other("no addresses");
    for socket in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&socket, Duration::from_secs(DIAL)) {
            Ok(stream) => return Ok(stream),
            Err(failure) => last = failure,
        }
    }
    Err(last)
}
