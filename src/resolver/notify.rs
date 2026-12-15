//! Notify the Windows DNS client cache that NRPT policy changed.
/// Asks the Windows DNS client service to reload NRPT policy and forget cached
/// unreachable loopback servers. The cmdlets update the registry, but Dnscache
/// can keep using an old policy or a cached negative state until these calls.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "dnsapi.dll has no std API for notifying the DNS client policy cache"
)]
pub(super) fn dnscache() {
    use std::ffi::c_void;
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> isize;
        fn GetModuleHandleW(name: *const u16) -> isize;
        fn GetProcAddress(module: isize, name: *const u8) -> *const c_void;
        fn FreeLibrary(module: isize) -> i32;
    }
    type Notify = unsafe extern "system" fn(u32, *const c_void) -> u32;
    type Flush = unsafe extern "system" fn() -> u32;

    let wide: Vec<u16> = "dnsapi.dll\0".encode_utf16().collect();
    let (module, loaded_here) = unsafe {
        let existing = GetModuleHandleW(wide.as_ptr());
        if existing == 0 {
            (LoadLibraryW(wide.as_ptr()), true)
        } else {
            (existing, false)
        }
    };
    if module == 0 {
        return;
    }
    unsafe {
        let notify = GetProcAddress(module, c"DnsNotifyResolver".as_ptr().cast());
        if !notify.is_null() {
            let call: Notify = std::mem::transmute(notify);
            let _ = call(0, std::ptr::null());
        }
        let flush = GetProcAddress(module, c"FlushDnsPolicyUnreachableStatus".as_ptr().cast());
        if !flush.is_null() {
            let call: Flush = std::mem::transmute(flush);
            let _ = call();
        }
        if loaded_here {
            let _ = FreeLibrary(module);
        }
    }
}
