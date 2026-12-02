//! UI action: a client tells the server that a button was pressed on the screen it has open.
//! The screen is a `<namespace>:<path>` id, as in [`crate::ui_screen`], and the button is a
//! short name of lowercase letters, digits and underscores.
//!
//! A payload is the screen's id as a string, then the button's id as a string. Ids are
//! strings with a varint length. The screen is at most [`MAX_ID_BYTES`] bytes, never empty,
//! with exactly one `:` and a non-empty side on each. The button is 1 to [`MAX_BUTTON_BYTES`]
//! bytes of `[a-z0-9_]`. A payload with trailing bytes is refused.
//!
//! The channel is an engine declaration in the negotiated payload table
//! (docs/design/mod-api/typed-payloads.md): only a peer that offers it at [`VERSION`] is
//! sent anything.
use crate::{
    Error, Result,
    buf::{Reader, Writer},
};

/// The custom payload channel, serverbound only: the server sends nothing back on it.
pub const CHANNEL: &str = "horizon:ui_action";
/// The channel's exact declaration version in the negotiated table.
pub const VERSION: &str = "1";
/// Bytes in a screen id at most.
pub const MAX_ID_BYTES: usize = 128;
/// Bytes in a button id at most.
pub const MAX_BUTTON_BYTES: usize = 32;

/// A button pressed on an open screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub screen: String,
    pub button: String,
}

/// An action's payload; an error for an id the server would refuse.
pub fn encode(action: &Action) -> Result<Vec<u8>> {
    check_screen(&action.screen)?;
    check_button(&action.button)?;
    let mut w = Writer::new();
    w.string(&action.screen);
    w.string(&action.button);
    Ok(w.data)
}

/// A payload's action; an error for a bad id, invalid UTF-8, a cut payload or trailing bytes.
pub fn decode(data: &[u8]) -> Result<Action> {
    let mut r = Reader::new(data);
    let screen = read_screen(&mut r)?;
    let button = read_button(&mut r)?;
    if r.remaining() > 0 {
        return Err(Error::new("ui action: trailing bytes"));
    }
    Ok(Action { screen, button })
}

/// Reads the screen id: a length within [`MAX_ID_BYTES`], then UTF-8 bytes that pass [`check_screen`].
fn read_screen(r: &mut Reader<'_>) -> Result<String> {
    let len = r.count(MAX_ID_BYTES)?;
    let bytes = r.bytes(len)?;
    let screen =
        std::str::from_utf8(bytes).map_err(|_| Error::new("ui action: screen is not UTF-8"))?;
    check_screen(screen)?;
    Ok(screen.to_owned())
}

/// Reads the button id: a length within [`MAX_BUTTON_BYTES`], then bytes that pass [`check_button`].
fn read_button(r: &mut Reader<'_>) -> Result<String> {
    let len = r.count(MAX_BUTTON_BYTES)?;
    let bytes = r.bytes(len)?;
    let button =
        std::str::from_utf8(bytes).map_err(|_| Error::new("ui action: button is not UTF-8"))?;
    check_button(button)?;
    Ok(button.to_owned())
}

/// An error unless `screen` is a non-empty `<namespace>:<path>` of at most [`MAX_ID_BYTES`].
fn check_screen(screen: &str) -> Result<()> {
    if screen.is_empty() {
        return Err(Error::new("ui action: empty screen"));
    }
    if screen.len() > MAX_ID_BYTES {
        return Err(Error::new(format!(
            "ui action: screen is longer than {MAX_ID_BYTES} bytes"
        )));
    }
    let mut parts = screen.split(':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(namespace), Some(path), None) if !namespace.is_empty() && !path.is_empty() => Ok(()),
        _ => Err(Error::new("ui action: screen is not namespace:path")),
    }
}

/// An error unless `button` is 1 to [`MAX_BUTTON_BYTES`] bytes, each a lowercase letter, a digit or `_`.
fn check_button(button: &str) -> Result<()> {
    if button.is_empty() {
        return Err(Error::new("ui action: empty button"));
    }
    if button.len() > MAX_BUTTON_BYTES {
        return Err(Error::new(format!(
            "ui action: button is longer than {MAX_BUTTON_BYTES} bytes"
        )));
    }
    if !button
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(Error::new("ui action: button is not [a-z0-9_]"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(screen: &str, button: &str) -> Action {
        Action {
            screen: screen.into(),
            button: button.into(),
        }
    }

    /// Raw payload bytes: each part as a varint length then its bytes, no checks.
    fn raw(screen: &[u8], button: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for part in [screen, button] {
            let mut n = part.len();
            while n >= 0x80 {
                out.push((n as u8 & 0x7f) | 0x80);
                n >>= 7;
            }
            out.push(n as u8);
            out.extend_from_slice(part);
        }
        out
    }

    #[test]
    fn ui_action_round_trips_and_encodes_screen_then_button() {
        let message = action("mana:pool", "confirm_2");
        assert_eq!(decode(&encode(&message).unwrap()).unwrap(), message);
        // Screen "a:b" as length 3 then bytes, button "c" as length 1 then bytes.
        assert_eq!(
            encode(&action("a:b", "c")).unwrap(),
            [3, b'a', b':', b'b', 1, b'c']
        );
        let longest_screen = format!("a:{}", "x".repeat(MAX_ID_BYTES - 2));
        let longest_button = "z".repeat(MAX_BUTTON_BYTES);
        let edge = action(&longest_screen, &longest_button);
        assert_eq!(decode(&encode(&edge).unwrap()).unwrap(), edge);
    }

    #[test]
    fn ui_action_refuses_a_bad_screen_on_encode_and_decode() {
        let too_long = format!("a:{}", "x".repeat(MAX_ID_BYTES - 1));
        for bad in ["", "abc", "a:b:c", "a:b:", ":b", "::", too_long.as_str()] {
            assert!(encode(&action(bad, "ok")).is_err(), "encode {bad:?}");
            assert!(
                decode(&raw(bad.as_bytes(), b"ok")).is_err(),
                "decode {bad:?}"
            );
        }
        assert!(
            decode(&raw(&[b'a', b':', 0xff], b"ok")).is_err(),
            "invalid UTF-8"
        );
    }

    #[test]
    fn ui_action_refuses_a_bad_button_on_encode_and_decode() {
        let too_long = "a".repeat(MAX_BUTTON_BYTES + 1);
        for bad in ["", too_long.as_str(), "Ok", "a-b", "a b", "a.b", "é"] {
            assert!(encode(&action("a:b", bad)).is_err(), "encode {bad:?}");
            assert!(
                decode(&raw(b"a:b", bad.as_bytes())).is_err(),
                "decode {bad:?}"
            );
        }
        assert!(decode(&raw(b"a:b", &[0xff])).is_err(), "invalid UTF-8");
    }

    #[test]
    fn ui_action_trailing_bytes_are_refused() {
        let mut bytes = encode(&action("a:b", "c")).unwrap();
        bytes.push(0);
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn ui_action_truncated_input_is_refused_at_every_length() {
        let bytes = encode(&action("mana:pool", "confirm")).unwrap();
        for len in 0..bytes.len() {
            assert!(decode(&bytes[..len]).is_err(), "length {len}");
        }
        assert!(decode(&[]).is_err(), "empty input");
    }
}
