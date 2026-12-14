//! UI screen: a Horizon server asks a client to open a mod's screen, to close the one it has
//! open, or to change the open screen's model. The screen and its theme are `<namespace>:<path>`
//! ids.
//!
//! A payload is a varint kind. Open (0) then the screen's id as a string, a byte that is 1
//! when a theme follows and 0 when none does, then the theme's id if there is one. Close (1)
//! has nothing more. Model (2) is a network NBT compound, the patch: each of its top-level keys
//! replaces that key of the open screen's model (an Open starts it empty). Ids are at most
//! [`MAX_ID_BYTES`] bytes, never empty, with exactly one `:` and a non-empty side on each. A
//! Model payload is at most [`MAX_MODEL_BYTES`]. A payload with trailing bytes is refused.
//! SaveResult (3) answers one code-editor save: the save's id as a big-endian u32, then a byte
//! that is 1 when the server accepted the whole save and 0 when it refused it.
//!
//! The channel is an engine declaration in the negotiated payload table
//! (docs/design/mod-api/typed-payloads.md): only a peer that offers it at [`VERSION`] is
//! sent anything.
use horizon_core::nbt::{self, Compound, Tag};

use crate::{
    Error, Result,
    buf::{Reader, Writer},
};

/// The custom payload channel, clientbound only: a client sends nothing back.
pub const CHANNEL: &str = "horizon:ui_screen";
/// The channel's exact declaration version in the negotiated table.
pub const VERSION: &str = "3";
/// Bytes in a screen or theme id at most.
pub const MAX_ID_BYTES: usize = 128;
/// Bytes in a Model payload at most: under a clientbound custom payload's 1 MiB, with room for
/// the packet's channel name.
pub const MAX_MODEL_BYTES: usize = 1_040_000;

/// A UI screen message.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// Open `screen`, with `theme` if one is given.
    Open {
        screen: String,
        theme: Option<String>,
    },
    /// Close the open screen.
    Close,
    /// Replace the open screen's model keys that `patch` names.
    Model { patch: Compound },
    /// The server's answer to one code-editor save: `saved` is true when the whole text arrived and
    /// was accepted, false when it was refused (rate, unknown editor, broken parts or bad text).
    SaveResult { save: u32, saved: bool },
}

/// A message's payload; an error for an id the client would refuse.
pub fn encode(message: &Message) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    match message {
        Message::Open { screen, theme } => {
            check_id("screen", screen)?;
            w.varint(0);
            w.string(screen);
            match theme {
                Some(theme) => {
                    check_id("theme", theme)?;
                    w.u8(1);
                    w.string(theme);
                }
                None => w.u8(0),
            }
        }
        Message::Close => w.varint(1),
        Message::Model { patch } => {
            w.varint(2);
            let tag = Tag::Compound(patch.clone());
            nbt::write_network_into(&tag, model_limits(), &mut w.data)
                .map_err(|e| Error::new(format!("ui screen: model: {e}")))?;
            if w.data.len() > MAX_MODEL_BYTES {
                return Err(Error::new(format!(
                    "ui screen: model is longer than {MAX_MODEL_BYTES} bytes"
                )));
            }
        }
        Message::SaveResult { save, saved } => {
            w.varint(3);
            w.u32(*save);
            w.u8(u8::from(*saved));
        }
    }
    Ok(w.data)
}

/// A payload's message; an error for an unknown kind, a bad id, a has-theme byte other
/// than 0 or 1, invalid UTF-8, a model that is not a compound or is too long, a cut payload
/// or trailing bytes.
pub fn decode(data: &[u8]) -> Result<Message> {
    let mut r = Reader::new(data);
    let message = match r.varint()? {
        0 => {
            let screen = read_id(&mut r, "screen")?;
            let theme = match r.u8()? {
                0 => None,
                1 => Some(read_id(&mut r, "theme")?),
                flag => return Err(Error::new(format!("ui screen: has-theme byte {flag}"))),
            };
            Message::Open { screen, theme }
        }
        1 => Message::Close,
        2 => {
            if data.len() > MAX_MODEL_BYTES {
                return Err(Error::new(format!(
                    "ui screen: model is longer than {MAX_MODEL_BYTES} bytes"
                )));
            }
            match r.nbt_within(model_limits())? {
                Tag::Compound(patch) => Message::Model { patch },
                _ => return Err(Error::new("ui screen: model is not a compound")),
            }
        }
        3 => {
            let save = r.u32()?;
            let saved = match r.u8()? {
                0 => false,
                1 => true,
                flag => return Err(Error::new(format!("ui screen: saved byte {flag}"))),
            };
            Message::SaveResult { save, saved }
        }
        kind => return Err(Error::new(format!("ui screen: kind {kind}"))),
    };
    if r.remaining() > 0 {
        return Err(Error::new("ui screen: trailing bytes"));
    }
    Ok(message)
}

/// The NBT limits of a model, both ways.
fn model_limits() -> nbt::Limits {
    nbt::Limits::network()
}

/// Reads one id: a length within [`MAX_ID_BYTES`], then UTF-8 bytes that pass [`check_id`].
fn read_id(r: &mut Reader<'_>, what: &str) -> Result<String> {
    let len = r.count(MAX_ID_BYTES)?;
    let bytes = r.bytes(len)?;
    let id = std::str::from_utf8(bytes)
        .map_err(|_| Error::new(format!("ui screen: {what} is not UTF-8")))?;
    check_id(what, id)?;
    Ok(id.to_owned())
}

/// An error unless `id` is a non-empty `<namespace>:<path>` of at most [`MAX_ID_BYTES`].
fn check_id(what: &str, id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(Error::new(format!("ui screen: empty {what}")));
    }
    if id.len() > MAX_ID_BYTES {
        return Err(Error::new(format!(
            "ui screen: {what} is longer than {MAX_ID_BYTES} bytes"
        )));
    }
    let mut parts = id.split(':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(namespace), Some(path), None) if !namespace.is_empty() && !path.is_empty() => Ok(()),
        _ => Err(Error::new(format!(
            "ui screen: {what} is not namespace:path"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(screen: &str, theme: Option<&str>) -> Message {
        Message::Open {
            screen: screen.into(),
            theme: theme.map(Into::into),
        }
    }

    #[test]
    fn ui_screen_round_trips_open_with_and_without_a_theme_and_close() {
        for message in [
            open("mana:pool", None),
            open("mana:pool", Some("mana:dark")),
            Message::Close,
        ] {
            assert_eq!(decode(&encode(&message).unwrap()).unwrap(), message);
        }
        // Kind 0, the screen as length then bytes, has-theme 0.
        assert_eq!(
            encode(&open("a:b", None)).unwrap(),
            [0, 3, b'a', b':', b'b', 0]
        );
        assert_eq!(encode(&Message::Close).unwrap(), [1]);
    }

    #[test]
    fn ui_screen_id_length_is_bounded_in_both_directions() {
        let longest = format!("a:{}", "x".repeat(MAX_ID_BYTES - 2));
        assert_eq!(longest.len(), MAX_ID_BYTES);
        assert!(decode(&encode(&open(&longest, Some(&longest))).unwrap()).is_ok());
        let too_long = format!("a:{}", "x".repeat(MAX_ID_BYTES - 1));
        assert!(encode(&open(&too_long, None)).is_err(), "screen");
        assert!(encode(&open("a:b", Some(&too_long))).is_err(), "theme");
        // Kind 0, a length of 129 (two varint bytes), then the bytes.
        let mut bytes = vec![0, 0x81, 0x01];
        bytes.extend(too_long.as_bytes());
        bytes.push(0);
        assert!(decode(&bytes).is_err(), "decode");
    }

    #[test]
    fn ui_screen_refuses_an_empty_id_or_one_without_exactly_one_colon() {
        for bad in ["", "abc", ":b", "a:", "a:b:c", "::"] {
            assert!(encode(&open(bad, None)).is_err(), "screen {bad:?}");
            assert!(encode(&open("a:b", Some(bad))).is_err(), "theme {bad:?}");
        }
        assert!(encode(&open("a:b", Some(""))).is_err(), "empty theme");
        // Decode refuses the same ids: kind 0, screen "abc", has-theme 0.
        assert!(decode(&[0, 3, b'a', b'b', b'c', 0]).is_err());
        // Kind 0, screen "a:b:c", has-theme 0.
        assert!(decode(&[0, 5, b'a', b':', b'b', b':', b'c', 0]).is_err());
        // Kind 0, empty screen, has-theme 0.
        assert!(decode(&[0, 0, 0]).is_err());
    }

    #[test]
    fn ui_screen_decode_refuses_a_bad_flag_an_unknown_kind_and_invalid_utf8() {
        let mut bytes = encode(&open("a:b", None)).unwrap();
        let last = bytes.len() - 1;
        bytes[last] = 2;
        assert!(decode(&bytes).is_err(), "has-theme byte 2");
        assert!(decode(&[2]).is_err(), "unknown kind");
        assert!(decode(&[5, 0, 0]).is_err(), "unknown kind 5");
        // Kind 0, screen of three bytes "a:" then 0xFF, has-theme 0.
        assert!(
            decode(&[0, 3, b'a', b':', 0xff, 0]).is_err(),
            "invalid UTF-8"
        );
    }

    #[test]
    fn ui_screen_truncated_input_is_refused_at_every_length() {
        for message in [
            open("mana:pool", None),
            open("mana:pool", Some("mana:dark")),
            model(),
            Message::SaveResult {
                save: 7,
                saved: true,
            },
        ] {
            let bytes = encode(&message).unwrap();
            for len in 0..bytes.len() {
                assert!(
                    decode(&bytes[..len]).is_err(),
                    "length {len} of {message:?}"
                );
            }
            assert_eq!(decode(&bytes).unwrap(), message);
        }
    }

    fn model() -> Message {
        let row: Compound = [
            ("name".into(), Tag::String("startup.lua".into())),
            ("selected".into(), Tag::Byte(1)),
        ]
        .into();
        let patch: Compound = [
            ("title".into(), Tag::String("circuit 1a2b".into())),
            ("files".into(), Tag::List(vec![Tag::Compound(row)])),
        ]
        .into();
        Message::Model { patch }
    }

    #[test]
    fn ui_screen_save_result_round_trips_and_checks_its_flag() {
        for saved in [false, true] {
            let message = Message::SaveResult { save: 7, saved };
            let bytes = encode(&message).unwrap();
            assert_eq!(bytes[0], 3, "kind 3");
            assert_eq!(decode(&bytes).unwrap(), message);
        }
        let mut bytes = encode(&Message::SaveResult {
            save: 7,
            saved: true,
        })
        .unwrap();
        *bytes.last_mut().unwrap() = 2;
        assert!(decode(&bytes).is_err(), "saved byte 2");
    }

    #[test]
    fn ui_screen_model_round_trips_and_must_be_a_compound_within_the_cap() {
        let message = model();
        let bytes = encode(&message).unwrap();
        assert_eq!(bytes[0], 2, "kind 2");
        assert_eq!(decode(&bytes).unwrap(), message);
        // Kind 2, then a network string tag (8) "x": not a compound.
        assert!(decode(&[2, 8, 0, 1, b'x']).is_err(), "a string");
        // Kind 2, then no tag (0).
        assert!(decode(&[2, 0]).is_err(), "no tag");
        let big: Compound = [(
            "text".into(),
            Tag::List(vec![Tag::String("x".repeat(30_000).as_str().into()); 40]),
        )]
        .into();
        assert!(encode(&Message::Model { patch: big }).is_err(), "too long");
    }

    #[test]
    fn ui_screen_trailing_bytes_are_refused() {
        for message in [
            open("a:b", None),
            open("a:b", Some("c:d")),
            Message::Close,
            model(),
        ] {
            let mut bytes = encode(&message).unwrap();
            bytes.push(0);
            assert!(decode(&bytes).is_err(), "trailing byte after {message:?}");
        }
    }
}
