//! UI action: a client tells the server what the player did on the screen it has open. That is
//! either a button press or the value of a text field. The screen is a `<namespace>:<path>` id, as
//! in [`crate::ui_screen`], and a button or a field is a short name of lowercase letters, digits
//! and underscores.
//!
//! A payload is a varint kind, then the kind's parts. Kind 0 is a press: the screen's id as a
//! string, the button's id as a string, then a byte that is 1 when an index follows and 0 when
//! none does, and the index as a varint (at most [`MAX_INDEX`]): which entry of a `list` node
//! the pressed node belongs to. Kind 1 is a text value: the screen's id, the field's
//! id, then the value as a string. Strings have a varint length. The screen is at most
//! [`MAX_ID_BYTES`] bytes, never empty, with exactly one `:` and a non-empty side on each. A button
//! or a field is 1 to [`MAX_BUTTON_BYTES`] bytes of `[a-z0-9_]`. A value is valid UTF-8 of at most
//! [`MAX_TEXT_BYTES`] bytes with no control characters; it may be empty. An unknown kind and a
//! payload with trailing bytes are refused.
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
pub const VERSION: &str = "3";
/// Bytes in a screen id at most.
pub const MAX_ID_BYTES: usize = 128;
/// Bytes in a button or field id at most.
pub const MAX_BUTTON_BYTES: usize = 32;
/// Bytes in a text field's value at most.
pub const MAX_TEXT_BYTES: usize = 1024;
/// A press's entry index at most.
pub const MAX_INDEX: u32 = 65_535;

/// The kind of a button press.
const PRESS: i32 = 0;
/// The kind of a text field's value.
const TEXT: i32 = 1;

/// Something the player did on an open screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// A button (or a clickable node) pressed on an open screen; `index` is the entry of the
    /// `list` it is in, from 0.
    Press {
        screen: String,
        button: String,
        index: Option<u32>,
    },
    /// The value of a text field on an open screen.
    Text {
        screen: String,
        field: String,
        value: String,
    },
}

/// A message's payload; an error for an id or value the server would refuse.
pub fn encode(message: &Message) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    match message {
        Message::Press {
            screen,
            button,
            index,
        } => {
            check_screen(screen)?;
            check_short("button", button)?;
            w.varint(PRESS);
            w.string(screen);
            w.string(button);
            match index {
                Some(index) => {
                    check_index(*index)?;
                    w.u8(1);
                    w.varint(*index as i32);
                }
                None => w.u8(0),
            }
        }
        Message::Text {
            screen,
            field,
            value,
        } => {
            check_screen(screen)?;
            check_short("field", field)?;
            check_text(value)?;
            w.varint(TEXT);
            w.string(screen);
            w.string(field);
            w.string(value);
        }
    }
    Ok(w.data)
}

/// A payload's message; an error for an unknown kind, a bad id or value, invalid UTF-8, a cut
/// payload or trailing bytes.
pub fn decode(data: &[u8]) -> Result<Message> {
    let mut r = Reader::new(data);
    let message = match r.varint()? {
        PRESS => Message::Press {
            screen: read_screen(&mut r)?,
            button: read_short(&mut r, "button")?,
            index: match r.u8()? {
                0 => None,
                1 => {
                    let index = r.varint()?;
                    let index = u32::try_from(index)
                        .map_err(|_| Error::new(format!("ui action: index {index}")))?;
                    check_index(index)?;
                    Some(index)
                }
                flag => return Err(Error::new(format!("ui action: has-index byte {flag}"))),
            },
        },
        TEXT => Message::Text {
            screen: read_screen(&mut r)?,
            field: read_short(&mut r, "field")?,
            value: read_text(&mut r)?,
        },
        kind => return Err(Error::new(format!("ui action: unknown kind {kind}"))),
    };
    if r.remaining() > 0 {
        return Err(Error::new("ui action: trailing bytes"));
    }
    Ok(message)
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

/// Reads a button or field id: a length within [`MAX_BUTTON_BYTES`], then bytes that pass [`check_short`].
fn read_short(r: &mut Reader<'_>, what: &str) -> Result<String> {
    let len = r.count(MAX_BUTTON_BYTES)?;
    let bytes = r.bytes(len)?;
    let id = std::str::from_utf8(bytes)
        .map_err(|_| Error::new(format!("ui action: {what} is not UTF-8")))?;
    check_short(what, id)?;
    Ok(id.to_owned())
}

/// Reads the value: a length within [`MAX_TEXT_BYTES`], then UTF-8 bytes that pass [`check_text`].
fn read_text(r: &mut Reader<'_>) -> Result<String> {
    let len = r.count(MAX_TEXT_BYTES)?;
    let bytes = r.bytes(len)?;
    let value =
        std::str::from_utf8(bytes).map_err(|_| Error::new("ui action: value is not UTF-8"))?;
    check_text(value)?;
    Ok(value.to_owned())
}

/// An error unless `index` is at most [`MAX_INDEX`].
fn check_index(index: u32) -> Result<()> {
    if index > MAX_INDEX {
        return Err(Error::new(format!(
            "ui action: index {index} is over {MAX_INDEX}"
        )));
    }
    Ok(())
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

/// An error unless `id` (a button or a field, named `what` in errors) is 1 to [`MAX_BUTTON_BYTES`]
/// bytes, each a lowercase letter, a digit or `_`.
fn check_short(what: &str, id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(Error::new(format!("ui action: empty {what}")));
    }
    if id.len() > MAX_BUTTON_BYTES {
        return Err(Error::new(format!(
            "ui action: {what} is longer than {MAX_BUTTON_BYTES} bytes"
        )));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(Error::new(format!("ui action: {what} is not [a-z0-9_]")));
    }
    Ok(())
}

/// An error unless `value` is at most [`MAX_TEXT_BYTES`] bytes with no control character (newline
/// and tab included). An empty value is fine.
fn check_text(value: &str) -> Result<()> {
    if value.len() > MAX_TEXT_BYTES {
        return Err(Error::new(format!(
            "ui action: value is longer than {MAX_TEXT_BYTES} bytes"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(Error::new("ui action: value has a control character"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(screen: &str, button: &str) -> Message {
        Message::Press {
            screen: screen.into(),
            button: button.into(),
            index: None,
        }
    }

    fn text(screen: &str, field: &str, value: &str) -> Message {
        Message::Text {
            screen: screen.into(),
            field: field.into(),
            value: value.into(),
        }
    }

    /// Raw payload bytes: a one-byte kind, then each part as a varint length then its bytes, no checks.
    fn raw(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
        let mut out = vec![kind];
        for &part in parts {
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
    fn ui_action_round_trips_and_encodes_kind_screen_then_button() {
        let message = press("mana:pool", "confirm_2");
        assert_eq!(decode(&encode(&message).unwrap()).unwrap(), message);
        // Kind 0, screen "a:b" as length 3 then bytes, button "c" as length 1 then bytes,
        // has-index 0.
        assert_eq!(
            encode(&press("a:b", "c")).unwrap(),
            [0, 3, b'a', b':', b'b', 1, b'c', 0]
        );
        let longest_screen = format!("a:{}", "x".repeat(MAX_ID_BYTES - 2));
        let longest_button = "z".repeat(MAX_BUTTON_BYTES);
        let edge = press(&longest_screen, &longest_button);
        assert_eq!(decode(&encode(&edge).unwrap()).unwrap(), edge);
    }

    #[test]
    fn ui_action_press_carries_an_index_up_to_the_cap() {
        let at = |index| Message::Press {
            screen: "a:b".into(),
            button: "c".into(),
            index: Some(index),
        };
        // Kind 0, "a:b", "c", has-index 1, then 300 as a varint (0xAC 0x02).
        assert_eq!(
            encode(&at(300)).unwrap(),
            [0, 3, b'a', b':', b'b', 1, b'c', 1, 0xac, 0x02]
        );
        for index in [0, 300, MAX_INDEX] {
            assert_eq!(decode(&encode(&at(index)).unwrap()).unwrap(), at(index));
        }
        assert!(encode(&at(MAX_INDEX + 1)).is_err(), "over the cap");
        // has-index 1, then 65536 (0x80 0x80 0x04).
        assert!(decode(&[0, 3, b'a', b':', b'b', 1, b'c', 1, 0x80, 0x80, 0x04]).is_err());
        // has-index 1, then -1 as a varint.
        assert!(
            decode(&[
                0, 3, b'a', b':', b'b', 1, b'c', 1, 0xff, 0xff, 0xff, 0xff, 0x0f
            ])
            .is_err()
        );
        assert!(
            decode(&[0, 3, b'a', b':', b'b', 1, b'c', 2]).is_err(),
            "has-index 2"
        );
        assert!(
            decode(&[0, 3, b'a', b':', b'b', 1, b'c']).is_err(),
            "no has-index byte"
        );
    }

    #[test]
    fn ui_action_text_round_trips_and_encodes_kind_screen_field_then_value() {
        // Kind 1, screen "a:b", field "c", value "d".
        assert_eq!(
            encode(&text("a:b", "c", "d")).unwrap(),
            [1, 3, b'a', b':', b'b', 1, b'c', 1, b'd']
        );
        let longest_value = "é".repeat(MAX_TEXT_BYTES / 2);
        for value in ["", "héllo ✓", longest_value.as_str()] {
            let message = text("mana:pool", "confirm_2", value);
            assert_eq!(decode(&encode(&message).unwrap()).unwrap(), message);
        }
    }

    #[test]
    fn ui_action_refuses_a_bad_screen_on_encode_and_decode() {
        let too_long = format!("a:{}", "x".repeat(MAX_ID_BYTES - 1));
        for bad in ["", "abc", "a:b:c", "a:b:", ":b", "::", too_long.as_str()] {
            assert!(encode(&press(bad, "ok")).is_err(), "encode {bad:?}");
            assert!(
                decode(&raw(0, &[bad.as_bytes(), b"ok"])).is_err(),
                "decode {bad:?}"
            );
            assert!(
                encode(&text(bad, "ok", "v")).is_err(),
                "encode text {bad:?}"
            );
            assert!(
                decode(&raw(1, &[bad.as_bytes(), b"ok", b"v"])).is_err(),
                "decode text {bad:?}"
            );
        }
        assert!(
            decode(&raw(0, &[&[b'a', b':', 0xff], b"ok"])).is_err(),
            "invalid UTF-8"
        );
    }

    #[test]
    fn ui_action_refuses_a_bad_button_on_encode_and_decode() {
        let too_long = "a".repeat(MAX_BUTTON_BYTES + 1);
        for bad in ["", too_long.as_str(), "Ok", "a-b", "a b", "a.b", "é"] {
            assert!(encode(&press("a:b", bad)).is_err(), "encode {bad:?}");
            assert!(
                decode(&raw(0, &[b"a:b", bad.as_bytes()])).is_err(),
                "decode {bad:?}"
            );
        }
        assert!(
            decode(&raw(0, &[b"a:b", &[0xff]])).is_err(),
            "invalid UTF-8"
        );
    }

    #[test]
    fn ui_action_refuses_a_bad_field_on_encode_and_decode() {
        let too_long = "a".repeat(MAX_BUTTON_BYTES + 1);
        for bad in ["", too_long.as_str(), "Ok", "a-b", "a b", "é"] {
            assert!(encode(&text("a:b", bad, "v")).is_err(), "encode {bad:?}");
            assert!(
                decode(&raw(1, &[b"a:b", bad.as_bytes(), b"v"])).is_err(),
                "decode {bad:?}"
            );
        }
    }

    #[test]
    fn ui_action_refuses_a_bad_text_value_on_encode_and_decode() {
        for bad in ["\n", "\t", "\u{7f}", "a\u{0}b"] {
            assert!(encode(&text("a:b", "c", bad)).is_err(), "encode {bad:?}");
            assert!(
                decode(&raw(1, &[b"a:b", b"c", bad.as_bytes()])).is_err(),
                "decode {bad:?}"
            );
        }
        let too_long = "x".repeat(MAX_TEXT_BYTES + 1);
        assert!(
            encode(&text("a:b", "c", &too_long)).is_err(),
            "encode too long"
        );
        assert!(
            decode(&raw(1, &[b"a:b", b"c", too_long.as_bytes()])).is_err(),
            "decode too long"
        );
        assert!(
            decode(&raw(1, &[b"a:b", b"c", &b"\xff"[..]])).is_err(),
            "invalid UTF-8"
        );
    }

    #[test]
    fn ui_action_unknown_kind_is_refused() {
        assert!(
            decode(&raw(2, &[b"a:b", b"c"])).is_err(),
            "kind 2 with press parts"
        );
        assert!(
            decode(&raw(2, &[b"a:b", b"c", b"d"])).is_err(),
            "kind 2 with text parts"
        );
    }

    #[test]
    fn ui_action_trailing_bytes_are_refused() {
        let mut press_bytes = encode(&press("a:b", "c")).unwrap();
        press_bytes.push(0);
        assert!(decode(&press_bytes).is_err());
        let mut text_bytes = encode(&text("a:b", "c", "d")).unwrap();
        text_bytes.push(0);
        assert!(decode(&text_bytes).is_err());
    }

    #[test]
    fn ui_action_truncated_input_is_refused_at_every_length() {
        for bytes in [
            encode(&press("mana:pool", "confirm")).unwrap(),
            encode(&text("mana:pool", "confirm", "héllo ✓")).unwrap(),
        ] {
            for len in 0..bytes.len() {
                assert!(decode(&bytes[..len]).is_err(), "length {len}");
            }
        }
        assert!(decode(&[]).is_err(), "empty input");
    }
}
