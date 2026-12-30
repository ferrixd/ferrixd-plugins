//! What the SDK does as well, but with too many instructions for long texts
//! (see [`crate::json`]).

use ferrixd_plugin::{HttpError, raw};

use crate::json::quote;

/// The event of a hook. Empty if it is no UTF-8.
pub fn event<'a>(ptr: i32, len: i32) -> &'a str {
    // SAFETY: hooks pass on what the host called them with, just after it
    // wrote the event there.
    let bytes = unsafe { ferrixd_plugin::payload_bytes(ptr, len) };
    std::str::from_utf8(bytes).unwrap_or("")
}

/// Let the bot speak.
pub fn say(channel: &str, text: &str) -> bool {
    let message = format!(r#"{{"target":{},"text":{}}}"#, quote(channel), quote(text));
    // SAFETY: a buffer that is valid during the call.
    unsafe { raw::bot_say(message.as_ptr(), size(&message)) == 0 }
}

/// Send a request; returns its number.
pub fn request(method: &str, url: &str, token: &str, body: &str) -> Result<i32, HttpError> {
    let request = format!(
        r#"{{"method":"{method}","url":{},"headers":{{"Authorization":{},"Content-Type":"application/json"}},"body":{}}}"#,
        quote(url),
        quote(&format!("Bearer {token}")),
        quote(body)
    );
    // SAFETY: as above.
    match unsafe { raw::http_request(request.as_ptr(), size(&request)) } {
        number if number > 0 => Ok(number),
        -1 => Err(HttpError::NotGranted),
        -3 => Err(HttpError::Busy),
        _ => Err(HttpError::Refused),
    }
}

fn size(text: &str) -> i32 {
    i32::try_from(text.len()).unwrap_or(i32::MAX)
}
