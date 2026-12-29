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
    let (host, port, path) = split(url).ok_or("The address must start with https://")?;
    let (host, path) = (wide(host), wide(&path));
    unsafe {
        let agent = wide(concat!("DeskTiles/", env!("CARGO_PKG_VERSION")));
        let session = Handle::new(WinHttpOpen(
            PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0,
        ))?;
        _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let connection = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0, w!("GET"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE,
        ))?;
        // Not "deflate" as well: Open-Meteo prefers it for forecasts, and WinHTTP can't read its kind,
        // so every forecast failed. Older systems don't know this option, and get plain answers.
        let gzip = WINHTTP_DECOMPRESSION_FLAG_GZIP.to_ne_bytes();
        _ = WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DECOMPRESSION, Some(&gzip));
        // A calendar needs no cookies.
        let off = WINHTTP_DISABLE_COOKIES.to_ne_bytes();
        _ = WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off));
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(plain)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(plain)?;

        let (mut status, mut size) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(request.0, what, PCWSTR::null(), Some(&mut status as *mut _ as _), &mut size, std::ptr::null_mut())
            .map_err(plain)?;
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
            WinHttpReadData(request.0, part.as_mut_ptr() as _, part.len() as u32, &mut read).map_err(plain)?;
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
