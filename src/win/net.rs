//! Gets a file over HTTPS, with the proxy settings of Windows. Nothing else in the app uses the
//! network. Errors never contain the address, since a calendar link works like a password.
use super::wide;
use windows::core::{w, Error, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Large calendars are a few megabytes.
const LIMIT: usize = 32 * 1024 * 1024;

struct Handle(*mut std::ffi::c_void);

impl Handle {
    fn new(h: *mut std::ffi::c_void) -> Result<Self, String> {
        if h.is_null() { Err(plain(Error::from_win32())) } else { Ok(Self(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { _ = WinHttpCloseHandle(self.0) };
    }
}

fn plain(e: Error) -> String {
    match e.code().0 as u32 & 0xffff {
        12002 => "The server took too long to answer.".into(),
        12007 | 12029 | 12030 => "The server can't be reached.".into(),
        12175 => "The connection isn't secure.".into(),
        _ => format!("Connection error {:x}.", e.code().0),
    }
}

/// The host, port and path of an `https://` address.
fn split(url: &str) -> Option<(&str, u16, String)> {
    let rest = url.split('#').next()?;
    let rest = rest.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).map(|_| &rest[8..])?;
    let at = rest.find(['/', '?']).unwrap_or(rest.len());
    let (server, path) = rest.split_at(at);
    // A name and password in the address are not supported.
    if server.contains('@') {
        return None;
    }
    let (host, port) = match server.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (server, 443),
    };
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    (!host.is_empty()).then_some((host, port, path))
}

pub fn get(url: &str) -> Result<Vec<u8>, String> {
    get_as(url, concat!("DeskTiles/", env!("CARGO_PKG_VERSION")))
}

fn get_as(url: &str, agent: &str) -> Result<Vec<u8>, String> {
    let (host, port, path) = split(url).ok_or("The address must start with https://")?;
    let (host, path) = (wide(host), wide(&path));
    unsafe {
        let agent = wide(agent);
        let session = Handle::new(WinHttpOpen(
            PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0,
        )).map_err(|e| format!("open 1: {e}"))?;
        _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let connection = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0)).map_err(|e| format!("open 2: {e}"))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0, w!("GET"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE,
        )).map_err(|e| format!("open 3: {e}"))?;
        // Older systems don't know this one, and then the answer just isn't compressed.
        let all = (WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_ne_bytes();
        _ = WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DECOMPRESSION, Some(&all));
        // A calendar needs no cookies.
        let off = WINHTTP_DISABLE_COOKIES.to_ne_bytes();
        _ = WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off));
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|e| format!("step 1: {}", plain(e))).map_err(|e| format!("open 4: {e}"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| format!("step 2: {}", plain(e))).map_err(|e| format!("open 5: {e}"))?;

        let (mut status, mut size) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(request.0, what, PCWSTR::null(), Some(&mut status as *mut _ as _), &mut size, std::ptr::null_mut()).map_err(|e| format!("step 3: {}", plain(e))).map_err(|e| format!("open 6: {e}"))?;
        match status {
            200 => {}
            429 => return Err("Too many requests from your network (error 429).".into()),
            401 | 403 | 404 | 410 => return Err(format!("The server refused the request (error {status}).")),
            _ => return Err(format!("The server answered with error {status}.")),
        }
        let mut out = Vec::new();
        let mut part = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, part.as_mut_ptr() as _, part.len() as u32, &mut read).map_err(|e| format!("step 4: {}", plain(e))).map_err(|e| format!("open 7: {e}"))?;
            if read == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&part[..read as usize]);
            if out.len() > LIMIT {
                return Err("The file is too large.".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use desktiles_core::weather::*;

    /// Needs the internet, so it only runs when asked for: `cargo test live -- --ignored`.
    #[test]
    #[ignore]
    fn gets_live_weather() {
        let search = &searches("Boulder CO")[0];
        let found = get(&format!("https://{SEARCH_HOST}{}", search_path(search))).unwrap();
        let place = pick_place(&found, search).unwrap().unwrap();
        assert_eq!(place.region, "Colorado, United States");
        let answer = get(&format!("https://{FORECAST_HOST}{}", forecast_path(&place))).unwrap();
        println!("{:?}", Weather::parse(&answer).unwrap());
    }

    #[test]
    fn splits_addresses() {
        assert_eq!(split("https://a.b/c?d=1#e"), Some(("a.b", 443, "/c?d=1".into())));
        assert_eq!(split("HTTPS://a.b:8443?x"), Some(("a.b", 8443, "/?x".into())));
        for bad in ["http://a.b/", "https://", "https://me:secret@a.b/", "ftp://a", "é", "https://a.b:99999/"] {
            assert_eq!(split(bad), None, "{bad}");
        }
    }
}

#[cfg(test)]
mod probe {
    use super::*;
    #[test]
    #[ignore]
    fn live_probe() {
        for url in ["https://geocoding-api.open-meteo.com/v1/search?count=50&language=en&format=json&name=Boulder", "https://geocoding-api.open-meteo.com/v1/search?name=Boulder", "https://github.com/"] {
            for agent in ["DeskTiles/0.1.0", "DeskTiles", "DeskTiles/0.1.0", "Other/1.0"] {
                println!("access=get {agent} {url}: {:?}", get_as(url, agent).map(|b| b.len()));
            }
        }
        for host in ["geocoding-api.open-meteo.com", "github.com"] {
            for (access, zip, cookies) in [(4u32, true, true), (4, false, true)] { for time in [false, true] { for size in [8192usize, 65536] {
                let r = unsafe { probe(host, access, zip, cookies, time, size) };
                println!("{host} access={access} zip={zip} nocookies={cookies} time={time} size={size}: {r}");
            }}}
        }
    }
    unsafe fn probe(host: &str, access: u32, zip: bool, cookies: bool, time: bool, buf: usize) -> String {
        let e = |at: &str| { let e = Error::from_win32(); format!("{at}: {:#x} {e}", e.code().0) };
        let h = wide(host);
        let s = WinHttpOpen(w!("DeskTiles"), WINHTTP_ACCESS_TYPE(access), PCWSTR::null(), PCWSTR::null(), 0);
        if s.is_null() { return e("open"); }
        if time { if let Err(e) = WinHttpSetTimeouts(s, 10_000, 10_000, 15_000, 30_000) { return format!("timeouts {:#x}", e.code().0); } }
        let c = WinHttpConnect(s, PCWSTR(h.as_ptr()), 443, 0);
        if c.is_null() { return e("connect"); }
        let r = WinHttpOpenRequest(c, w!("GET"), w!("/v1/search?count=50&language=en&format=json&name=Boulder"), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
        if r.is_null() { return e("request"); }
        let mut out = String::new();
        if zip { out += &format!("zip {:?} ", WinHttpSetOption(Some(r), WINHTTP_OPTION_DECOMPRESSION, Some(&3u32.to_ne_bytes())).map_err(|e| e.code())); }
        if cookies { out += &format!("cookies {:?} ", WinHttpSetOption(Some(r), WINHTTP_OPTION_DISABLE_FEATURE, Some(&WINHTTP_DISABLE_COOKIES.to_ne_bytes())).map_err(|e| e.code())); }
        if let Err(e) = WinHttpSendRequest(r, None, None, 0, 0, 0) { return out + &format!("send {:#x} {e}", e.code().0); }
        if let Err(e) = WinHttpReceiveResponse(r, std::ptr::null_mut()) { return out + &format!("receive {:#x} {e}", e.code().0); }
        let (mut status, mut size) = (0u32, 4u32);
        if let Err(e) = WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut _ as _), &mut size, std::ptr::null_mut()) { return out + &format!("headers {:#x} {e}", e.code().0); }
        out += &format!("status {status} ");
        let mut part = vec![0u8; buf];
        for i in 0..200 {
            let mut read = 0;
            if let Err(e) = WinHttpReadData(r, part.as_mut_ptr() as _, buf as u32, &mut read) { return out + &format!("read #{i} got {read} {:#x} {e}", e.code().0); }
            out += &format!("+{read}");
            if read == 0 { break; }
        }
        out
    }
}
