use std::{ffi::c_void, ptr, time::Duration};

pub fn station_id(url: &str) -> Option<&str> {
    let id = url
        .strip_prefix("https://stream.laut.fm/")
        .or_else(|| url.strip_prefix("http://stream.laut.fm/"))?;
    (!id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then_some(id)
}

fn clean(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && *c != '~')
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn label(body: &[u8]) -> Option<(String, String)> {
    let json: serde_json::Value = serde_json::from_slice(body).ok()?;
    let title = clean(json.get("title")?.as_str()?, 160);
    if title.is_empty() {
        return None;
    }
    let artist = clean(
        json.get("artist")
            .and_then(|a| a.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        120,
    );
    Some((title, artist))
}

type Handle = *mut c_void;
#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> Handle;
    fn WinHttpConnect(session: Handle, host: *const u16, port: u16, reserved: u32) -> Handle;
    fn WinHttpOpenRequest(
        connection: Handle,
        method: *const u16,
        path: *const u16,
        version: *const u16,
        referer: *const u16,
        accepts: *const *const u16,
        flags: u32,
    ) -> Handle;
    fn WinHttpSetTimeouts(
        handle: Handle,
        resolve: i32,
        connect: i32,
        send: i32,
        receive: i32,
    ) -> i32;
    fn WinHttpSendRequest(
        request: Handle,
        headers: *const u16,
        length: u32,
        optional: *mut c_void,
        optional_length: u32,
        total: u32,
        context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(request: Handle, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(
        request: Handle,
        info: u32,
        name: *const u16,
        buffer: *mut c_void,
        length: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpReadData(request: Handle, buffer: *mut c_void, size: u32, read: *mut u32) -> i32;
    fn WinHttpCloseHandle(handle: Handle) -> i32;
}
struct Owned(Handle);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn own(handle: Handle) -> Option<Owned> {
    (!handle.is_null()).then_some(Owned(handle))
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub fn fetch(id: &str) -> Option<Vec<u8>> {
    let agent = wide("ScorpionRadio/1.0");
    let host = wide("api.laut.fm");
    let method = wide("GET");
    let path = wide(&format!("/station/{id}/current_song"));
    unsafe {
        let session = own(WinHttpOpen(agent.as_ptr(), 0, ptr::null(), ptr::null(), 0))?;
        if WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 5000) == 0 {
            return None;
        }
        let connection = own(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let request = own(WinHttpOpenRequest(
            connection.0,
            method.as_ptr(),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0x0080_0000,
        ))?;
        if WinHttpSendRequest(request.0, ptr::null(), 0, ptr::null_mut(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0
        {
            return None;
        }
        let mut status = 0u32;
        let mut length = 4;
        if WinHttpQueryHeaders(
            request.0,
            19 | 0x2000_0000,
            ptr::null(),
            (&mut status as *mut u32).cast(),
            &mut length,
            ptr::null_mut(),
        ) == 0
            || status != 200
        {
            return None;
        }
        let mut body = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            if std::time::Instant::now() >= deadline {
                return None;
            }
            let mut chunk = [0u8; 4096];
            let mut read = 0;
            if WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            ) == 0
            {
                return None;
            }
            if read == 0 {
                return Some(body);
            }
            if body.len() + read as usize > 65536 {
                return None;
            }
            body.extend_from_slice(&chunk[..read as usize]);
        }
    }
}

pub fn start(url: &str, base: usize) {
    let Some(id) = station_id(url).map(str::to_owned) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("scorpion-radio-track".into())
        .spawn(move || {
            let mut previous = (String::new(), String::new());
            let mut count = 0;
            let mut last_good = std::time::Instant::now();
            loop {
                let current = fetch(&id).and_then(|body| label(&body));
                let text = if let Some(text) = current {
                    last_good = std::time::Instant::now();
                    text
                } else if last_good.elapsed() > Duration::from_secs(90) {
                    ("Live web radio".to_owned(), String::new())
                } else {
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                };
                if text != previous && count < 4096 {
                    let track_key =
                        crate::menu_text::joaat(&format!("radio_redcore_track_{count}"));
                    let artist_key =
                        crate::menu_text::joaat(&format!("radio_redcore_artist_{count}"));
                    crate::menu_text::provide_global(base, track_key, &text.0);
                    crate::menu_text::provide_global(base, artist_key, &text.1);
                    crate::radio::TRACK_KEY.store(track_key, std::sync::atomic::Ordering::Release);
                    crate::radio::ARTIST_KEY
                        .store(artist_key, std::sync::atomic::Ordering::Release);
                    tracing::info!(track = %text.0, artist = %text.1, "custom radio: provider now playing");
                    previous = text;
                    count += 1;
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "explicit provider connectivity check"]
    fn live_provider_returns_track_fields() {
        let body = fetch("eminem-radio").expect("provider response");
        let (title, artist) = label(&body).expect("provider metadata");
        assert!(!title.is_empty());
        println!("Provider returned: {title} / {artist}");
    }
    #[test]
    fn provider_url_is_restricted() {
        assert_eq!(
            station_id("https://stream.laut.fm/eminem-radio"),
            Some("eminem-radio")
        );
        for bad in [
            "https://stream.laut.fm/../other",
            "https://stream.laut.fm/a?b",
            "https://example.com/a",
            "https://stream.laut.fm/",
        ] {
            assert!(station_id(bad).is_none());
        }
    }
    #[test]
    fn provider_text_is_safe_and_has_no_donor_track() {
        assert_eq!(
            label(br#"{"title":"Mockingbird","artist":{"name":"Eminem"}}"#).unwrap(),
            ("Mockingbird".to_owned(), "Eminem".to_owned())
        );
        assert_eq!(
            label(br#"{"title":"~r~Test\u0000","artist":null}"#).unwrap(),
            ("rTest".to_owned(), String::new())
        );
        assert!(label(br#"{"title":""}"#).is_none());
        assert!(label(b"bad json").is_none());
    }
}
