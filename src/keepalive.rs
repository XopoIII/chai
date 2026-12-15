//! TCP keepalive for long-lived proxy tunnels.

use std::net::TcpStream;
/// Enables TCP keepalive on a long-lived tunnel, so an idle HTTP/2 stream is
/// not silently dropped by NAT or a mobile carrier.
pub(crate) fn tune_stream(stream: &TcpStream) {
    #[cfg(windows)]
    tune_stream_windows(stream);
    #[cfg(unix)]
    tune_stream_unix(stream);
    #[cfg(not(any(unix, windows)))]
    let _ = stream;
}

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "std has no stable API for TCP keepalive intervals"
)]
fn tune_stream_windows(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    #[repr(C)]
    struct Keepalive {
        onoff: u32,
        time_ms: u32,
        interval_ms: u32,
    }
    unsafe extern "system" {
        fn WSAIoctl(
            socket: usize,
            code: u32,
            in_buffer: *const std::ffi::c_void,
            in_length: u32,
            out_buffer: *mut std::ffi::c_void,
            out_length: u32,
            returned: *mut u32,
            overlapped: *mut std::ffi::c_void,
            completion: *mut std::ffi::c_void,
        ) -> i32;
    }
    const SIO_KEEPALIVE_VALS: u32 = 0x9800_0004;
    let raw = stream.as_raw_socket() as usize;
    let values = Keepalive {
        onoff: 1,
        time_ms: 30_000,
        interval_ms: 10_000,
    };
    let mut returned = 0u32;
    let _ = unsafe {
        WSAIoctl(
            raw,
            SIO_KEEPALIVE_VALS,
            std::ptr::from_ref(&values).cast(),
            size_of::<Keepalive>() as u32,
            std::ptr::null_mut(),
            0,
            &raw mut returned,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
}

#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "std has no stable API for TCP keepalive intervals"
)]
fn set_socket_option(fd: i32, level: i32, option: i32, value: &i32) {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn setsockopt(
            socket: i32,
            level: i32,
            option: i32,
            value: *const c_void,
            length: u32,
        ) -> i32;
    }
    let _ = unsafe {
        setsockopt(
            fd,
            level,
            option,
            std::ptr::from_ref(value).cast(),
            size_of::<i32>() as u32,
        )
    };
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn tune_stream_unix(_stream: &TcpStream) {}

#[cfg(unix)]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn tune_stream_unix(stream: &TcpStream) {
    use std::os::unix::io::AsRawFd;
    let fd = stream.as_raw_fd();
    let on = 1;
    #[cfg(target_os = "linux")]
    {
        const SOL_SOCKET: i32 = 1;
        const SO_KEEPALIVE: i32 = 9;
        const IPPROTO_TCP: i32 = 6;
        const TCP_KEEPIDLE: i32 = 4;
        const TCP_KEEPINTVL: i32 = 5;
        const TCP_KEEPCNT: i32 = 6;
        set_socket_option(fd, SOL_SOCKET, SO_KEEPALIVE, &on);
        set_socket_option(fd, IPPROTO_TCP, TCP_KEEPIDLE, &30);
        set_socket_option(fd, IPPROTO_TCP, TCP_KEEPINTVL, &10);
        set_socket_option(fd, IPPROTO_TCP, TCP_KEEPCNT, &3);
    }
    #[cfg(target_os = "macos")]
    {
        const SOL_SOCKET: i32 = 0xffff;
        const SO_KEEPALIVE: i32 = 0x8;
        set_socket_option(fd, SOL_SOCKET, SO_KEEPALIVE, &on);
    }
}
