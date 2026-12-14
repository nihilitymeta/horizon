//! UI action: a client tells the server what the player did on the screen it has open. That is
//! a button press, the value of a text field, or a part of a code editor's saved text. The screen is a `<namespace>:<path>` id, as
//! in [`crate::ui_screen`], and a button or a field is a short name of lowercase letters, digits
//! and underscores.
//!
//! A payload is a varint kind, then the kind's parts. Kind 0 is a press: the screen's id as a
//! string, the button's id as a string, then a byte that is 1 when an index follows and 0 when
//! none does, and the index as a varint (at most [`MAX_INDEX`]): which entry of a `list` node
//! the pressed node belongs to. Kind 1 is a text value: the screen's id, the field's
//! id, then the value as a string. Kind 2 is a part of a saved text: the screen's id, the code
//! editor's id, the save's id (a big-endian u32 the client gives each save and the server echoes in
//! the clientbound save result), the document's id (a string the screen's model gave, at most
//! [`MAX_DOCUMENT_BYTES`] bytes of UTF-8 with no control characters; it may be empty), the whole
//! text's length in bytes as a varint (at most [`MAX_SAVE_BYTES`]), this part's offset in it as a
//! varint, then the part's bytes with a varint length (at most [`MAX_SAVE_PART_BYTES`], and not past
//! the whole length). A text longer than one part is sent as consecutive parts; a part may end
//! inside a character. [`save_parts`] cuts a text into them, and the whole text is UTF-8 with no
//! control characters but line feeds and tabs ([`check_save_text`]). Strings have a varint length. The screen is at most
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
pub const VERSION: &str = "5";
/// Bytes in a screen id at most.
pub const MAX_ID_BYTES: usize = 128;
/// Bytes in a button or field id at most.
pub const MAX_BUTTON_BYTES: usize = 32;
/// Bytes in a text field's value at most.
pub const MAX_TEXT_BYTES: usize = 1024;
/// A press's entry index at most.
pub const MAX_INDEX: u32 = 65_535;
/// Bytes in a saved document's id at most.
pub const MAX_DOCUMENT_BYTES: usize = 256;
/// Bytes in a saved text at most: as much as a code editor holds.
pub const MAX_SAVE_BYTES: usize = 256 * 1024;
/// Bytes of a saved text in one part at most, so a part with the longest ids stays within a
/// serverbound custom payload (32767 bytes).
pub const MAX_SAVE_PART_BYTES: usize = 30_000;

/// The kind of a button press.
const PRESS: i32 = 0;
/// The kind of a text field's value.
const TEXT: i32 = 1;
/// The kind of a part of a saved text.
const SAVE: i32 = 2;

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
    /// A part of the text a code editor saves: `part` is the bytes from `offset` of a text of
    /// `total` bytes, for the document `document`. `save` is the client's id for this save, echoed
    /// in the server's save result.
    Save {
        screen: String,
        editor: String,
        save: u32,
        document: String,
        total: u32,
        offset: u32,
        part: Vec<u8>,
    },
}

/// The parts that send `text`, saved from the code editor `editor` for `document`, in order; an
/// error for an id or a text the server would refuse. `save` names this save across its parts.
pub fn save_parts(
    screen: &str,
    editor: &str,
    save: u32,
    document: &str,
    text: &str,
) -> Result<Vec<Message>> {
    check_screen(screen)?;
    check_short("editor", editor)?;
    check_document(document)?;
    check_save_text(text)?;
    let total = text.len() as u32;
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut offset = 0;
    loop {
        let end = (offset + MAX_SAVE_PART_BYTES).min(bytes.len());
        parts.push(Message::Save {
            screen: screen.to_owned(),
            editor: editor.to_owned(),
            save,
            document: document.to_owned(),
            total,
            offset: offset as u32,
            part: bytes[offset..end].to_vec(),
        });
        offset = end;
        if offset >= bytes.len() {
            return Ok(parts);
        }
    }
}

/// A saved text: at most [`MAX_SAVE_BYTES`] bytes, no control characters but line feeds and tabs.
pub fn check_save_text(text: &str) -> Result<()> {
    if text.len() > MAX_SAVE_BYTES {
        return Err(Error::new(format!(
            "ui action: a saved text is longer than {MAX_SAVE_BYTES} bytes"
        )));
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(Error::new(
            "ui action: a saved text has a control character other than a line feed or a tab",
        ));
    }
    Ok(())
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
        Message::Save {
            screen,
            editor,
            save,
            document,
            total,
            offset,
            part,
        } => {
            check_screen(screen)?;
            check_short("editor", editor)?;
            check_document(document)?;
            check_part(*total, *offset, part.len())?;
            w.varint(SAVE);
            w.string(screen);
            w.string(editor);
            w.u32(*save);
            w.string(document);
            w.varint(*total as i32);
            w.varint(*offset as i32);
            w.varint(part.len() as i32);
            w.bytes(part);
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
        SAVE => {
            let screen = read_screen(&mut r)?;
            let editor = read_short(&mut r, "editor")?;
            let save = r.u32()?;
            let len = r.count(MAX_DOCUMENT_BYTES)?;
            let document = std::str::from_utf8(r.bytes(len)?)
                .map_err(|_| Error::new("ui action: document is not UTF-8"))?
                .to_owned();
            check_document(&document)?;
            let total = read_count(&mut r, "total")?;
            let offset = read_count(&mut r, "offset")?;
            let len = r.count(MAX_SAVE_PART_BYTES)?;
            let part = r.bytes(len)?.to_vec();
            check_part(total, offset, part.len())?;
            Message::Save {
                screen,
                editor,
                save,
                document,
                total,
                offset,
                part,
            }
        }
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

/// Reads a varint that is a byte count or offset of a saved text (`what` in errors): 0 to
/// [`MAX_SAVE_BYTES`].
fn read_count(r: &mut Reader<'_>, what: &str) -> Result<u32> {
    let n = r.varint()?;
    match u32::try_from(n) {
        Ok(n) if n as usize <= MAX_SAVE_BYTES => Ok(n),
        _ => Err(Error::new(format!("ui action: save {what} {n}"))),
    }
}

/// An error unless `document` is at most [`MAX_DOCUMENT_BYTES`] bytes with no control character.
fn check_document(document: &str) -> Result<()> {
    if document.len() > MAX_DOCUMENT_BYTES {
        return Err(Error::new(format!(
            "ui action: document is longer than {MAX_DOCUMENT_BYTES} bytes"
        )));
    }
    if document.chars().any(char::is_control) {
        return Err(Error::new("ui action: document has a control character"));
    }
    Ok(())
}

/// An error unless a part of `len` bytes at `offset` fits a saved text of `total` bytes: the text
/// within [`MAX_SAVE_BYTES`], the part within [`MAX_SAVE_PART_BYTES`] and not past the end, and
/// only the part of an empty text empty.
fn check_part(total: u32, offset: u32, len: usize) -> Result<()> {
    let (total, offset) = (total as usize, offset as usize);
    if total > MAX_SAVE_BYTES {
        return Err(Error::new(format!(
            "ui action: a saved text is longer than {MAX_SAVE_BYTES} bytes"
        )));
    }
    if len > MAX_SAVE_PART_BYTES {
        return Err(Error::new(format!(
            "ui action: a save part is longer than {MAX_SAVE_PART_BYTES} bytes"
        )));
    }
    if offset + len > total || (len == 0 && total != 0) {
        return Err(Error::new(format!(
            "ui action: a save part of {len} bytes at {offset} does not fit a text of {total}"
        )));
    }
    Ok(())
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

    #[test]
    fn ui_action_save_parts_carry_a_multiline_text_exactly_and_refuse_what_the_server_would() {
        // Two full parts and a short one, with a three-byte character astride the first boundary.
        let mut text = "a".repeat(MAX_SAVE_PART_BYTES - 1);
        text.push('€');
        text.push_str("\n\tline two\n");
        text.push_str(&"b".repeat(40_000));
        let parts = save_parts("ruby:term", "buffer", 7, "lib/util.lua", &text).expect("parts");
        assert_eq!(parts.len(), 3);
        let mut joined = Vec::new();
        for part in &parts {
            let body = encode(part).expect("a part encodes");
            assert!(body.len() <= 32_767, "a part fits a serverbound payload");
            let Message::Save {
                save,
                document,
                total,
                offset,
                part,
                ..
            } = decode(&body).expect("a part decodes")
            else {
                panic!("not a save part");
            };
            assert_eq!(save, 7);
            assert_eq!(document, "lib/util.lua");
            assert_eq!(
                (total as usize, offset as usize),
                (text.len(), joined.len())
            );
            joined.extend(part);
        }
        assert_eq!(String::from_utf8(joined).expect("UTF-8"), text);
        // A full part with the longest ids still fits a serverbound payload.
        let screen = format!("{}:{}", "n".repeat(63), "p".repeat(64));
        let longest =
            save_parts(&screen, &"e".repeat(32), 7, &"d".repeat(256), &text).expect("parts");
        assert!(encode(&longest[0]).expect("a part encodes").len() <= 32_767);
        assert_eq!(
            save_parts("ruby:term", "buffer", 7, "", "")
                .expect("empty")
                .len(),
            1
        );
        let long = "x".repeat(MAX_SAVE_BYTES + 1);
        assert!(
            save_parts("ruby:term", "buffer", 7, "d", &long).is_err(),
            "too long"
        );
        assert!(
            save_parts("ruby:term", "buffer", 7, "d", "a\rb").is_err(),
            "a carriage return"
        );
        assert!(
            save_parts("ruby:term", "buffer", 7, "d\n", "a").is_err(),
            "a document with a newline"
        );
        let past_the_end = Message::Save {
            screen: "ruby:term".into(),
            editor: "buffer".into(),
            save: 7,
            document: String::new(),
            total: 4,
            offset: 2,
            part: b"abc".to_vec(),
        };
        assert!(encode(&past_the_end).is_err(), "a part past the text's end");
        // A text longer than an editor holds is refused when the server reads it.
        let mut too_long = raw(2, &[b"ruby:term", b"buffer"]);
        too_long.extend_from_slice(&0u32.to_be_bytes());
        too_long.push(0); // the document is empty
        too_long.extend_from_slice(&[0x81, 0x80, 0x10, 0, 0]); // 262,145 bytes, offset 0, an empty part
        assert!(decode(&too_long).is_err(), "a text over 256 KiB");
    }
}
