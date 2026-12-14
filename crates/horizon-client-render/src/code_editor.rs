//! A declared screen's `code_editor` node (docs/event-horizon/design-ui-screens.md): a multi-line
//! text buffer edited on the client, with a caret, a selection, undo and redo; the colours of a small
//! tokenizer per language (Lua first); and its painting, a gutter of line numbers beside the text,
//! scrolled in both directions. The game keeps one [`Buffer`] per editor of the open screen and
//! sends its text only when the screen saves it.

use crate::declared_screen::CodeEditorStyle;
use crate::screen_draw::{self as d, Draw, Measure};
use crate::screen_fonts::{self, Look};
use crate::text::Text;
use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;

/// The most bytes an editor holds; typing and pasting past it keep what fits.
pub const MAX_BYTES: usize = horizon_protocol::ui_action::MAX_SAVE_BYTES;
/// The most undo steps kept.
const MAX_UNDO: usize = 256;
/// Lines the wheel scrolls per notch.
const WHEEL_LINES: f32 = 3.0;

/// A place in the text: a line, and a column counted in characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

/// What an edit was, so that typing a word is one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Type,
    Delete,
    Other,
}

#[derive(Clone, Debug)]
struct Snapshot {
    lines: Vec<String>,
    caret: Pos,
    anchor: Option<Pos>,
    id: u64,
}

/// The text of one editor and where its caret is.
#[derive(Clone, Debug)]
pub struct Buffer {
    lines: Vec<String>,
    caret: Pos,
    /// The other end of the selection, when there is one.
    anchor: Option<Pos>,
    /// The column up and down aim for, kept across short lines.
    goal: Option<usize>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last: Option<Edit>,
    /// Which text this is: every edit makes a new id, undo brings an old one back.
    id: u64,
    next_id: u64,
    /// The id of the text that was loaded.
    saved: u64,
    pub tab_size: usize,
    /// How far the text is scrolled, in the screen's units: right, down.
    pub scroll: [f32; 2],
    /// A mouse button held since a press in the text: moving it selects.
    pub dragging: bool,
    colours: RefCell<Option<(u64, String, Vec<Vec<(Range<usize>, Token)>>)>>,
    /// The widest line's width in GUI pixels, for the text `id` drawn in a face with a tab size.
    widest: RefCell<Option<(u64, Face, usize, f32)>>,
}

impl Buffer {
    pub fn new(text: &str, tab_size: usize) -> Self {
        let mut buffer = Self {
            lines: vec![String::new()],
            caret: Pos::default(),
            anchor: None,
            goal: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last: None,
            id: 0,
            next_id: 1,
            saved: 0,
            tab_size: tab_size.clamp(1, 8),
            scroll: [0.0; 2],
            dragging: false,
            colours: RefCell::new(None),
            widest: RefCell::new(None),
        };
        buffer.load(text);
        buffer
    }

    /// Replaces the text with `text` as loaded: no undo, not dirty, the caret at the start.
    pub fn load(&mut self, text: &str) {
        let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.len() > MAX_BYTES {
            let mut end = MAX_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        self.lines = text.split('\n').map(clean).collect();
        self.caret = Pos::default();
        self.anchor = None;
        self.goal = None;
        self.undo.clear();
        self.redo.clear();
        self.last = None;
        self.id = self.fresh_id();
        self.saved = self.id;
        self.scroll = [0.0; 2];
    }

    fn fresh_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// The text, lines joined by `\n`.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn caret(&self) -> Pos {
        self.caret
    }

    /// Whether the text differs from what was loaded (undo back to it is clean).
    pub fn dirty(&self) -> bool {
        self.id != self.saved
    }

    /// The id of the current text: every edit makes a new one, undo brings an old one back.
    pub fn version(&self) -> u64 {
        self.id
    }

    /// Marks the text of `version` as saved, when it is still the current one. An acknowledgement of
    /// an older save therefore cannot clear the dirty bit after later typing (or a reload).
    pub fn mark_saved(&mut self, version: u64) {
        if self.id == version {
            self.saved = version;
        }
    }

    /// The selected range, start first, when something is selected.
    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let anchor = self.anchor.filter(|a| *a != self.caret)?;
        Some((anchor.min(self.caret), anchor.max(self.caret)))
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection()?;
        Some(self.slice(a, b))
    }

    fn slice(&self, a: Pos, b: Pos) -> String {
        if a.line == b.line {
            let line = &self.lines[a.line];
            return line[byte(line, a.col)..byte(line, b.col)].to_owned();
        }
        let mut out = self.lines[a.line][byte(&self.lines[a.line], a.col)..].to_owned();
        for line in &self.lines[a.line + 1..b.line] {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        out.push_str(&self.lines[b.line][..byte(&self.lines[b.line], b.col)]);
        out
    }

    fn line_chars(&self, line: usize) -> usize {
        self.lines[line].chars().count()
    }

    fn bytes(&self) -> usize {
        self.lines.iter().map(|l| l.len() + 1).sum::<usize>() - 1
    }

    /// Keeps the state before an edit for undo; a run of typing (or of deleting) is one step,
    /// broken at whitespace.
    fn checkpoint(&mut self, edit: Edit, breaks: bool) {
        if self.last != Some(edit) || edit == Edit::Other || breaks {
            self.undo.push(Snapshot {
                lines: self.lines.clone(),
                caret: self.caret,
                anchor: self.anchor,
                id: self.id,
            });
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = Some(edit);
        self.id = self.fresh_id();
    }

    /// Removes the selection's text, the caret at its start.
    fn take_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        let tail = self.lines[b.line][byte(&self.lines[b.line], b.col)..].to_owned();
        let line = &mut self.lines[a.line];
        line.truncate(byte(line, a.col));
        line.push_str(&tail);
        self.lines.drain(a.line + 1..=b.line);
        self.caret = a;
        self.anchor = None;
        true
    }

    fn splice(&mut self, text: &str) {
        let room = MAX_BYTES.saturating_sub(self.bytes());
        let mut text = text;
        if text.len() > room {
            let mut end = room;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text = &text[..end];
        }
        let Pos { line, col } = self.caret;
        let at = byte(&self.lines[line], col);
        let tail = self.lines[line].split_off(at);
        let mut parts = text.split('\n');
        let first = clean(parts.next().unwrap_or(""));
        self.lines[line].push_str(&first);
        let mut caret = Pos {
            line,
            col: col + first.chars().count(),
        };
        for (i, part) in parts.enumerate() {
            let part = clean(part);
            caret = Pos {
                line: line + 1 + i,
                col: part.chars().count(),
            };
            self.lines.insert(caret.line, part);
        }
        self.lines[caret.line].push_str(&tail);
        self.caret = caret;
        self.goal = None;
    }

    /// Types `text` over the selection. Tabs and line breaks are kept; other control
    /// characters are dropped.
    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.is_empty() {
            return;
        }
        let spaced = text.chars().any(char::is_whitespace);
        self.checkpoint(Edit::Type, spaced || self.selection().is_some());
        self.take_selection();
        self.splice(&text);
        if spaced {
            // The next word is a step of its own.
            self.last = None;
        }
    }

    /// Enter: a new line indented as the caret's line is.
    pub fn newline(&mut self) {
        let line = &self.lines[self.caret.line];
        let indent: String = line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let indent: String = indent.chars().take(self.caret.col).collect();
        self.insert(&format!("\n{indent}"));
    }

    /// Tab: spaces to the next tab stop, or every selected line indented by one stop.
    pub fn tab(&mut self) {
        match self.selection() {
            Some((a, b)) if a.line != b.line => {
                let pad = " ".repeat(self.tab_size);
                if self.bytes() + pad.len() * (b.line - a.line + 1) > MAX_BYTES {
                    // The indent would take the text past its cap: nothing changes.
                    return;
                }
                self.checkpoint(Edit::Other, true);
                for line in a.line..=b.line {
                    self.lines[line].insert_str(0, &pad);
                }
                let shift = |p: Pos| Pos {
                    line: p.line,
                    col: p.col + self.tab_size,
                };
                self.anchor = self.anchor.map(shift);
                self.caret = shift(self.caret);
            }
            _ => {
                let n = self.tab_size - self.caret.col % self.tab_size;
                self.insert(&" ".repeat(n));
            }
        }
    }

    /// Shift+Tab: the caret's line, or every selected line, loses up to one stop of indent.
    pub fn untab(&mut self) {
        let (first, last) = match self.selection() {
            Some((a, b)) => (a.line, b.line),
            None => (self.caret.line, self.caret.line),
        };
        self.checkpoint(Edit::Other, true);
        for line in first..=last {
            let text = &mut self.lines[line];
            let n = text
                .chars()
                .take(self.tab_size)
                .take_while(|c| *c == ' ')
                .count()
                .max(usize::from(text.starts_with('\t')));
            text.drain(..n);
            for p in [Some(&mut self.caret), self.anchor.as_mut()]
                .into_iter()
                .flatten()
            {
                if p.line == line {
                    p.col = p.col.saturating_sub(n);
                }
            }
        }
    }

    /// Backspace: the selection, else the character (or with `word`, the word) before the caret.
    pub fn backspace(&mut self, word: bool) {
        if self.selection().is_none() {
            if self.caret == Pos::default() {
                return;
            }
            let to = if word {
                self.word_left(self.caret)
            } else {
                self.left(self.caret)
            };
            self.checkpoint(Edit::Delete, false);
            self.anchor = Some(to);
        } else {
            self.checkpoint(Edit::Delete, true);
        }
        self.take_selection();
        self.goal = None;
    }

    /// Delete: the selection, else the character (or with `word`, the word) after the caret.
    pub fn delete(&mut self, word: bool) {
        if self.selection().is_none() {
            let end = self.end_of_text();
            if self.caret == end {
                return;
            }
            let to = if word {
                self.word_right(self.caret)
            } else {
                self.right(self.caret)
            };
            self.checkpoint(Edit::Delete, false);
            self.anchor = Some(to);
        } else {
            self.checkpoint(Edit::Delete, true);
        }
        self.take_selection();
        self.goal = None;
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Pos::default());
        self.caret = self.end_of_text();
    }

    /// Ctrl+X: the selected text, removed.
    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected_text()?;
        self.checkpoint(Edit::Other, true);
        self.take_selection();
        Some(text)
    }

    /// Ctrl+K: the current line, including its line break, removed to the clipboard as one undo
    /// step. On the last line the break before it goes instead, so the line still leaves whole.
    pub fn cut_line(&mut self) -> Option<String> {
        if self.lines.len() == 1 {
            if self.lines[0].is_empty() {
                return None;
            }
            self.anchor = Some(Pos::default());
            self.caret = self.end_of_text();
            return self.cut();
        }
        let line = self.caret.line;
        if line + 1 < self.lines.len() {
            self.anchor = Some(Pos { line, col: 0 });
            self.caret = Pos {
                line: line + 1,
                col: 0,
            };
        } else {
            self.anchor = Some(Pos {
                line: line - 1,
                col: self.line_chars(line - 1),
            });
            self.caret = Pos {
                line,
                col: self.line_chars(line),
            };
        }
        self.cut()
    }

    /// The byte offset of `p` in [`Self::text`].
    fn offset_of(&self, p: Pos) -> usize {
        self.lines[..p.line]
            .iter()
            .map(|line| line.len() + 1)
            .sum::<usize>()
            + byte(&self.lines[p.line], p.col)
    }

    /// The position of byte `offset` of [`Self::text`] (its end for an offset past the text).
    fn pos_at(&self, offset: usize) -> Pos {
        let mut start = 0;
        for (line, text) in self.lines.iter().enumerate() {
            let end = start + text.len();
            if offset <= end {
                let col = text[..offset - start].chars().count();
                return Pos { line, col };
            }
            start = end + 1;
        }
        self.end_of_text()
    }

    /// Finds the next occurrence of `query` from the end of the selection (or the caret), wrapping
    /// to the start; selects it and leaves the caret at its end. Whether one was found.
    pub fn find_next(&mut self, query: &str) -> bool {
        if query.is_empty() {
            return false;
        }
        let text = self.text();
        let start = self.selection().map_or_else(
            || self.offset_of(self.caret),
            |(_, end)| self.offset_of(end),
        );
        let found = text[start..]
            .find(query)
            .map(|at| start + at)
            .or_else(|| text[..start].find(query));
        let Some(at) = found else {
            return false;
        };
        self.anchor = Some(self.pos_at(at));
        self.caret = self.pos_at(at + query.len());
        self.goal = None;
        self.last = None;
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else {
            return false;
        };
        let now = self.restore(s);
        self.redo.push(now);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else {
            return false;
        };
        let now = self.restore(s);
        self.undo.push(now);
        true
    }

    fn restore(&mut self, s: Snapshot) -> Snapshot {
        let now = Snapshot {
            lines: std::mem::replace(&mut self.lines, s.lines),
            caret: self.caret,
            anchor: self.anchor,
            id: self.id,
        };
        self.caret = s.caret;
        self.anchor = s.anchor;
        self.id = s.id;
        self.last = None;
        self.goal = None;
        now
    }

    fn end_of_text(&self) -> Pos {
        let line = self.lines.len() - 1;
        Pos {
            line,
            col: self.line_chars(line),
        }
    }

    fn left(&self, p: Pos) -> Pos {
        if p.col > 0 {
            Pos {
                line: p.line,
                col: p.col - 1,
            }
        } else if p.line > 0 {
            Pos {
                line: p.line - 1,
                col: self.line_chars(p.line - 1),
            }
        } else {
            p
        }
    }

    fn right(&self, p: Pos) -> Pos {
        if p.col < self.line_chars(p.line) {
            Pos {
                line: p.line,
                col: p.col + 1,
            }
        } else if p.line + 1 < self.lines.len() {
            Pos {
                line: p.line + 1,
                col: 0,
            }
        } else {
            p
        }
    }

    fn word_left(&self, p: Pos) -> Pos {
        if p.col == 0 {
            return self.left(p);
        }
        let chars: Vec<char> = self.lines[p.line].chars().collect();
        let mut col = p.col;
        while col > 0 && chars[col - 1].is_whitespace() {
            col -= 1;
        }
        if col > 0 {
            let class = word_class(chars[col - 1]);
            while col > 0 && word_class(chars[col - 1]) == class {
                col -= 1;
            }
        }
        Pos { line: p.line, col }
    }

    fn word_right(&self, p: Pos) -> Pos {
        let chars: Vec<char> = self.lines[p.line].chars().collect();
        if p.col >= chars.len() {
            return self.right(p);
        }
        let mut col = p.col;
        let class = word_class(chars[col]);
        while col < chars.len() && word_class(chars[col]) == class {
            col += 1;
        }
        while col < chars.len() && chars[col].is_whitespace() {
            col += 1;
        }
        Pos { line: p.line, col }
    }

    fn place(&mut self, to: Pos, select: bool) {
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = to;
        self.last = None;
    }

    /// A move of the caret, extending the selection with `select`. Left and right with nothing held
    /// drop a selection at its edge, as text editors do.
    pub fn go(&mut self, motion: Motion, select: bool) {
        let p = self.caret;
        let vertical = matches!(motion, Motion::Up(_) | Motion::Down(_));
        let to = match motion {
            Motion::Left { word } => match self.selection() {
                Some((a, _)) if !select && !word => a,
                _ if word => self.word_left(p),
                _ => self.left(p),
            },
            Motion::Right { word } => match self.selection() {
                Some((_, b)) if !select && !word => b,
                _ if word => self.word_right(p),
                _ => self.right(p),
            },
            Motion::Up(n) | Motion::Down(n) => {
                let goal = *self.goal.get_or_insert(p.col);
                let line = if matches!(motion, Motion::Up(_)) {
                    p.line.saturating_sub(n)
                } else {
                    (p.line + n).min(self.lines.len() - 1)
                };
                if line == p.line {
                    // The first or last line: up goes to its start, down to its end.
                    let col = if matches!(motion, Motion::Up(_)) {
                        0
                    } else {
                        self.line_chars(line)
                    };
                    Pos { line, col }
                } else {
                    Pos {
                        line,
                        col: goal.min(self.line_chars(line)),
                    }
                }
            }
            Motion::Home => {
                // The first character that is not indent, then the line's start.
                let indent = self.lines[p.line]
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .count();
                Pos {
                    line: p.line,
                    col: if p.col == indent { 0 } else { indent },
                }
            }
            Motion::End => Pos {
                line: p.line,
                col: self.line_chars(p.line),
            },
            Motion::Start => Pos::default(),
            Motion::Finish => self.end_of_text(),
        };
        let goal = self.goal;
        self.place(to, select);
        self.goal = if vertical { goal } else { None };
    }

    /// A press in the text at `at` (clamped into it); Shift extends the selection.
    pub fn click(&mut self, at: Pos, select: bool) {
        let at = self.clamp(at);
        self.place(at, select);
        self.goal = None;
    }

    /// The mouse dragged to `at` with the button held: the selection follows it.
    pub fn drag(&mut self, at: Pos) {
        let at = self.clamp(at);
        self.place(at, true);
    }

    fn clamp(&self, at: Pos) -> Pos {
        let line = at.line.min(self.lines.len() - 1);
        Pos {
            line,
            col: at.col.min(self.line_chars(line)),
        }
    }

    /// The line and column of the caret, counted from 1 (`@editor.line`, `@editor.col`).
    pub fn status(&self) -> (usize, usize) {
        (self.caret.line + 1, self.caret.col + 1)
    }

    /// Each line's coloured runs for `language`, worked out again only after an edit.
    pub fn colours(&self, language: &str) -> std::cell::Ref<'_, Vec<Vec<(Range<usize>, Token)>>> {
        let stale = self
            .colours
            .borrow()
            .as_ref()
            .is_none_or(|(id, lang, _)| *id != self.id || lang != language);
        if stale {
            let runs = match language {
                "lua" => lua(&self.lines),
                _ => self.lines.iter().map(|_| Vec::new()).collect(),
            };
            *self.colours.borrow_mut() = Some((self.id, language.to_owned(), runs));
        }
        std::cell::Ref::map(self.colours.borrow(), |c| &c.as_ref().unwrap().2)
    }
}

/// A caret move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left { word: bool },
    Right { word: bool },
    Up(usize),
    Down(usize),
    Home,
    End,
    Start,
    Finish,
}

fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| *c == '\t' || !c.is_control())
        .collect()
}

/// The byte index of character `col` in `s` (its end past the last).
fn byte(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(i, _)| i)
}

fn word_class(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' {
        0
    } else if c.is_whitespace() {
        1
    } else {
        2
    }
}

/// What a run of text is, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Keyword,
    Builtin,
    Function,
    String,
    Number,
    Comment,
}

const LUA_KEYWORDS: &[&str] = &[
    "and", "break", "continue", "do", "else", "elseif", "end", "false", "for", "function", "goto",
    "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];
const LUA_BUILTINS: &[&str] = &[
    "assert",
    "coroutine",
    "error",
    "getmetatable",
    "ipairs",
    "math",
    "next",
    "os",
    "pairs",
    "pcall",
    "print",
    "rawequal",
    "rawget",
    "rawlen",
    "rawset",
    "require",
    "select",
    "self",
    "setmetatable",
    "string",
    "table",
    "tonumber",
    "tostring",
    "type",
    "unpack",
    "utf8",
    "xpcall",
];

/// Where a line ends inside a long comment or string: its bracket's level (`[==[` is 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    Comment(usize),
    String(usize),
}

/// A long bracket's level when `[` at `i` opens one (`[[`, `[=[`...), with its length.
fn long_open(b: &[u8], i: usize) -> Option<(usize, usize)> {
    let mut j = i + 1;
    while b.get(j) == Some(&b'=') {
        j += 1;
    }
    (b.get(i) == Some(&b'[') && b.get(j) == Some(&b'[')).then_some((j - i - 1, j + 1 - i))
}

/// The byte after the `]=*]` of `level` closing a long bracket from `from`, if this line has it.
fn long_close(b: &[u8], from: usize, level: usize) -> Option<usize> {
    let mut i = from;
    while i < b.len() {
        if b[i] == b']' {
            let mut j = i + 1;
            while b.get(j) == Some(&b'=') {
                j += 1;
            }
            if j - i - 1 == level && b.get(j) == Some(&b']') {
                return Some(j + 1);
            }
        }
        i += 1;
    }
    None
}

/// Lua's colours, line by line: keywords, builtins, strings, numbers, comments, and as functions
/// the names that are called, declared with `function`, or anywhere a declared function's name is.
pub fn lua(lines: &[String]) -> Vec<Vec<(Range<usize>, Token)>> {
    // Names are kept as bare identifiers first; a second pass knows every declared function.
    enum Raw {
        Token(Token),
        Name,
    }
    let mut open = None;
    let mut declared: HashSet<&str> = HashSet::new();
    let mut raw: Vec<Vec<(Range<usize>, Raw)>> = Vec::with_capacity(lines.len());
    for line in lines {
        let b = line.as_bytes();
        let mut runs = Vec::new();
        let mut i = 0;
        if let Some(o) = open {
            let (level, token) = match o {
                Open::Comment(l) => (l, Token::Comment),
                Open::String(l) => (l, Token::String),
            };
            match long_close(b, 0, level) {
                Some(end) => {
                    runs.push((0..end, Raw::Token(token)));
                    i = end;
                    open = None;
                }
                None => {
                    runs.push((0..b.len(), Raw::Token(token)));
                    raw.push(runs);
                    continue;
                }
            }
        }
        let mut after_function = false;
        while i < b.len() {
            let c = b[i];
            let start = i;
            if c == b'-' && b.get(i + 1) == Some(&b'-') {
                if let Some((level, len)) = long_open(b, i + 2) {
                    match long_close(b, i + 2 + len, level) {
                        Some(end) => i = end,
                        None => {
                            i = b.len();
                            open = Some(Open::Comment(level));
                        }
                    }
                    runs.push((start..i, Raw::Token(Token::Comment)));
                    continue;
                }
                runs.push((start..b.len(), Raw::Token(Token::Comment)));
                break;
            }
            if c == b'['
                && let Some((level, len)) = long_open(b, i)
            {
                match long_close(b, i + len, level) {
                    Some(end) => i = end,
                    None => {
                        i = b.len();
                        open = Some(Open::String(level));
                    }
                }
                runs.push((start..i, Raw::Token(Token::String)));
                continue;
            }
            if c == b'"' || c == b'\'' || c == b'`' {
                i += 1;
                while i < b.len() && b[i] != c {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                runs.push((start..i, Raw::Token(Token::String)));
                continue;
            }
            if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
                i += 1;
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric()
                        || b[i] == b'.'
                        || b[i] == b'_'
                        || ((b[i] == b'+' || b[i] == b'-')
                            && matches!(b[i - 1], b'e' | b'E' | b'p' | b'P')
                            && !b[start..i].starts_with(b"0x")))
                {
                    i += 1;
                }
                runs.push((start..i, Raw::Token(Token::Number)));
                continue;
            }
            if c.is_ascii_alphabetic() || c == b'_' {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let word = &line[start..i];
                let next = b[i..].iter().find(|c| !c.is_ascii_whitespace()).copied();
                if LUA_KEYWORDS.contains(&word) {
                    runs.push((start..i, Raw::Token(Token::Keyword)));
                    after_function = word == "function";
                    continue;
                }
                if after_function {
                    // `function a.b:c(...)`: each part of the name.
                    declared.insert(word);
                    runs.push((start..i, Raw::Token(Token::Function)));
                    if !matches!(next, Some(b'.' | b':')) {
                        after_function = false;
                    }
                    continue;
                }
                let token = if LUA_BUILTINS.contains(&word) {
                    Raw::Token(Token::Builtin)
                } else if matches!(next, Some(b'(' | b'"' | b'\'' | b'{')) {
                    Raw::Token(Token::Function)
                } else {
                    // `name = function`: a declaration as well.
                    let rest = line[i..].trim_start();
                    if let Some(value) = rest.strip_prefix('=')
                        && !value.starts_with('=')
                        && value.trim_start().starts_with("function")
                    {
                        declared.insert(word);
                    }
                    Raw::Name
                };
                runs.push((start..i, token));
                continue;
            }
            if !matches!(c, b'.' | b':' | b' ' | b'\t') {
                after_function = false;
            }
            i += line[i..].chars().next().map_or(1, char::len_utf8);
        }
        raw.push(runs);
    }
    raw.into_iter()
        .zip(lines)
        .map(|(runs, line)| {
            runs.into_iter()
                .filter_map(|(range, raw)| match raw {
                    Raw::Token(t) => Some((range, t)),
                    Raw::Name => declared
                        .contains(&line[range.clone()])
                        .then_some((range, Token::Function)),
                })
                .collect()
        })
        .collect()
}

/// How an editor's text is drawn: a TrueType font from the screen's mod, or the game's own font.
#[derive(Clone, Debug, PartialEq)]
pub enum Face {
    /// A registered font (`screen_fonts`) at a size in GUI pixels.
    Font { id: String, size: f32 },
    /// The vanilla font, 8 GUI pixels high.
    Vanilla,
}

impl Face {
    /// How wide `text` is drawn, in GUI pixels; a tab is `tab` spaces.
    pub fn width(&self, m: &Measure, text: &str, tab: usize) -> f32 {
        let text = expand(text, tab);
        match self {
            Face::Font { id, size } => {
                screen_fonts::measure(id, *size, &text).map_or(0.0, |(w, _)| w)
            }
            Face::Vanilla => m.width_str(&text) as f32,
        }
    }

    /// The height of a line of text, in GUI pixels.
    fn line(&self) -> f32 {
        match self {
            Face::Font { id, size } => screen_fonts::measure(id, *size, "M").map_or(*size, |m| m.1),
            Face::Vanilla => 9.0,
        }
    }

    fn size(&self) -> f32 {
        match self {
            Face::Font { size, .. } => *size,
            Face::Vanilla => 8.0,
        }
    }

    fn draw(&self, out: &mut Vec<Draw>, text: &str, tab: usize, (x, y): (f32, f32), color: u32) {
        let text = expand(text, tab);
        match self {
            Face::Font { id, size } => out.push(Draw::Look(Look::Text {
                text,
                font: id.clone(),
                size: *size,
                x,
                y,
                color,
            })),
            Face::Vanilla => d::text(
                out,
                Text::literal(&text),
                x.round() as i32,
                y.round() as i32,
                color as i32,
                false,
            ),
        }
    }
}

fn expand(text: &str, tab: usize) -> String {
    if text.contains('\t') {
        text.replace('\t', &" ".repeat(tab))
    } else {
        text.to_owned()
    }
}

/// Where an editor's parts are, in GUI pixels: its box, the line pitch, the inset of its text, the
/// gutter's width and where its numbers end.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub rect: [f32; 4],
    /// GUI pixels per unit of the screen.
    pub unit: f32,
    pub face: Face,
    pub line: f32,
    /// Top, right, bottom, left.
    pub padding: [f32; 4],
    pub gutter: f32,
    numbers_end: f32,
}

impl View {
    /// The view of an editor of `lines` lines in `rect`. `line_height` and `padding` are in GUI
    /// pixels when the screen gives them.
    pub fn new(
        rect: [f32; 4],
        unit: f32,
        face: Face,
        line_height: Option<f32>,
        padding: [f32; 4],
        m: &Measure,
        lines: usize,
    ) -> Self {
        let size = face.size();
        let line = line_height.unwrap_or((face.line() * 1.5).round().max(1.0));
        // Room for at least two digits; the gutter grows with the line count.
        let digits = lines.max(10).to_string().len();
        let numbers = face.width(m, &"0".repeat(digits), 1);
        let left = (size * 1.85).round();
        let right = (size * 1.3).round();
        Self {
            rect,
            unit,
            face,
            line,
            padding,
            gutter: left + numbers + right,
            numbers_end: left + numbers,
        }
    }

    /// The text's area: right of the gutter, inside the padding.
    fn text_area(&self) -> [f32; 4] {
        let [x, y, w, h] = self.rect;
        let [top, right, bottom, left] = self.padding;
        let x0 = x + self.gutter + left;
        [
            x0,
            y + top,
            (x + w - right - x0).max(0.0),
            (h - top - bottom).max(0.0),
        ]
    }

    /// The farthest the text scrolls, in screen units: right, down.
    fn max_scroll(&self, buffer: &Buffer, m: &Measure) -> [f32; 2] {
        let [_, _, w, h] = self.text_area();
        let widest = self.widest(buffer, m);
        let tall = buffer.lines.len() as f32 * self.line;
        [
            ((widest + self.line - w) / self.unit).max(0.0),
            ((tall - h) / self.unit).max(0.0),
        ]
    }

    /// The widest line's width, measured again only when the text, the face or the tab size
    /// changed since the last time.
    fn widest(&self, buffer: &Buffer, m: &Measure) -> f32 {
        let mut cached = buffer.widest.borrow_mut();
        if let Some((id, face, tab, width)) = &*cached
            && (*id, face, *tab) == (buffer.id, &self.face, buffer.tab_size)
        {
            return *width;
        }
        let width = buffer
            .lines
            .iter()
            .map(|l| self.face.width(m, l, buffer.tab_size))
            .fold(0.0_f32, f32::max);
        *cached = Some((buffer.id, self.face.clone(), buffer.tab_size, width));
        width
    }

    fn clamp(&self, buffer: &mut Buffer, m: &Measure) {
        let max = self.max_scroll(buffer, m);
        for (s, max) in buffer.scroll.iter_mut().zip(max) {
            *s = s.clamp(0.0, max);
        }
    }

    /// Scrolls so the caret is in sight.
    pub fn reveal(&self, buffer: &mut Buffer, m: &Measure) {
        let [_, _, w, h] = self.text_area();
        let caret = buffer.caret;
        let line = &buffer.lines[caret.line];
        let x = self
            .face
            .width(m, &line[..byte(line, caret.col)], buffer.tab_size);
        let y = caret.line as f32 * self.line;
        let [sx, sy] = buffer.scroll.map(|s| s * self.unit);
        let margin = self.face.width(m, "    ", 1);
        let sx = if x < sx {
            (x - margin).max(0.0)
        } else if x > sx + w - margin {
            x - w + margin
        } else {
            sx
        };
        let sy = if y < sy {
            y
        } else if y + self.line > sy + h {
            y + self.line - h
        } else {
            sy
        };
        buffer.scroll = [sx / self.unit, sy / self.unit];
        self.clamp(buffer, m);
    }

    /// [`Buffer::find_next`] and, when it finds the match, scrolls it into sight.
    pub fn find_next(&self, buffer: &mut Buffer, m: &Measure, query: &str) -> bool {
        let found = buffer.find_next(query);
        if found {
            self.reveal(buffer, m);
        }
        found
    }

    /// The wheel: `lines` notches down (negative up), and `across` notches right.
    pub fn wheel(&self, buffer: &mut Buffer, m: &Measure, lines: f32, across: f32) {
        let step = WHEEL_LINES * self.line / self.unit;
        buffer.scroll[1] -= lines * step;
        buffer.scroll[0] -= across * step;
        self.clamp(buffer, m);
    }

    /// The line and column under the mouse at `(x, y)` in GUI pixels; a press left of a line's text
    /// is its start, below the last line the end of the text.
    pub fn hit(&self, buffer: &Buffer, m: &Measure, (x, y): (f32, f32)) -> Pos {
        let [tx, ty, _, _] = self.text_area();
        let [sx, sy] = buffer.scroll.map(|s| s * self.unit);
        let row = ((y - ty + sy) / self.line).floor();
        if row < 0.0 {
            return Pos::default();
        }
        let line = row as usize;
        if line >= buffer.lines.len() {
            let last = buffer.lines.len() - 1;
            return Pos {
                line: last,
                col: buffer.line_chars(last),
            };
        }
        let at = x - tx + sx;
        let text = &buffer.lines[line];
        let mut col = 0;
        let mut before = 0.0;
        for (i, (b, ch)) in text.char_indices().enumerate() {
            let after = self
                .face
                .width(m, &text[..b + ch.len_utf8()], buffer.tab_size);
            if at < (before + after) / 2.0 {
                return Pos { line, col: i };
            }
            before = after;
            col = i + 1;
        }
        Pos { line, col }
    }

    /// Whether `(x, y)` in GUI pixels is on the editor.
    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        let [rx, ry, w, h] = self.rect;
        x >= rx && y >= ry && x < rx + w && y < ry + h
    }

    /// Draws the editor: its fill, the caret line, the selection, the coloured text, the gutter and
    /// its numbers, and while it has the focus the caret (blinking, `blink` ms since the focus
    /// came or the caret moved).
    pub fn draw(
        &self,
        out: &mut Vec<Draw>,
        buffer: &Buffer,
        m: &Measure,
        style: &CodeEditorStyle,
        language: &str,
        focus: Option<u64>,
    ) {
        let [x, y, w, h] = self.rect;
        let fill = |out: &mut Vec<Draw>, r: [f32; 4], color: i32| {
            if (color as u32) >> 24 != 0 && r[2] > 0.0 && r[3] > 0.0 {
                out.push(Draw::Look(Look::Shape {
                    rect: r,
                    radius: [0.0; 4],
                    fill: color as u32,
                    border: 0,
                    widths: [0.0; 4],
                }));
            }
        };
        fill(out, self.rect, style.fill);
        fill(out, [x, y, self.gutter.min(w), h], style.gutter);
        let clip = |out: &mut Vec<Draw>, [cx, cy, cw, ch]: [f32; 4]| {
            out.push(Draw::Scissor {
                x0: cx.floor() as i32,
                y0: cy.floor() as i32,
                x1: (cx + cw).ceil() as i32,
                y1: (cy + ch).ceil() as i32,
            });
        };
        clip(out, self.rect);
        let [tx, ty, tw, th] = self.text_area();
        let [sx, sy] = buffer.scroll.map(|s| s * self.unit);
        let first = (sy / self.line).floor().max(0.0) as usize;
        let rows = ((th / self.line).ceil() as usize + 1).min(buffer.lines.len());
        let last = (first + rows).min(buffer.lines.len());
        let top = |line: usize| ty + line as f32 * self.line - sy;
        let text_y = (self.line - self.face.line()) / 2.0;
        let tab = buffer.tab_size;
        let caret = buffer.caret;
        // The caret line's fill, across the gutter too.
        fill(out, [x, top(caret.line), w, self.line], style.current_line);
        // The numbers, right-aligned in the gutter.
        for line in first..last {
            let n = (line + 1).to_string();
            let color = if line == caret.line {
                style.line_number_current
            } else {
                style.line_number
            };
            let nx = x + self.numbers_end - self.face.width(m, &n, 1);
            self.face
                .draw(out, &n, 1, (nx, top(line) + text_y), color as u32);
        }
        out.push(Draw::NoScissor);
        clip(out, [tx - self.padding[3], y, tw + self.padding[3], h]);
        let xs =
            |line: &str, col: usize| tx - sx + self.face.width(m, &line[..byte(line, col)], tab);
        if let Some((a, b)) = buffer.selection() {
            let space = self.face.width(m, " ", 1);
            for line in a.line.max(first)..=b.line.min(last.saturating_sub(1)) {
                let text = &buffer.lines[line];
                let from = if line == a.line { a.col } else { 0 };
                let (to, newline) = if line == b.line {
                    (b.col, 0.0)
                } else {
                    (text.chars().count(), space)
                };
                let x0 = xs(text, from);
                let x1 = xs(text, to) + newline;
                fill(out, [x0, top(line), x1 - x0, self.line], style.selection);
            }
        }
        let colours = buffer.colours(language);
        for line in first..last {
            let text = &buffer.lines[line];
            let ly = top(line) + text_y;
            let mut at = 0;
            let runs = colours.get(line).map_or(&[][..], Vec::as_slice);
            for (range, token) in runs
                .iter()
                .map(|(r, t)| (r.clone(), Some(*t)))
                .chain(std::iter::once((text.len()..text.len(), None)))
            {
                if at < range.start {
                    let x0 = tx - sx + self.face.width(m, &text[..at], tab);
                    self.face.draw(
                        out,
                        &text[at..range.start],
                        tab,
                        (x0, ly),
                        style.color as u32,
                    );
                }
                if let Some(token) = token {
                    let color = match token {
                        Token::Keyword => style.keyword,
                        Token::Builtin => style.builtin,
                        Token::Function => style.function,
                        Token::String => style.string,
                        Token::Number => style.number,
                        Token::Comment => style.comment,
                    };
                    let x0 = tx - sx + self.face.width(m, &text[..range.start], tab);
                    self.face
                        .draw(out, &text[range.clone()], tab, (x0, ly), color as u32);
                }
                at = range.end;
            }
        }
        if let Some(blink) = focus
            && blink / 500 % 2 == 0
        {
            let text = &buffer.lines[caret.line];
            let (width, height, cy) = if style.caret_style == "block" {
                let next = text[byte(text, caret.col)..].chars().next();
                let width = next.map_or_else(
                    || self.face.width(m, " ", tab),
                    |c| self.face.width(m, &c.to_string(), tab),
                );
                (width.max(1.0), self.line, top(caret.line))
            } else {
                let width = (self.face.size() * 0.15).max(1.0);
                let height = (self.face.size() * 1.15).min(self.line);
                (width, height, top(caret.line) + (self.line - height) / 2.0)
            };
            fill(out, [xs(text, caret.col), cy, width, height], style.caret);
        }
        out.push(Draw::NoScissor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize, col: usize) -> Pos {
        Pos { line, col }
    }

    /// Queuing a save cannot confirm a write: dirty stays set until reload or undo to the loaded text.
    #[test]
    fn dirty_clears_only_on_reload_or_undo_to_loaded() {
        let mut b = Buffer::new("a", 4);
        assert!(!b.dirty());
        b.insert("b");
        assert!(b.dirty());
        b.load("ab");
        assert!(!b.dirty(), "reload establishes a new clean baseline");
        b.insert("c");
        assert!(b.dirty());
        assert!(b.undo());
        assert!(!b.dirty(), "undo back to the loaded text is clean");
    }

    /// Ctrl+K removes the current line, line break included, as one undo step; the last line takes
    /// the break before it.
    #[test]
    fn cut_line_removes_the_line_as_one_undo_step() {
        let mut b = Buffer::new("one\ntwo\nthree", 4);
        b.go(Motion::Down(1), false);
        assert_eq!(b.cut_line().as_deref(), Some("two\n"));
        assert_eq!(b.text(), "one\nthree");
        assert_eq!(b.caret(), at(1, 0));
        assert!(b.undo());
        assert_eq!(b.text(), "one\ntwo\nthree");

        let mut last = Buffer::new("one\ntwo", 4);
        last.go(Motion::Finish, false);
        assert_eq!(last.cut_line().as_deref(), Some("\ntwo"));
        assert_eq!(last.text(), "one");
        assert_eq!(last.caret(), at(0, 3));
        assert!(last.undo());
        assert_eq!(last.text(), "one\ntwo");

        let mut only = Buffer::new("abc", 4);
        assert_eq!(only.cut_line().as_deref(), Some("abc"));
        assert_eq!(only.text(), "");
        assert!(only.undo());
        assert_eq!(only.text(), "abc");
        let mut empty = Buffer::new("", 4);
        assert_eq!(empty.cut_line(), None);
    }

    /// Find selects the next match, wraps to the first, and reports when there is none.
    #[test]
    fn find_next_selects_each_match_and_wraps() {
        let mut b = Buffer::new("alpha beta alpha", 4);
        assert!(b.find_next("alpha"));
        assert_eq!(b.selection(), Some((at(0, 0), at(0, 5))));
        assert!(b.find_next("alpha"));
        assert_eq!(b.selection(), Some((at(0, 11), at(0, 16))));
        assert!(b.find_next("alpha"), "wraps to the first");
        assert_eq!(b.selection(), Some((at(0, 0), at(0, 5))));
        assert!(!b.find_next("gamma"));
        assert!(!b.find_next(""));
    }

    /// Typing, a new line that keeps the indent, word deletes and tab stops, and undo and redo by
    /// steps: a typed word is one, and undoing back to the loaded text is clean again.
    #[test]
    fn editing_keeps_indent_and_undoes_by_steps() {
        let mut b = Buffer::new("local door = 1\n  if door then", 2);
        b.go(Motion::Finish, false);
        b.newline();
        b.insert("door");
        b.insert(":");
        b.insert("open()");
        assert_eq!(b.lines()[2], "  door:open()");
        assert_eq!(b.status(), (3, 14));
        assert!(b.dirty());
        // A run of punctuation goes as one word, as the next word does.
        b.backspace(true);
        assert_eq!(b.lines()[2], "  door:open");
        b.backspace(true);
        assert_eq!(b.lines()[2], "  door:");
        // Back to the end of the typing, then to the line break, then to the loaded text.
        assert!(b.undo());
        assert_eq!(b.lines()[2], "  door:open()");
        assert!(b.undo());
        assert_eq!(b.lines()[2], "  ");
        assert!(b.undo());
        assert_eq!(b.text(), "local door = 1\n  if door then");
        assert!(!b.dirty(), "undone back to what was loaded");
        assert!(b.redo());
        assert_eq!(b.lines().len(), 3);
        // Tab to the next stop; a selection over lines indents them all, Shift+Tab takes it back.
        b.load("a\nbb");
        b.go(Motion::Right { word: false }, false);
        b.tab();
        assert_eq!(b.lines()[0], "a ");
        b.select_all();
        b.tab();
        assert_eq!(b.text(), "  a \n  bb");
        b.untab();
        assert_eq!(b.text(), "a \nbb");
    }

    /// Indenting a selection of lines never takes the text past its cap.
    #[test]
    fn indenting_lines_stays_under_the_byte_cap() {
        // Room for one more byte, over two lines.
        let full = format!("{}\nb", "a".repeat(MAX_BYTES - 3));
        let mut b = Buffer::new(&full, 4);
        b.select_all();
        b.tab();
        assert_eq!(b.text(), full, "the indent would not fit: nothing changes");
        assert!(!b.dirty());
        let mut b = Buffer::new("a\nb", 4);
        b.select_all();
        b.tab();
        assert_eq!(b.text(), "    a\n    b");
    }

    /// A selection over lines is cut whole, and pasting text with line breaks splits the line it
    /// lands in.
    #[test]
    fn a_selection_over_lines_cuts_and_pastes_whole() {
        let mut b = Buffer::new("one\ntwo\nthree", 4);
        b.click(at(0, 1), false);
        b.drag(at(2, 2));
        assert_eq!(b.selected_text().as_deref(), Some("ne\ntwo\nth"));
        assert_eq!(b.cut().as_deref(), Some("ne\ntwo\nth"));
        assert_eq!(b.text(), "oree");
        b.insert("X\nY");
        assert_eq!(b.text(), "oX\nYree");
        assert_eq!(b.caret(), at(1, 1));
        // Up keeps aiming for its column past a shorter line.
        let mut b = Buffer::new("abcdef\nab\nabcdef", 4);
        b.click(at(0, 5), false);
        b.go(Motion::Down(1), false);
        assert_eq!(b.caret(), at(1, 2));
        b.go(Motion::Down(1), false);
        assert_eq!(b.caret(), at(2, 5));
    }

    /// The caret is a thin bar by default, or a block over the next character when the style asks.
    #[test]
    fn a_block_caret_covers_the_next_character() {
        let atlas =
            crate::hud::HudAtlas::build(&crate::resource_source::ResourceSource::directory(
                std::path::Path::new("/nonexistent/horizon-test-assets").to_owned(),
            ))
            .unwrap();
        let m = Measure(&atlas.font);
        let mut b = Buffer::new("ab", 4);
        b.click(at(0, 0), false);
        let view = View::new(
            [0.0, 0.0, 100.0, 30.0],
            1.0,
            Face::Vanilla,
            Some(20.0),
            [0.0; 4],
            &m,
            b.lines().len(),
        );
        let caret_rect = |style: &CodeEditorStyle| {
            let mut out = Vec::new();
            view.draw(&mut out, &b, &m, style, "plain", Some(0));
            out.iter()
                .find_map(|draw| match draw {
                    Draw::Look(Look::Shape { rect, fill, .. }) if *fill == style.caret as u32 => {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("the caret is drawn")
        };
        let mut style = CodeEditorStyle::terminal();
        let bar = caret_rect(&style);
        assert!(bar[2] < 3.0, "the default caret is a thin bar");
        style.caret_style = "block";
        let block = caret_rect(&style);
        assert!(
            block[2] > bar[2] * 2.0,
            "the block covers the character's width: {block:?}"
        );
    }

    /// A 200-line text scrolled to its middle draws only the lines in sight, each numbered in a
    /// right-aligned gutter, and the caret where a click put it; the wheel stops at the top.
    #[test]
    fn a_long_text_draws_only_the_lines_in_sight_with_their_numbers() {
        crate::screen_fonts::register("test:editor", horizon_theme::fonts::GEIST_MONO.to_vec())
            .unwrap();
        let atlas =
            crate::hud::HudAtlas::build(&crate::resource_source::ResourceSource::directory(
                std::path::Path::new("/nonexistent/horizon-test-assets").to_owned(),
            ))
            .unwrap();
        let m = Measure(&atlas.font);
        let text: Vec<String> = (1..=200).map(|n| format!("line {n}")).collect();
        let mut b = Buffer::new(&text.join("\n"), 2);
        let face = Face::Font {
            id: "test:editor".into(),
            size: 10.0,
        };
        let view = View::new(
            [0.0, 0.0, 200.0, 100.0],
            1.0,
            face,
            Some(20.0),
            [0.0; 4],
            &m,
            b.lines().len(),
        );
        b.scroll = [0.0, 2000.0];
        let click = view.hit(&b, &m, (view.gutter + 1.0, 45.0));
        assert_eq!(click, at(102, 0), "the third row in sight");
        b.click(click, false);
        let mut out = Vec::new();
        view.draw(
            &mut out,
            &b,
            &m,
            &crate::declared_screen::CodeEditorStyle::terminal(),
            "plain",
            Some(0),
        );
        let texts: Vec<(String, f32, f32)> = out
            .iter()
            .filter_map(|d| match d {
                Draw::Look(Look::Text { text, x, y, .. }) => Some((text.clone(), *x, *y)),
                _ => None,
            })
            .collect();
        let numbers: Vec<&(String, f32, f32)> = texts
            .iter()
            .filter(|(t, _, _)| !t.starts_with("line"))
            .collect();
        let shown: Vec<&str> = numbers.iter().map(|(t, _, _)| t.as_str()).collect();
        assert_eq!(shown, ["101", "102", "103", "104", "105", "106"]);
        assert!(texts.iter().any(|(t, _, _)| t == "line 101"));
        assert!(
            !texts
                .iter()
                .any(|(t, _, _)| t == "line 100" || t == "line 107")
        );
        let right = |(t, x, _): &&(String, f32, f32)| x + view.face.width(&m, t, 1);
        assert!(
            numbers
                .iter()
                .all(|n| (right(n) - right(&numbers[0])).abs() < 0.01)
        );
        // The caret: a fill on the caret's row, at the text's left edge.
        let caret_row = 2.0 * 20.0;
        assert!(out.iter().any(|d| matches!(
            d,
            Draw::Look(Look::Shape { rect: [x, y, w, _], .. })
                if (*x - view.gutter).abs() < 0.01 && *y > caret_row && *y < caret_row + 20.0 && *w < 3.0
        )));
        view.wheel(&mut b, &m, 1000.0, 0.0);
        assert_eq!(b.scroll[1], 0.0);
    }

    fn coloured<'a>(line: &'a str, runs: &[(Range<usize>, Token)]) -> Vec<(&'a str, Token)> {
        runs.iter().map(|(r, t)| (&line[r.clone()], *t)).collect()
    }

    /// The mock's buffer colours as its Figma frame does: keywords, called and declared functions
    /// (also where a declared one is only named), strings; and a long comment over lines.
    #[test]
    fn lua_colours_keywords_functions_strings_and_long_comments() {
        let lines: Vec<String> = [
            "local door = world:find(\"airlock_a\")",
            "local function onInteract(player)",
            "  if not player:hasItem(requiredItem) then return 0x1F end",
            "door:on(\"interact\", onInteract) -- wired [[x]]",
            "--[==[ a note",
            "still ]] the note ]==] print(1.5e-3)",
        ]
        .map(String::from)
        .to_vec();
        let runs = lua(&lines);
        use Token::{Builtin, Comment, Function, Keyword, Number};
        assert_eq!(
            coloured(&lines[0], &runs[0]),
            [
                ("local", Keyword),
                ("find", Function),
                ("\"airlock_a\"", Token::String)
            ]
        );
        assert_eq!(
            coloured(&lines[1], &runs[1]),
            [
                ("local", Keyword),
                ("function", Keyword),
                ("onInteract", Function)
            ]
        );
        assert_eq!(
            coloured(&lines[2], &runs[2]),
            [
                ("if", Keyword),
                ("not", Keyword),
                ("hasItem", Function),
                ("then", Keyword),
                ("return", Keyword),
                ("0x1F", Number),
                ("end", Keyword)
            ]
        );
        assert_eq!(
            coloured(&lines[3], &runs[3]),
            [
                ("on", Function),
                ("\"interact\"", Token::String),
                ("onInteract", Function),
                ("-- wired [[x]]", Comment)
            ]
        );
        assert_eq!(coloured(&lines[4], &runs[4]), [("--[==[ a note", Comment)]);
        assert_eq!(
            coloured(&lines[5], &runs[5]),
            [
                ("still ]] the note ]==]", Comment),
                ("print", Builtin),
                ("1.5e-3", Number)
            ]
        );
    }
}
