//! The Mods screen, based on NeoForge's `ModListScreen`: a searchable, sortable list of the
//! mods on the left and, for the selected one, a scrollable panel with its name, id, version,
//! license, authors, credits and description over Homepage, Issues and Config buttons. There is
//! no switch on it: which mods run is the launcher's choice, as the loader's is in NeoForge.
//! [`ModsScreen::draw`] gives the screen's GUI calls; the options screens host it as
//! `Page::Mods`.
use crate::{
    font::Patch,
    hud::HudAtlas,
    mod_list::ModList,
    pack_screen,
    screen_draw::{self as d, Draw, Measure, TextField},
    text::{Style, Text},
};
use horizon_hooks::{
    mod_entries::{self, Provider},
    mod_links::{self, Links},
};
use std::{cell::Cell, collections::HashMap, sync::Arc};

/// `HeaderAndFooterLayout(8, 38)`: the room above and below the content.
const HEADER_H: i32 = 8;
const FOOTER_H: i32 = 38;
/// The sidebar's width and the controls' sizes.
const SIDEBAR_W: i32 = 150;
const SORT_W: i32 = 50;
const CONTROL_H: i32 = 20;
/// The preferred width of the info panel's contents.
const PANEL_W: i32 = 250;
/// How far the panel's frame reaches beyond its contents.
const FRAME_PAD: i32 = 2;
/// A list row is its icon and 2 px above and below.
const ICON: i32 = 24;
const ROW_H: i32 = ICON + 4;
/// The tallest the panel's image gets.
const BANNER_H: i32 = 50;
/// The panel's button row.
const BUTTONS_H: i32 = 26;
const MAIN_PAD: i32 = 4;
/// The preferred width of both columns, including the info panel's frame.
const TOTAL_W: i32 = SIDEBAR_W + PANEL_W + 2 * FRAME_PAD;
const SCROLLBAR_W: i32 = 6;
const WHEEL_STEP: f64 = 18.0;
const ROWS: usize = 1000;
const WHITE_TEXT: u32 = 0xFFFFFF;
const RED: u32 = 0xFF5555;
const GOLD: u32 = 0xFFAA00;

/// What a click on the screen asks the game to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// The Open Mods Folder button.
    OpenFolder,
    /// The Back button.
    Back,
    /// Config: the settings page of the native mod at this index of `ModList::installed`.
    Config(usize),
    /// Config: the settings page of the Lua mod at this index of the provider's entries
    /// (`mod_entries::Provider::entries`).
    ConfigLua(usize),
    /// The panel's button of a Lua mod: turn it on or off (see [`ModsScreen::toggle_lua`]).
    SetLua {
        index: usize,
        enabled: bool,
    },
    /// Homepage, Issues or the license: this link, through a confirmation.
    Link(String),
    /// A click to copy the mod id or version.
    Copy(String),
}

/// One mod as the screen shows it.
#[derive(Clone, Debug, Default)]
struct Entry {
    id: String,
    name: String,
    version: String,
    authors: String,
    credits: String,
    license: String,
    license_url: Option<String>,
    homepage: Option<String>,
    issues: Option<String>,
    description: String,
    /// The texture its icon is drawn from: a key of [`ModsScreen::icons`].
    icon: Option<String>,
    /// Its place in `ModList::installed`; none for the entries every game has.
    index: Option<usize>,
    /// It has a settings page for Config to open.
    config: bool,
    /// A Lua mod's provider entry, which its Config opens (settings and powers). Set on the
    /// regular installed-mod row too: one Mods list, with Lua's concerns on the same panel.
    lua: Option<usize>,
    /// A Lua mod that is on or off (not refused): the state its panel button changes.
    toggle: Option<bool>,
    /// Why it is not running, or that it is not on; stays above the scroller.
    status: Option<Text>,
    /// Dependency-policy notices, independently scrollable below the status.
    note: Option<Text>,
    /// The kind of mod, for a Lua mod: shown in the panel.
    badge: Option<Text>,
    /// The side the mod runs on, as the panel's `Side:` line (a Lua mod).
    side: Option<Text>,
}
impl Entry {
    fn minecraft() -> Self {
        Self {
            id: "minecraft".into(),
            name: "Minecraft".into(),
            version: horizon_core::VANILLA_VERSION.into(),
            authors: "Mojang Studios".into(),
            license: "Minecraft EULA".into(),
            license_url: Some("https://aka.ms/MinecraftEULA".into()),
            ..Self::default()
        }
    }
    fn horizon() -> Self {
        Self {
            id: "horizon".into(),
            name: "Event Horizon".into(),
            version: horizon_core::release::VERSION.into(),
            authors: "Ludovic Marie and the Horizon contributors".into(),
            license: "MIT".into(),
            description: crate::lang::get("horizon.mods.screen.horizon.description"),
            ..Self::default()
        }
    }
}

/// A Lua mod's status as a row shows it. A refusal reads its translation with the arguments,
/// or its reason when the language has no such key.
fn lua_status(lua: &mod_entries::Entry) -> Option<Text> {
    let off = || Some(tr("horizon.mods.screen.off.lua").with_color(d::GRAY));
    match &lua.status {
        mod_entries::Status::Refused { key, args, reason } => {
            Some(refusal_text(key, args, reason).with_color(RED))
        }
        mod_entries::Status::Disabled => off(),
        mod_entries::Status::Loaded if !lua.enabled => off(),
        mod_entries::Status::Loaded => None,
    }
}

/// A Lua mod's side, as the panel's `Side:` line.
fn lua_side(side: mod_entries::Side) -> Text {
    let side = match side {
        mod_entries::Side::Client => "client",
        mod_entries::Side::Server => "server",
        mod_entries::Side::Both => "both",
    };
    field(
        "horizon.mods.screen.side",
        &crate::lang::get(&format!("horizon.mods.screen.side.{side}")),
        false,
    )
}

/// A provider-only row (a legacy `lua-mods/` package during dual-read): its icon (decoded into
/// `icons` under `lua/<index>/icon`), status, settings and powers. It is a normal row in the one
/// list; the Lua-only data lives on the same panel as every other mod.
fn lua_entry(
    index: usize,
    lua: &mod_entries::Entry,
    icons: &mut HashMap<String, Arc<[u8]>>,
) -> Entry {
    let icon = lua
        .icon_png
        .as_deref()
        .and_then(pack_screen::load_icon)
        .map(|png| {
            let key = format!("lua/{index}/icon");
            icons.insert(key.clone(), png);
            key
        });
    Entry {
        id: lua.id.clone(),
        name: lua.name.clone(),
        version: lua.version.clone(),
        authors: lua.authors.join(", "),
        description: lua.description.clone(),
        icon,
        status: lua_status(lua),
        // A mod that requests powers has a page too: its Powers section is there.
        config: lua.settings || lua.powers,
        lua: Some(index),
        toggle: (!matches!(lua.status, mod_entries::Status::Refused { .. })).then_some(lua.enabled),
        badge: Some(tr("horizon.mods.screen.badge.lua").with_color(d::GRAY)),
        side: Some(lua_side(lua.side)),
        ..Entry::default()
    }
}

/// Adds a Horizon `.hmod`'s Lua concerns to its normal installed-mod row, instead of a second
/// Lua row: the same panel, Config page and enable path.
fn merge_lua(entry: &mut Entry, index: usize, lua: &mod_entries::Entry) {
    entry.config |= lua.settings || lua.powers;
    entry.lua = Some(index);
    entry.badge = Some(tr("horizon.mods.screen.badge.lua").with_color(d::GRAY));
    entry.side = Some(lua_side(lua.side));
    match &lua.status {
        mod_entries::Status::Refused { .. } => entry.status = lua_status(lua),
        mod_entries::Status::Disabled => {
            entry.status = Some(tr("horizon.mods.screen.off").with_color(d::GRAY));
        }
        mod_entries::Status::Loaded if !lua.enabled => {
            entry.status = Some(tr("horizon.mods.screen.off").with_color(d::GRAY));
        }
        mod_entries::Status::Loaded => {}
    }
}

/// The Config page a row's Config button opens: a native mod's, or the Lua settings/powers of a
/// Horizon package (or a legacy Lua mod). If a future hybrid sets both, Lua wins.
fn config_of(e: &Entry) -> Action {
    match (e.config, e.index, e.lua) {
        (true, _, Some(index)) => Action::ConfigLua(index),
        (true, Some(index), None) => Action::Config(index),
        _ => Action::None,
    }
}

/// A refusal's text: its translation with the arguments in order, or the English reason when the
/// key is empty or the language has no entry for it.
fn refusal_text(key: &str, args: &[(String, String)], reason: &str) -> Text {
    if key.is_empty() || !crate::lang::has(key) {
        return Text::literal(reason.to_owned());
    }
    let args: Vec<Text> = args
        .iter()
        .map(|(_, value)| Text::literal(value.clone()))
        .collect();
    Text::translate(key, &args)
}

/// A scroll position and the scrollbar press that holds it (`AbstractScrollArea`).
#[derive(Clone, Debug, Default)]
struct Scroll {
    amount: f64,
    /// The pointer's last y while the scrollbar is held.
    held: Option<f64>,
}
impl Scroll {
    fn max(content: i32, view: i32) -> i32 {
        (content - view).max(0)
    }
    fn set(&mut self, value: f64, content: i32, view: i32) {
        self.amount = value.clamp(0.0, f64::from(Self::max(content, view)));
    }
    /// The scroller's height.
    fn bar(content: i32, view: i32) -> i32 {
        let bar = ((view * view) as f32 / content.max(1) as f32) as i32;
        bar.clamp(32, (view - 8).max(32)).min(view.max(0))
    }
    /// `AbstractScrollArea.mouseDragged` while the scrollbar is held.
    fn drag(&mut self, y: f64, top: i32, content: i32, view: i32) {
        let Some(last) = self.held else { return };
        if y < f64::from(top) {
            self.set(0.0, content, view);
        } else if y > f64::from(top + view) {
            self.set(f64::from(Self::max(content, view)), content, view);
        } else {
            let max = f64::from(Self::max(content, view).max(1));
            let room = f64::from((view - Self::bar(content, view)).max(1));
            self.set(
                self.amount + (y - last) * (max / room).max(1.0),
                content,
                view,
            );
        }
        self.held = Some(y);
    }
    /// The scrollbar's sprites, when there is anything to scroll.
    fn draw(&self, out: &mut Vec<Draw>, x: i32, top: i32, content: i32, view: i32) {
        let max = Self::max(content, view);
        if max == 0 {
            return;
        }
        let bar = Self::bar(content, view);
        let y = (self.amount as i32 * (view - bar) / max + top).max(top);
        d::sprite(out, "widget/scroller_background", x, top, SCROLLBAR_W, view);
        d::sprite(out, "widget/scroller", x, y, SCROLLBAR_W, bar);
    }
}

/// The rectangles of the screen, `[x, y, width, height]`.
struct Geo {
    search: [i32; 4],
    sort: [i32; 4],
    list: [i32; 4],
    /// The scrolling part of the info panel.
    panel: [i32; 4],
    /// Homepage, Issues and Config.
    buttons: [[i32; 4]; 3],
    /// Open Mods Folder and Back.
    footer: [[i32; 4]; 2],
}

fn hit(r: [i32; 4], x: f64, y: f64) -> bool {
    x >= f64::from(r[0])
        && y >= f64::from(r[1])
        && x < f64::from(r[0] + r[2])
        && y < f64::from(r[1] + r[3])
}

/// A piece of the panel that copies something when clicked.
struct Piece {
    text: Text,
    x: i32,
    w: i32,
    copy: String,
    hover: &'static str,
}
enum Kind {
    Image {
        texture: String,
        size: i32,
    },
    Lines {
        lines: Vec<(Text, i32)>,
        centered: bool,
    },
    Notice {
        lines: Vec<(Text, i32)>,
    },
    Subtitle(Vec<Piece>),
    License {
        text: Text,
        width: i32,
        link: Option<String>,
    },
    Rule,
}
struct Placed {
    /// Below the top of the panel's contents.
    y: i32,
    kind: Kind,
}

fn tr(key: &str) -> Text {
    Text::translate(key, &[])
}
/// `Authors: x` and its kin: the label gray and bold, the value white and plain.
fn field(key: &str, value: &str, underlined: bool) -> Text {
    let value = Text::styled(
        value,
        Style {
            color: Some(WHITE_TEXT),
            bold: Some(false),
            underlined: underlined.then_some(true),
            ..Style::default()
        },
    );
    Text::translate(key, &[value]).with_style(&Style {
        color: Some(d::GRAY),
        bold: Some(true),
        ..Style::default()
    })
}

/// The Mods screen and its state.
#[derive(Clone, Debug)]
pub struct ModsScreen {
    pub width: i32,
    pub height: i32,
    in_world: bool,
    entries: Vec<Entry>,
    /// The mods' icons by [`Entry::icon`], 128x128 RGBA, for [`Self::bind_icons`].
    pub icons: HashMap<String, Arc<[u8]>>,
    search: TextField,
    descending: bool,
    /// Indices into `entries` that the search keeps, in the order shown.
    shown: Vec<usize>,
    selected: Option<usize>,
    list: Scroll,
    list_focused: bool,
    panel: Scroll,
    /// The panel's contents' height as last drawn, for scrolling.
    panel_content: Cell<i32>,
    panel_pinned: Cell<i32>,
}

impl ModsScreen {
    /// `ModListScreen.init`: Minecraft, Horizon, then the installed mods.
    pub fn new(width: i32, height: i32, in_world: bool, mods: &ModList) -> Self {
        Self::with_links(
            width,
            height,
            in_world,
            mods,
            mod_links::engine::all(),
            crate::options_ui::lua_provider(),
        )
    }

    fn with_links(
        width: i32,
        height: i32,
        in_world: bool,
        mods: &ModList,
        links: &[&Links],
        lua: Option<&dyn Provider>,
    ) -> Self {
        let mut icons = HashMap::new();
        let mut entries = vec![Entry::minecraft(), Entry::horizon()];
        for entry in &mut entries {
            if let Some(links) = links.iter().find(|links| links.id == entry.id) {
                if let Some(license) = links.license {
                    entry.license_url = Some(license.into());
                }
                entry.homepage = links.homepage.map(str::to_owned);
                entry.issues = links.issues.map(str::to_owned);
            }
        }
        let lua_entries = lua.map(|provider| provider.entries()).unwrap_or_default();
        let mut lua_by_id: HashMap<&str, usize> = HashMap::new();
        for (index, lua) in lua_entries.iter().enumerate() {
            lua_by_id.entry(lua.id.as_str()).or_insert(index);
        }
        for (index, installed) in mods.installed.iter().enumerate() {
            let info = mods.info.get(&installed.id);
            let key = format!("mod/{index}/icon");
            let png = info
                .and_then(|i| i.icon.as_deref())
                .and_then(pack_screen::load_icon);
            let has_icon = png.is_some();
            if let Some(png) = png {
                icons.insert(key.clone(), png);
            }
            let status = if let Some(problem) = &installed.problem {
                Some(Text::literal(problem.clone()).with_color(RED))
            } else if !mods.is_on(index) {
                Some(tr("horizon.mods.screen.off").with_color(d::GRAY))
            } else {
                None
            };
            let mut notes = Vec::new();
            // Status does not hide load notices. Every applied override and
            // discouraged pair remains readable in this row's scrollable panel.
            if let Some(info) = info {
                for (key, args) in &info.warnings {
                    let args: Vec<_> = args.iter().map(|arg| Text::literal(arg.clone())).collect();
                    notes.push(Text::translate(key, &args).with_color(GOLD));
                }
            }
            let note = notes
                .into_iter()
                .reduce(|left, right| left.append(Text::literal("\n\n")).append(right));
            let mut entry = Entry {
                id: installed.id.clone(),
                name: info.map_or_else(|| installed.title.clone(), |i| i.name.clone()),
                version: info.map(|i| i.version.clone()).unwrap_or_default(),
                authors: info.map(|i| i.authors.join(", ")).unwrap_or_default(),
                credits: info.map(|i| i.credits.clone()).unwrap_or_default(),
                license: info.map(|i| i.license.clone()).unwrap_or_default(),
                license_url: info.and_then(|i| i.license_url.clone()),
                homepage: info.and_then(|i| i.homepage.clone()),
                issues: info.and_then(|i| i.issues.clone()),
                description: installed.description.clone(),
                icon: has_icon.then_some(key),
                index: Some(index),
                config: installed
                    .native
                    .as_ref()
                    .is_some_and(|page| !page.settings.is_empty()),
                status,
                note,
                lua: None,
                toggle: None,
                badge: None,
                side: None,
            };
            // A `.hmod` that declares Lua is one ordinary mod row; its settings, powers,
            // enable state and refusal belong on that row, not on a second one.
            if let Some(&lua_index) = lua_by_id.get(installed.id.as_str()) {
                merge_lua(&mut entry, lua_index, &lua_entries[lua_index]);
            }
            entries.push(entry);
        }
        // Legacy `lua-mods/` packages have no row in the Horizon mod list yet. During the
        // dual-read window they still appear in this same list, with the same panel; they are
        // not appended as a separate Lua section, and a `.hmod` is never duplicated.
        for (index, lua) in lua_entries.iter().enumerate() {
            if !mods
                .installed
                .iter()
                .any(|installed| installed.id == lua.id)
            {
                entries.push(lua_entry(index, lua, &mut icons));
            }
        }
        let mut search = TextField::new(0, 0, SIDEBAR_W - SORT_W - 4, CONTROL_H);
        search.max_length = 64;
        search.hint = Some(tr("horizon.mods.screen.search").with_color(d::GRAY));
        let mut screen = Self {
            width,
            height,
            in_world,
            entries,
            icons,
            search,
            descending: false,
            shown: Vec::new(),
            selected: None,
            list: Scroll::default(),
            list_focused: false,
            panel: Scroll::default(),
            panel_content: Cell::new(0),
            panel_pinned: Cell::new(0),
        };
        screen.place();
        screen.refresh();
        screen
    }

    fn geo(&self) -> Geo {
        let content = (self.height - HEADER_H - FOOTER_H).max(0);
        let columns_w = self.width.clamp(0, TOTAL_W);
        let left = (self.width - columns_w) / 2;
        let top = HEADER_H - FRAME_PAD;
        // At very small GUI sizes, reserve at least half the width for the panel.
        let sidebar_w = SIDEBAR_W.min(columns_w / 2);
        let sort_w = SORT_W.min(sidebar_w / 3);
        let search_w = (sidebar_w - sort_w - 4).max(0);
        let panel_x = left + sidebar_w + FRAME_PAD;
        let panel_w = (columns_w - sidebar_w - 2 * FRAME_PAD).max(0);
        let view = (content - BUTTONS_H).max(0);
        let button_w = (panel_w / 3 - 1).max(0);
        let gap = (panel_w + 2 * FRAME_PAD - 3 * button_w) / 4;
        let button_y = HEADER_H + view + (BUTTONS_H - CONTROL_H);
        let footer_w = ((self.width - 4) / 2).clamp(1, 150);
        let footer_x = (self.width - (2 * footer_w + 4)) / 2;
        let footer_y = self.height - FOOTER_H + 6 + 5;
        Geo {
            search: [left, top, search_w, CONTROL_H],
            sort: [left + sidebar_w - sort_w, top, sort_w, CONTROL_H],
            list: [
                left,
                top + CONTROL_H + 6,
                sidebar_w,
                (content - CONTROL_H - 5).max(0),
            ],
            panel: [panel_x, HEADER_H, panel_w, view],
            buttons: [0, 1, 2].map(|i| {
                [
                    panel_x - FRAME_PAD + gap + i * (button_w + gap),
                    button_y,
                    button_w,
                    CONTROL_H,
                ]
            }),
            footer: [0, 1].map(|i| [footer_x + i * (footer_w + 4), footer_y, footer_w, 20]),
        }
    }
    /// Puts the search box where the layout has it.
    fn place(&mut self) {
        let [x, y, w, h] = self.geo().search;
        (
            self.search.x,
            self.search.y,
            self.search.width,
            self.search.height,
        ) = (x, y, w, h);
    }
    pub fn resize(&mut self, width: i32, height: i32) {
        (self.width, self.height) = (width, height);
        self.place();
        self.clamp_scrolls();
    }
    fn list_content(&self) -> i32 {
        self.shown.len() as i32 * ROW_H + 4
    }
    fn clamp_scrolls(&mut self) {
        let g = self.geo();
        let (list, panel) = (self.list_content(), self.panel_content.get());
        self.list.set(self.list.amount, list, g.list[3]);
        self.panel.set(self.panel.amount, panel, g.panel[3]);
    }
    /// `updateModsList`: the search's matches, in the sort order; the selection stays when it can,
    /// and a lone match is selected.
    fn refresh(&mut self) {
        let query = self.search.value.to_lowercase();
        let mut shown: Vec<usize> = (0..self.entries.len())
            .filter(|&i| query.is_empty() || self.entries[i].name.to_lowercase().contains(&query))
            .collect();
        shown.sort_by_key(|&i| self.entries[i].name.to_lowercase());
        if self.descending {
            shown.reverse();
        }
        let before = self.selected;
        if !before.is_some_and(|s| shown.contains(&s)) {
            self.selected = (shown.len() == 1).then(|| shown[0]);
        }
        if self.selected != before {
            self.panel.amount = 0.0;
        }
        self.shown = shown;
        self.clamp_scrolls();
    }
    fn select(&mut self, entry: usize) {
        if self.selected != Some(entry) {
            self.panel.amount = 0.0;
        }
        self.selected = Some(entry);
    }
    fn current(&self) -> Option<&Entry> {
        self.entries.get(self.selected?)
    }
    /// The up and down keys: the previous or next mod in the list.
    pub fn step(&mut self, delta: i32) {
        let Some(last) = self.shown.len().checked_sub(1) else {
            return;
        };
        let at = self
            .selected
            .and_then(|s| self.shown.iter().position(|&i| i == s));
        let next = match at {
            Some(at) => (at as i32 + delta).clamp(0, last as i32) as usize,
            None if delta > 0 => 0,
            None => last,
        };
        self.select(self.shown[next]);
        let view = self.geo().list[3];
        let content = self.list_content();
        let (top, bottom) = (next as i32 * ROW_H, (next as i32 + 1) * ROW_H + 4);
        let amount = self.list.amount;
        if f64::from(top) < amount {
            self.list.set(f64::from(top), content, view);
        } else if f64::from(bottom) > amount + f64::from(view) {
            self.list.set(f64::from(bottom - view), content, view);
        }
    }

    pub fn search_focused(&self) -> bool {
        self.search.focused
    }
    /// The search box's centre (GUI pixels) and text, for tests that click and type.
    #[cfg(test)]
    pub(crate) fn search_centre(&self) -> (f32, f32) {
        let [x, y, w, h] = self.geo().search;
        ((x + w / 2) as f32, (y + h / 2) as f32)
    }
    #[cfg(test)]
    pub(crate) fn search_text(&self) -> &str {
        &self.search.value
    }
    /// Typed text, when the search box has the focus.
    pub fn type_text(&mut self, m: &Measure, s: &str) {
        if self.search.focused && self.search.insert_text(m, s) {
            self.refresh();
        }
    }
    /// Backspace in the search box.
    pub fn erase(&mut self, m: &Measure, count: isize) {
        if self.search.focused && self.search.delete_chars(m, -count) {
            self.refresh();
        }
    }
    /// Ctrl+A/C/V/X in the search box; false when it does not have the focus.
    pub fn shortcut(
        &mut self,
        m: &Measure,
        shortcut: crate::clipboard::EditShortcut,
        clipboard: &mut dyn crate::clipboard::Clipboard,
    ) -> bool {
        if !self.search.focused {
            return false;
        }
        if self.search.shortcut(m, shortcut, clipboard) {
            self.refresh();
        }
        true
    }

    /// What the panel holds for `e`, each item's place below the panel's top, and the height.
    fn items(&self, m: &Measure, e: &Entry, width: i32) -> (Vec<Placed>, i32, i32) {
        let lines = |text: Text| d::label_lines(m, &text, width, ROWS, &Style::default());
        let mut out = Vec::new();
        let mut y = FRAME_PAD;
        // The banner, else the logo: a mod has its icon only.
        if let Some(texture) = &e.icon {
            out.push(Placed {
                y,
                kind: Kind::Image {
                    texture: texture.clone(),
                    size: BANNER_H,
                },
            });
            y += BANNER_H;
        }
        y += MAIN_PAD;
        let name = lines(Text::literal(e.name.clone()));
        let rows = name.len() as i32;
        out.push(Placed {
            y,
            kind: Kind::Lines {
                lines: name,
                centered: true,
            },
        });
        y += 9 * rows;
        // `<id> <version>`, each copied by a click.
        let space = m.width_str(" ");
        let mut pieces = Vec::new();
        let mut at = 0;
        if !e.id.is_empty() {
            let text = Text::styled(
                e.id.clone(),
                Style {
                    color: Some(d::GRAY),
                    italic: Some(true),
                    ..Style::default()
                },
            );
            let w = m.width(&text);
            pieces.push(Piece {
                text,
                x: at,
                w,
                copy: e.id.clone(),
                hover: "horizon.mods.screen.copy_id",
            });
            at += w;
        }
        if !e.version.is_empty() {
            if !pieces.is_empty() {
                at += space;
            }
            let text = Text::colored(e.version.clone(), d::GRAY);
            let w = m.width(&text);
            pieces.push(Piece {
                text,
                x: at,
                w,
                copy: e.version.clone(),
                hover: "horizon.mods.screen.copy_version",
            });
            at += w;
        }
        let start = (width - at) / 2;
        for piece in &mut pieces {
            piece.x += start;
        }
        out.push(Placed {
            y,
            kind: Kind::Subtitle(pieces),
        });
        // Room for an update notice, and its spacer.
        y += 9 + 10;
        if let Some(status) = &e.status {
            let status = lines(status.clone());
            let rows = status.len() as i32;
            out.push(Placed {
                y,
                kind: Kind::Lines {
                    lines: status,
                    centered: true,
                },
            });
            y += 9 * rows + 9;
        }
        let pinned = y;
        if let Some(note) = &e.note {
            let note = d::label_lines(m, note, width - 12, usize::MAX, &Style::default());
            let rows = note.len() as i32;
            out.push(Placed {
                y,
                kind: Kind::Notice { lines: note },
            });
            y += 9 * rows + 9;
        }
        let license = if e.license.is_empty() {
            crate::lang::get("horizon.mods.screen.license.none")
        } else {
            e.license.clone()
        };
        let text = field(
            "horizon.mods.screen.license",
            &license,
            e.license_url.is_some(),
        );
        let text = if m.width(&text) > width {
            d::clip(m, &text, width)
        } else {
            text
        };
        let text_width = m.width(&text).min(width);
        out.push(Placed {
            y,
            kind: Kind::License {
                text,
                width: text_width,
                link: e.license_url.clone(),
            },
        });
        y += 9;
        for (key, value) in [
            ("horizon.mods.screen.authors", &e.authors),
            ("horizon.mods.screen.credits", &e.credits),
        ] {
            if value.is_empty() {
                continue;
            }
            let block = lines(field(key, value, false));
            let rows = block.len() as i32;
            out.push(Placed {
                y,
                kind: Kind::Lines {
                    lines: block,
                    centered: false,
                },
            });
            y += 9 * rows;
        }
        // A Lua mod's kind and side.
        for text in [&e.badge, &e.side].into_iter().flatten() {
            let block = lines(text.clone());
            let rows = block.len() as i32;
            out.push(Placed {
                y,
                kind: Kind::Lines {
                    lines: block,
                    centered: true,
                },
            });
            y += 9 * rows;
        }
        if !e.description.is_empty() {
            y += MAIN_PAD;
            out.push(Placed {
                y,
                kind: Kind::Rule,
            });
            y += 1 + MAIN_PAD;
            let block = lines(Text::literal(e.description.clone()));
            let rows = block.len() as i32;
            out.push(Placed {
                y,
                kind: Kind::Lines {
                    lines: block,
                    centered: false,
                },
            });
            y += 9 * rows;
        }
        (out, y + FRAME_PAD, pinned)
    }
    /// The panel's items for the selected mod, narrower by the scrollbar when they need one.
    fn panel_items(&self, m: &Measure, e: &Entry) -> (Vec<Placed>, i32, i32, i32) {
        let [_, _, panel_w, view] = self.geo().panel;
        let (items, content, pinned) = self.items(m, e, panel_w);
        if content <= view {
            return (items, content, panel_w, pinned);
        }
        let width = (panel_w - SCROLLBAR_W).max(0);
        let (items, content, pinned) = self.items(m, e, width);
        // Keep at least three body lines and a third of the view useful.
        // Otherwise the whole pane scrolls, including an unusually tall status.
        let minimum_body = 27.max(view / 3);
        let pinned = if pinned + minimum_body <= view {
            pinned
        } else {
            0
        };
        (items, content, width, pinned)
    }

    /// Enter on the selected row: the Config page its Config button opens, if it has one. Typing
    /// in the search box keeps the key.
    pub fn enter(&self) -> Option<Action> {
        if self.search.focused {
            return None;
        }
        let action = config_of(self.current()?);
        (action != Action::None).then_some(action)
    }

    /// Turns Lua mod `index` on or off through `provider`. On success the panel shows the new
    /// state and the restart note; on a refusal it shows the provider's fault.
    pub fn toggle_lua(&mut self, provider: &dyn Provider, index: usize, enabled: bool) {
        let Some((id, _)) = provider.lookup(index) else {
            return;
        };
        let result = provider.set_enabled(&id, enabled);
        let Some(entry) = self.entries.iter_mut().find(|e| e.lua == Some(index)) else {
            return;
        };
        let restart = tr("horizon.mods.screen.restart").with_color(GOLD);
        match result {
            Ok(()) => {
                entry.toggle = Some(enabled);
                entry.status = Some(if enabled {
                    restart
                } else {
                    tr("horizon.mods.screen.off.lua")
                        .with_color(d::GRAY)
                        .append(Text::literal("\n"))
                        .append(restart)
                });
            }
            Err(fault) => {
                let args: Vec<Text> = fault
                    .args
                    .iter()
                    .map(|(_, value)| Text::literal(value.clone()))
                    .collect();
                entry.status = Some(Text::translate(fault.key, &args).with_color(RED));
            }
        }
    }

    /// A left click: what it asks of the game, and whether it sounds as a button.
    pub fn click(&mut self, m: &Measure, x: f64, y: f64) -> (Action, bool) {
        self.place();
        let g = self.geo();
        for (i, r) in g.footer.into_iter().enumerate() {
            if hit(r, x, y) {
                self.search.focused = false;
                let action = if i == 0 {
                    Action::OpenFolder
                } else {
                    Action::Back
                };
                return (action, true);
            }
        }
        if hit(g.search, x, y) {
            self.search.focused = true;
            self.list_focused = false;
            self.search.click(m, x, false, false);
            return (Action::None, false);
        }
        self.search.focused = false;
        if hit(g.sort, x, y) {
            self.descending = !self.descending;
            self.refresh();
            return (Action::None, true);
        }
        let [lx, ly, lw, lh] = g.list;
        if hit(g.list, x, y) {
            self.list_focused = true;
            let content = self.list_content();
            let scrollable = Scroll::max(content, lh) > 0;
            if scrollable && x >= f64::from(lx + lw - SCROLLBAR_W) {
                self.list.held = Some(y);
                return (Action::None, false);
            }
            let row_w = lw - 6 - if scrollable { SCROLLBAR_W } else { 0 };
            if (f64::from(lx + 3)..f64::from(lx + 3 + row_w)).contains(&x) {
                let below = y - f64::from(ly + 2) + self.list.amount;
                if below >= 0.0
                    && let Some(&entry) = self.shown.get((below / f64::from(ROW_H)) as usize)
                {
                    self.select(entry);
                }
            }
            return (Action::None, false);
        }
        let Some(e) = self.current() else {
            return (Action::None, false);
        };
        for (i, r) in g.buttons.into_iter().enumerate() {
            if !hit(r, x, y) {
                continue;
            }
            let link = |url: &Option<String>| url.clone().map_or(Action::None, Action::Link);
            let action = match i {
                0 => match (e.toggle, e.lua) {
                    (Some(on), Some(index)) => Action::SetLua {
                        index,
                        enabled: !on,
                    },
                    _ => link(&e.homepage),
                },
                1 => link(&e.issues),
                _ => config_of(e),
            };
            return (action.clone(), action != Action::None);
        }
        if !hit(g.panel, x, y) {
            return (Action::None, false);
        }
        let e = e.clone();
        let (items, content, _, pinned) = self.panel_items(m, &e);
        self.panel_content.set(content);
        self.panel_pinned.set(pinned);
        let [panel_x, panel_y, panel_w, view] = g.panel;
        if Scroll::max(content, view) > 0
            && y >= f64::from(panel_y + pinned)
            && x >= f64::from(panel_x + panel_w + FRAME_PAD - SCROLLBAR_W)
        {
            self.panel.held = Some(y);
            return (Action::None, false);
        }
        for placed in &items {
            let fixed = placed.y < pinned;
            if !fixed && y < f64::from(panel_y + pinned) {
                continue;
            }
            let top = panel_y - if fixed { 0 } else { self.panel.amount as i32 };
            let row = |left: i32, w: i32| [panel_x + left, top + placed.y, w, 9];
            match &placed.kind {
                Kind::Subtitle(pieces) => {
                    for piece in pieces {
                        if hit(row(piece.x, piece.w), x, y) {
                            return (Action::Copy(piece.copy.clone()), false);
                        }
                    }
                }
                Kind::License {
                    width,
                    link: Some(url),
                    ..
                } if hit(row(0, *width), x, y) => {
                    return (Action::Link(url.clone()), false);
                }
                _ => {}
            }
        }
        (Action::None, false)
    }
    /// The pointer moved with the button held: a held scrollbar follows it.
    pub fn drag(&mut self, y: f64) {
        let g = self.geo();
        let content = self.list_content();
        self.list.drag(y, g.list[1], content, g.list[3]);
        let pinned = self.panel_pinned.get();
        self.panel.drag(
            y,
            g.panel[1] + pinned,
            self.panel_content.get() - pinned,
            g.panel[3] - pinned,
        );
    }
    pub fn release(&mut self) {
        self.list.held = None;
        self.panel.held = None;
    }
    /// The mouse wheel over the list or the panel.
    pub fn scroll(&mut self, x: f64, y: f64, amount: f64) {
        let g = self.geo();
        if hit(g.list, x, y) {
            let content = self.list_content();
            self.list
                .set(self.list.amount - amount * WHEEL_STEP, content, g.list[3]);
        } else if hit(
            [
                g.panel[0] - FRAME_PAD,
                g.panel[1],
                g.panel[2] + 2 * FRAME_PAD,
                g.panel[3],
            ],
            x,
            y,
        ) {
            let content = self.panel_content.get();
            self.panel
                .set(self.panel.amount - amount * WHEEL_STEP, content, g.panel[3]);
        }
    }

    /// Points the icon blits of `draws` at the atlas's icon slots and writes the icons into them.
    pub fn bind_icons(&self, draws: &mut [Draw], atlas: &HudAtlas, patches: &mut Vec<Patch>) {
        pack_screen::bind_icon_slots(&self.icons, draws, atlas, patches);
    }

    /// The screen's calls over the menu background. `blink_ms` is the time since the search box
    /// took the focus.
    pub fn draw(&self, m: &Measure, mouse: (i32, i32), blink_ms: u64, now_ms: i64) -> Vec<Draw> {
        let g = self.geo();
        let mut out = Vec::new();
        let prefix = if self.in_world { "inworld_" } else { "" };
        let separator_at = |out: &mut Vec<Draw>, name: &str, x: i32, y: i32, w: i32| {
            d::blit(
                out,
                &format!("textures/gui/{prefix}{name}_separator.png"),
                x,
                y,
                (0.0, 0.0),
                w,
                2,
                [32, 2],
            );
        };
        separator_at(&mut out, "header", 0, HEADER_H - 2, self.width);
        separator_at(&mut out, "footer", 0, self.height - FOOTER_H, self.width);
        let mut tooltip = None;

        // The sidebar: the search box and the sort button over the list.
        self.search.draw(&mut out, m, blink_ms, None);
        let [sx, sy, sw, sh] = g.sort;
        let sort_hover = d::inside(mouse, sx, sy, sw, sh);
        crate::widgets::widget_cursor(sort_hover, true);
        let sort = if self.descending { "z_to_a" } else { "a_to_z" };
        let name = format!("horizon.mods.screen.sort.{sort}");
        crate::widgets::record(
            &tr(&name).plain(),
            [sx as f32, sy as f32, sw as f32, sh as f32],
            true,
        );
        d::button(
            &mut out,
            m,
            &tr(&name),
            sx,
            sy,
            sw,
            sh,
            true,
            sort_hover,
            now_ms,
        );
        if sort_hover {
            tooltip = Some(tr(&format!("{name}.hover")));
        }
        let [px, py, panel_w, view] = g.panel;
        // `BackgroundWithPipingWidget`: the list's background and separators, with the frame's
        // 2 px inset on every side for the separators and the scrolling contents between them.
        let frame_w = panel_w + 2 * FRAME_PAD;
        d::blit(
            &mut out,
            &format!("textures/gui/{prefix}menu_list_background.png"),
            px - FRAME_PAD,
            py - FRAME_PAD,
            (0.0, 0.0),
            frame_w,
            view + 2 * FRAME_PAD,
            [32, 32],
        );
        separator_at(&mut out, "header", px - FRAME_PAD, py - FRAME_PAD, frame_w);
        separator_at(&mut out, "footer", px - FRAME_PAD, py + view, frame_w);

        self.draw_list(&mut out, m, &g);

        // The info panel's contents.
        let selected = self.current();
        if let Some(e) = selected {
            let (items, content, width, pinned) = self.panel_items(m, e);
            self.panel_content.set(content);
            self.panel_pinned.set(pinned);
            let scroll = self.panel.amount.min(f64::from(Scroll::max(content, view))) as i32;
            out.push(Draw::Scissor {
                x0: px - FRAME_PAD,
                y0: py,
                x1: px + panel_w + FRAME_PAD,
                y1: py + pinned.min(view),
            });
            let mut body = false;
            for placed in &items {
                if !body && placed.y >= pinned {
                    out.push(Draw::NoScissor);
                    out.push(Draw::Scissor {
                        x0: px - FRAME_PAD,
                        y0: py + pinned.min(view),
                        x1: px + panel_w + FRAME_PAD,
                        y1: py + view,
                    });
                    body = true;
                }
                let y = py + placed.y - if body { scroll } else { 0 };
                match &placed.kind {
                    Kind::Image { texture, size } => {
                        let x = px + (panel_w - size) / 2;
                        d::blit(
                            &mut out,
                            texture,
                            x,
                            y,
                            (0.0, 0.0),
                            *size,
                            *size,
                            [*size, *size],
                        );
                    }
                    Kind::Lines { lines, centered } => {
                        for (i, (line, w)) in lines.iter().enumerate() {
                            let x = if *centered { px + (width - w) / 2 } else { px };
                            d::text(&mut out, line.clone(), x, y + 9 * i as i32, d::WHITE, true);
                        }
                    }
                    Kind::Notice { lines } => {
                        for (i, (line, _)) in lines.iter().enumerate() {
                            d::text(
                                &mut out,
                                line.clone(),
                                px + 6,
                                y + 9 * i as i32,
                                d::WHITE,
                                true,
                            );
                        }
                    }
                    Kind::Subtitle(pieces) => {
                        for piece in pieces {
                            let x = px + piece.x;
                            d::text(&mut out, piece.text.clone(), x, y, d::WHITE, true);
                            if d::inside(mouse, x, y, piece.w, 9)
                                && hit(g.panel, mouse.0.into(), mouse.1.into())
                            {
                                tooltip = Some(tr(piece.hover));
                            }
                        }
                    }
                    Kind::License { text, .. } => {
                        d::text(&mut out, text.clone(), px, y, d::WHITE, true);
                    }
                    Kind::Rule => {
                        d::fill(
                            &mut out,
                            px + 4,
                            y + 1,
                            px + width - 4,
                            y + 2,
                            0xFF00_0000u32 as i32,
                        );
                        d::fill(
                            &mut out,
                            px + 4,
                            y,
                            px + width - 4,
                            y + 1,
                            0xFFAA_AAAAu32 as i32,
                        );
                    }
                }
            }
            out.push(Draw::NoScissor);
            self.panel.draw(
                &mut out,
                px + panel_w + FRAME_PAD - SCROLLBAR_W,
                py + pinned,
                content - pinned,
                view - pinned,
            );
        }
        let e = selected;
        // A Lua mod that is on or off has its turn-off or turn-on button where Homepage is.
        let toggle = e.and_then(|e| e.toggle);
        let enabled = [
            toggle.is_some() || e.is_some_and(|e| e.homepage.is_some()),
            e.is_some_and(|e| e.issues.is_some()),
            e.is_some_and(|e| e.config && (e.index.is_some() || e.lua.is_some())),
        ];
        let first = match toggle {
            Some(true) => "horizon.mods.screen.turn_off",
            Some(false) => "horizon.mods.screen.turn_on",
            None => "horizon.mods.screen.homepage",
        };
        let labels = [
            first,
            "horizon.mods.screen.issues",
            "horizon.mods.screen.config",
        ];
        for ((r, active), label) in g.buttons.into_iter().zip(enabled).zip(labels) {
            let hover = d::inside(mouse, r[0], r[1], r[2], r[3]);
            crate::widgets::widget_cursor(hover, active);
            let text = tr(label);
            crate::widgets::record(
                &text.plain(),
                [r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32],
                active,
            );
            d::button(
                &mut out,
                m,
                &text,
                r[0],
                r[1],
                r[2],
                r[3],
                active,
                hover && active,
                now_ms,
            );
        }

        // The footer.
        let labels = [tr("horizon.mods.open_folder"), tr("gui.back")];
        for (i, (r, label)) in g.footer.into_iter().zip(&labels).enumerate() {
            let hover = d::inside(mouse, r[0], r[1], r[2], r[3]);
            crate::widgets::widget_cursor(hover, true);
            if i == 1 {
                crate::widgets::declare_action(
                    crate::widgets::Action::Back,
                    [r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32],
                    true,
                );
            }
            crate::widgets::record(
                &label.plain(),
                [r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32],
                true,
            );
            d::button(
                &mut out, m, label, r[0], r[1], r[2], r[3], true, hover, now_ms,
            );
        }
        if let Some(tooltip) = tooltip {
            d::tooltip(&mut out, m, &tooltip, mouse);
        }
        out
    }

    /// The sidebar's `ModsList`: an `ObjectSelectionList` of 28 px rows.
    fn draw_list(&self, out: &mut Vec<Draw>, m: &Measure, g: &Geo) {
        let [x, y, w, h] = g.list;
        let prefix = if self.in_world { "inworld_" } else { "" };
        let amount = self.list.amount as i32;
        d::blit(
            out,
            &format!("textures/gui/{prefix}menu_list_background.png"),
            x,
            y,
            ((x + w) as f32, (y + h + amount) as f32),
            w,
            h,
            [32, 32],
        );
        out.push(Draw::Scissor {
            x0: x,
            y0: y,
            x1: x + w,
            y1: y + h,
        });
        let content = self.list_content();
        let scrollable = Scroll::max(content, h) > 0;
        let row_w = w - 6 - if scrollable { SCROLLBAR_W } else { 0 };
        let left = x + 3;
        for (position, &i) in self.shown.iter().enumerate() {
            let top = y + 2 - amount + position as i32 * ROW_H;
            if top + ROW_H < y || top > y + h {
                continue;
            }
            let e = &self.entries[i];
            // A row for the pad, clipped to the list: a controller selects it with A.
            let (row_top, row_bottom) = (top.max(y), (top + ROW_H).min(y + h));
            crate::widgets::target_as(
                [
                    left as f32,
                    row_top as f32,
                    row_w as f32,
                    (row_bottom - row_top) as f32,
                ],
                crate::widgets::Kind::Row,
            );
            if self.selected == Some(i) {
                let border = if self.list_focused { -1 } else { -8355712 };
                d::fill(out, left, top, left + row_w, top + ROW_H, border);
                d::fill(
                    out,
                    left + 1,
                    top + 1,
                    left + row_w - 1,
                    top + ROW_H - 1,
                    -16777216,
                );
            }
            let (cx, cy) = (left + 2, top + 2);
            let mut text_left = cx + 2;
            if let Some(icon) = &e.icon {
                d::blit(out, icon, cx, cy, (0.0, 0.0), ICON, ICON, [ICON, ICON]);
                text_left += ICON + 4;
            }
            let room = row_w - (text_left - cx) - 4;
            if room <= 0 {
                continue;
            }
            d::string_widget(
                out,
                m,
                &Text::literal(e.name.clone()),
                text_left,
                cy + 4,
                room,
            );
            if !e.version.is_empty() {
                let version = Text::colored(e.version.clone(), d::GRAY);
                d::string_widget(out, m, &version, text_left, cy + 4 + 9, room);
            }
        }
        out.push(Draw::NoScissor);
        d::blit(
            out,
            &format!("textures/gui/{prefix}header_separator.png"),
            x,
            y - 2,
            (0.0, 0.0),
            w,
            2,
            [32, 2],
        );
        d::blit(
            out,
            &format!("textures/gui/{prefix}footer_separator.png"),
            x,
            y + h,
            (0.0, 0.0),
            w,
            2,
            [32, 2],
        );
        self.list.draw(out, x + w - SCROLLBAR_W, y, content, h);
    }
}

/// The atlas sprite of the main menu's Mods button, as the icons beside it are named.
pub const ICON_SPRITE: &str = "gui/sprites/icon/mods";
/// A cube, drawn in three greys for its top and two sides: `#` light, `o` middle, `x` dark.
const ICON_ART: [&str; 15] = [
    ".......#.......",
    ".....#####.....",
    "...#########...",
    ".#############.",
    "...#########...",
    ".....#####.....",
    ".......#.......",
    ".oooooo#xxxxxx.",
    ".oooooo#xxxxxx.",
    ".oooooo#xxxxxx.",
    ".oooooo#xxxxxx.",
    "..ooooo#xxxxx..",
    "...oooo#xxxx...",
    ".....oo#xx.....",
    ".......#.......",
];

/// The Mods button's icon for the atlas: `(sprite, width, height, RGBA texels)`.
pub fn icon_image() -> (String, u32, u32, Vec<u8>) {
    let pixels = ICON_ART
        .iter()
        .flat_map(|row| row.chars())
        .flat_map(|c| match c {
            '#' => [255, 255, 255, 255],
            'o' => [176, 176, 176, 255],
            'x' => [112, 112, 112, 255],
            _ => [0, 0, 0, 0],
        })
        .collect();
    (ICON_SPRITE.to_owned(), 15, 15, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mod_list::{Installed, ModInfo, NativePage};

    #[test]
    fn the_mods_icon_is_a_fifteen_pixel_square_with_a_clear_corner() {
        assert!(ICON_ART.iter().all(|row| row.chars().count() == 15));
        let (name, w, h, pixels) = icon_image();
        assert_eq!((name.as_str(), w, h), (ICON_SPRITE, 15, 15));
        assert_eq!(pixels.len(), 15 * 15 * 4);
        assert_eq!(pixels[3], 0, "the corner is clear");
        assert_eq!(pixels[(7 * 4) + 3], 255, "the cube's top point is drawn");
    }

    #[test]
    fn built_in_links_come_from_the_product_and_keep_the_first_registration() {
        let mods = ModList::default();
        let plain = ModsScreen::with_links(427, 240, false, &mods, &[], None);
        assert!(
            plain
                .entries
                .iter()
                .all(|entry| { entry.homepage.is_none() && entry.issues.is_none() })
        );
        assert_eq!(
            plain.entries[0].license_url.as_deref(),
            Some("https://aka.ms/MinecraftEULA")
        );
        let first = Links {
            id: "horizon",
            license: Some("https://example.org/LICENSE"),
            homepage: Some("https://example.org"),
            issues: Some("https://example.org/issues"),
        };
        let second = Links {
            homepage: Some("https://other.example.org"),
            ..first
        };
        let product = ModsScreen::with_links(427, 240, false, &mods, &[&first, &second], None);
        let entry = &product.entries[1];
        assert_eq!(entry.license_url.as_deref(), first.license);
        assert_eq!(entry.homepage.as_deref(), first.homepage);
        assert_eq!(entry.issues.as_deref(), first.issues);
    }

    fn atlas() -> HudAtlas {
        HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
            std::path::PathBuf::from("/nonexistent/horizon-test-assets"),
        ))
        .unwrap()
    }
    fn installed(id: &str, name: &str, native: Option<NativePage>) -> (Installed, ModInfo) {
        (
            Installed {
                id: id.into(),
                title: format!("{name} 1.0"),
                description: format!("{name} does things."),
                problem: None,
                dev: false,
                native,
            },
            ModInfo {
                name: name.into(),
                version: "1.0".into(),
                authors: vec!["Alex".into(), "Sam".into()],
                homepage: Some("https://example.org/zoom".into()),
                ..ModInfo::default()
            },
        )
    }
    fn mods(list: &[(Installed, ModInfo)]) -> ModList {
        let mut mods = ModList::default();
        for (row, info) in list {
            mods.installed.push(row.clone());
            mods.info.insert(row.id.clone(), info.clone());
        }
        mods
    }
    fn names(screen: &ModsScreen) -> Vec<&str> {
        screen
            .shown
            .iter()
            .map(|&i| screen.entries[i].name.as_str())
            .collect()
    }
    fn centre(r: [i32; 4]) -> (f64, f64) {
        (f64::from(r[0] + r[2] / 2), f64::from(r[1] + r[3] / 2))
    }

    #[test]
    fn the_list_has_the_built_in_entries_and_follows_the_search_and_the_sort() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut screen =
            ModsScreen::new(427, 240, false, &mods(&[installed("zoom", "Zoom", None)]));
        assert_eq!(names(&screen), ["Event Horizon", "Minecraft", "Zoom"]);
        // The sort button reverses the order.
        let (action, sound) =
            screen.click(&m, centre(screen.geo().sort).0, centre(screen.geo().sort).1);
        assert_eq!((action, sound), (Action::None, true));
        assert_eq!(names(&screen), ["Zoom", "Minecraft", "Event Horizon"]);
        // The search keeps the names that contain it, in any case.
        let (x, y) = centre(screen.geo().search);
        screen.click(&m, x, y);
        assert!(screen.search_focused());
        screen.type_text(&m, "OOM");
        assert_eq!(names(&screen), ["Zoom"]);
        // A lone match is selected; a click elsewhere takes the focus off the box.
        assert_eq!(screen.current().map(|e| e.id.as_str()), Some("zoom"));
        let (x, y) = centre(screen.geo().panel);
        screen.click(&m, x, y);
        assert!(!screen.search_focused());
        screen.search.focused = true;
        for _ in 0..3 {
            screen.erase(&m, 1);
        }
        // Everything is listed again and the selection stays.
        assert_eq!(names(&screen).len(), 3);
        assert_eq!(screen.current().map(|e| e.id.as_str()), Some("zoom"));
        // A search that drops the selected mod leaves nothing selected.
        screen.type_text(&m, "x");
        assert!(names(&screen).is_empty());
        assert!(screen.current().is_none());
    }

    #[test]
    fn the_visible_rows_are_pad_targets_and_a_target_selects_its_mod() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let installed_mods: Vec<_> = (0..12)
            .map(|i| installed(&format!("m{i}"), &format!("Mod {i:02}"), None))
            .collect();
        let list = mods(&installed_mods);
        let links = Links {
            id: "minecraft",
            license: None,
            homepage: None,
            issues: None,
        };
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[&links], None);
        // The row targets of the frame just drawn.
        let rows = |screen: &ModsScreen| -> Vec<[f32; 4]> {
            let _ = screen.draw(&m, (-1, -1), 0, 0);
            crate::widgets::end_frame(crate::widgets::generation() + 1);
            crate::widgets::last_targets()
                .iter()
                .filter(|t| matches!(t.kind, crate::widgets::Kind::Row))
                .map(|t| t.rect)
                .collect()
        };
        // The rows on screen, from the list's box and its scroll: a row out of view is not one.
        let visible = |screen: &ModsScreen| -> Vec<[f32; 4]> {
            let [x, y, _, h] = screen.geo().list;
            let amount = screen.list.amount as i32;
            (0..screen.shown.len() as i32)
                .filter_map(|p| {
                    let top = y + 2 - amount + p * ROW_H;
                    let (t, b) = (top.max(y), (top + ROW_H).min(y + h));
                    (b > t).then(|| [(x + 3) as f32, t as f32, 0.0, (b - t) as f32])
                })
                .collect()
        };
        let unscrolled = rows(&screen);
        assert!(!unscrolled.is_empty() && unscrolled.len() < screen.shown.len());
        let expected = visible(&screen);
        assert_eq!(unscrolled.len(), expected.len());
        for (got, want) in unscrolled.iter().zip(&expected) {
            assert_eq!([got[0], got[1], got[3]], [want[0], want[1], want[3]]);
        }
        // Scrolled to the last mod: only the rows in view register.
        screen.step(screen.shown.len() as i32);
        let scrolled = rows(&screen);
        let expected = visible(&screen);
        assert_eq!(scrolled.len(), expected.len());
        assert!(scrolled.len() < screen.shown.len());
        assert!(scrolled.iter().all(|r| r[1] >= screen.geo().list[1] as f32));
        // A pad's A on a fully visible row's target selects that mod.
        let target = scrolled
            .iter()
            .find(|r| r[3] == ROW_H as f32)
            .copied()
            .expect("a whole row in view");
        let (cx, cy) = (target[0] + 10.0, target[1] + target[3] / 2.0);
        // The mod whose row the target is: its place in the list, from the scroll.
        let [_, list_y, _, _] = screen.geo().list;
        let place = (target[1] as i32 - (list_y + 2 - screen.list.amount as i32)) / ROW_H;
        let want = screen.entries[screen.shown[place as usize]].name.clone();
        screen.click(&m, f64::from(cx), f64::from(cy));
        assert_eq!(screen.current().map(|e| e.name.clone()), Some(want));
    }

    #[test]
    fn the_mod_list_and_its_panel_fit_and_keep_separate_hit_targets() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let page = NativePage {
            settings: vec![crate::mod_list::NativeSetting {
                key: "open".into(),
                label: "Open".into(),
                tooltip: None,
                value: crate::mod_list::NativeSettingValue::Toggle(true),
            }],
            ..NativePage::default()
        };
        let (installed, mut info) = installed("zoom", "Zoom", Some(page));
        info.issues = Some("https://example.org/issues".into());
        let mods = mods(&[(installed, info)]);
        let [unicode_width, unicode_height] = crate::window::GuiSize::new([320, 240], 1, true)
            .size
            .map(|pixels| pixels as i32);
        for (width, height, frame_width) in [
            (unicode_width, unicode_height, 80),
            (320, 240, 170),
            (427, 240, 254),
            (640, 360, 254),
        ] {
            let mut screen = ModsScreen::new(width, height, true, &mods);
            let g = screen.geo();
            let [lx, ly, lw, lh] = g.list;
            let fits = |[x, y, w, h]: [i32; 4]| {
                w > 0 && h > 0 && x >= 0 && x + w <= width && y >= 0 && y + h <= height
            };
            assert!(fits(g.search) && fits(g.sort) && fits(g.list));
            let row = screen
                .shown
                .iter()
                .position(|&i| screen.entries[i].id == "zoom")
                .unwrap();
            let row_top = ly + 2 + row as i32 * ROW_H;
            if row_top + ROW_H > ly + lh {
                screen.scroll(f64::from(lx + 20), f64::from(ly + 1), -10.0);
            }
            let row_y = row_top - screen.list.amount as i32;
            screen.click(&m, f64::from(lx + 20), f64::from(row_y + ROW_H / 2));
            let draws = screen.draw(&m, (0, 0), 0, 0);
            let backgrounds: Vec<_> = draws
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Blit {
                        texture,
                        x,
                        y,
                        w,
                        h,
                        ..
                    } if texture == "textures/gui/inworld_menu_list_background.png" => {
                        Some([*x, *y, *w, *h])
                    }
                    _ => None,
                })
                .collect();
            let [frame, list] = backgrounds.as_slice() else {
                panic!("expected two column backgrounds")
            };
            assert_eq!(*list, g.list);
            assert!(
                lx + lw <= frame[0],
                "{width}x{height}: list ends at {}, panel starts at {}",
                lx + lw,
                frame[0]
            );
            assert_eq!(frame[2], frame_width);
            assert!(fits(*frame), "{width}x{height}: panel exceeds viewport");
            assert!(
                draws.iter().any(|draw| matches!(draw,
                    Draw::Fill {y0, x1, y1, color: -1, ..}
                        if *y0 == row_y && *y1 == row_y + ROW_H && *x1 <= frame[0]
                )),
                "{width}x{height}: the selected row should have a visible outline"
            );

            let expected = [
                Action::Link("https://example.org/zoom".into()),
                Action::Link("https://example.org/issues".into()),
                Action::Config(0),
                Action::OpenFolder,
                Action::Back,
            ];
            for (bounds, action) in g.buttons.into_iter().chain(g.footer).zip(expected) {
                assert!(
                    fits(bounds),
                    "{width}x{height}: button {bounds:?} exceeds viewport"
                );
                let [x, y, w, h] = bounds;
                assert!(draws.iter().any(
                    |draw| matches!(draw, Draw::Sprite { sprite, x: bx, y: by, w: bw, h: bh, .. }
                        if sprite == "widget/button" && (*bx, *by, *bw, *bh) == (x, y, w, h)
                    )
                ));
                assert_eq!(
                    screen.click(&m, f64::from(x) + 0.5, f64::from(y + h / 2)),
                    (action, true),
                    "{width}x{height}: action should work just inside the left edge",
                );
            }
        }
    }

    #[test]
    fn the_panel_buttons_follow_the_selected_mod() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let page = NativePage {
            settings: vec![crate::mod_list::NativeSetting {
                key: "open".into(),
                label: "Open".into(),
                tooltip: None,
                value: crate::mod_list::NativeSettingValue::Toggle(true),
            }],
            ..NativePage::default()
        };
        let list = mods(&[
            installed("zoom", "Zoom", Some(page)),
            installed("plain", "Plain", None),
        ]);
        let links = Links {
            id: "minecraft",
            license: None,
            homepage: Some("https://minecraft.net"),
            issues: Some("https://bugs.mojang.com"),
        };
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[&links], None);
        let click_row = |screen: &mut ModsScreen, name: &str| {
            let g = screen.geo();
            let at = screen
                .shown
                .iter()
                .position(|&i| screen.entries[i].name == name)
                .unwrap();
            let y = g.list[1] + 2 + at as i32 * ROW_H + ROW_H / 2;
            screen.click(&m, f64::from(g.list[0] + 20), f64::from(y))
        };
        let press = |screen: &mut ModsScreen, button: usize| {
            let (x, y) = centre(screen.geo().buttons[button]);
            screen.click(&m, x, y)
        };
        // Nothing selected: no button does anything.
        assert_eq!(press(&mut screen, 0), (Action::None, false));
        assert_eq!(click_row(&mut screen, "Zoom"), (Action::None, false));
        assert_eq!(
            press(&mut screen, 0),
            (Action::Link("https://example.org/zoom".into()), true)
        );
        // No issues link; Config opens the native mod's page, by its place in the installed list.
        assert_eq!(press(&mut screen, 1), (Action::None, false));
        assert_eq!(press(&mut screen, 2), (Action::Config(0), true));
        click_row(&mut screen, "Plain");
        assert_eq!(press(&mut screen, 2), (Action::None, false));
        // Minecraft's links are its own.
        click_row(&mut screen, "Minecraft");
        assert_eq!(
            press(&mut screen, 1),
            (Action::Link("https://bugs.mojang.com".into()), true)
        );
    }

    #[test]
    fn the_footer_asks_for_the_folder_and_the_way_back() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut screen = ModsScreen::new(427, 240, false, &ModList::default());
        let actions: Vec<_> = screen
            .geo()
            .footer
            .into_iter()
            .map(|r| {
                let (x, y) = centre(r);
                screen.click(&m, x, y)
            })
            .collect();
        assert_eq!(actions, [(Action::OpenFolder, true), (Action::Back, true)]);
    }

    /// Literal rectangles, not `geo()` read back: two 150 px buttons 4 px apart, centred, 11 px
    /// below the footer separator's row (`height - 38`); narrow screens shrink both equally.
    #[test]
    fn the_footer_buttons_sit_at_fixed_rectangles() {
        let footer = |w, h| {
            ModsScreen::new(w, h, false, &ModList::default())
                .geo()
                .footer
        };
        assert_eq!(footer(427, 240), [[61, 213, 150, 20], [215, 213, 150, 20]]);
        // Too narrow for 150 px: (240 - 4) / 2 = 118 each, flush to the edges.
        assert_eq!(footer(240, 180), [[0, 153, 118, 20], [122, 153, 118, 20]]);
    }

    #[test]
    fn a_click_on_the_id_or_the_version_copies_it() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut screen =
            ModsScreen::new(427, 240, false, &mods(&[installed("zoom", "Zoom", None)]));
        let mut copied = Vec::new();
        screen.select(screen.entries.iter().position(|e| e.id == "zoom").unwrap());
        let g = screen.geo();
        let e = screen.current().unwrap().clone();
        let (items, ..) = screen.panel_items(&m, &e);
        for placed in &items {
            if let Kind::Subtitle(pieces) = &placed.kind {
                for piece in pieces {
                    let at = [g.panel[0] + piece.x, g.panel[1] + placed.y, piece.w, 9];
                    let (x, y) = centre(at);
                    copied.push(screen.click(&m, x, y).0);
                }
            }
        }
        assert_eq!(
            copied,
            [Action::Copy("zoom".into()), Action::Copy("1.0".into())]
        );
    }

    #[test]
    fn the_arrow_keys_walk_the_list_and_scroll_it() {
        let list: Vec<_> = (0..20)
            .map(|i| installed(&format!("m{i:02}"), &format!("Mod {i:02}"), None))
            .collect();
        let mut screen = ModsScreen::new(427, 240, false, &mods(&list));
        screen.step(1);
        assert_eq!(
            screen.current().map(|e| e.name.as_str()),
            Some("Event Horizon")
        );
        for _ in 0..21 {
            screen.step(1);
        }
        assert_eq!(screen.current().map(|e| e.name.as_str()), Some("Mod 19"));
        assert!(screen.list.amount > 0.0);
        screen.step(1);
        assert_eq!(screen.current().map(|e| e.name.as_str()), Some("Mod 19"));
        screen.step(-30);
        assert_eq!(
            screen.current().map(|e| e.name.as_str()),
            Some("Event Horizon")
        );
        assert_eq!(screen.list.amount, 0.0);
    }

    /// A provider that lists the mods it was given and changes nothing.
    struct FakeLua(Vec<mod_entries::Entry>);
    impl Provider for FakeLua {
        fn entries(&self) -> Vec<mod_entries::Entry> {
            self.0.clone()
        }
        fn settings(&self, _: &str) -> Vec<mod_entries::SettingView> {
            Vec::new()
        }
        fn set(
            &self,
            _: &str,
            _: &str,
            _: mod_entries::ViewValue,
        ) -> Result<(), mod_entries::Fault> {
            Ok(())
        }
        fn reset(&self, _: &str, _: &str) -> Result<(), mod_entries::Fault> {
            Ok(())
        }
        fn reset_all(&self, _: &str) -> Result<(), mod_entries::Fault> {
            Ok(())
        }
        fn set_enabled(&self, _: &str, _: bool) -> Result<(), mod_entries::Fault> {
            Ok(())
        }
    }
    fn lua(id: &str, name: &str, status: mod_entries::Status, enabled: bool) -> mod_entries::Entry {
        mod_entries::Entry {
            id: id.into(),
            name: name.into(),
            version: "2.0".into(),
            authors: vec!["Kim".into(), "Lee".into()],
            description: format!("{name} is Lua."),
            side: mod_entries::Side::Both,
            enabled,
            status,
            settings: false,
            powers: false,
            icon_png: None,
        }
    }

    #[test]
    fn legacy_lua_mods_share_the_one_list_with_their_status() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let list = mods(&[installed("zoom", "Zoom", None)]);
        let provider = FakeLua(vec![
            lua("alpha", "Alpha", mod_entries::Status::Loaded, true),
            lua("beta", "Beta", mod_entries::Status::Disabled, false),
            lua(
                "gamma",
                "Gamma",
                mod_entries::Status::Refused {
                    key: String::new(),
                    args: Vec::new(),
                    reason: "Needs Lua 9".into(),
                },
                false,
            ),
        ]);
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
        assert_eq!(
            screen
                .entries
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            ["minecraft", "horizon", "zoom", "alpha", "beta", "gamma"]
        );
        let alpha = &screen.entries[3];
        assert_eq!(
            (
                alpha.version.as_str(),
                alpha.authors.as_str(),
                alpha.description.as_str()
            ),
            ("2.0", "Kim, Lee", "Alpha is Lua.")
        );
        assert!(alpha.status.is_none() && alpha.index.is_none() && !alpha.config);
        let off = tr("horizon.mods.screen.off.lua").with_color(d::GRAY);
        assert_eq!(screen.entries[4].status, Some(off));
        assert_eq!(
            screen.entries[5].status,
            Some(Text::literal("Needs Lua 9").with_color(RED))
        );
        // Search and sort reach the Lua rows like the others.
        screen.search.value = "gam".into();
        screen.refresh();
        assert_eq!(names(&screen), ["Gamma"]);
        screen.search.value.clear();
        screen.descending = true;
        screen.refresh();
        assert_eq!(
            names(&screen),
            [
                "Zoom",
                "Minecraft",
                "Gamma",
                "Event Horizon",
                "Beta",
                "Alpha"
            ]
        );
        // A Lua row has no settings page, so its Config button does nothing.
        screen.descending = false;
        screen.refresh();
        screen.select(3);
        let (x, y) = centre(screen.geo().buttons[2]);
        assert_eq!(screen.click(&m, x, y), (Action::None, false));
    }

    /// A provider that records each `set_enabled` call and refuses one with a fault when asked.
    struct Switch {
        mods: Vec<mod_entries::Entry>,
        refuse: bool,
        calls: std::sync::Mutex<Vec<(String, bool)>>,
    }
    impl Provider for Switch {
        fn entries(&self) -> Vec<mod_entries::Entry> {
            self.mods.clone()
        }
        fn settings(&self, _: &str) -> Vec<mod_entries::SettingView> {
            Vec::new()
        }
        fn set(
            &self,
            _: &str,
            _: &str,
            _: mod_entries::ViewValue,
        ) -> Result<(), mod_entries::Fault> {
            Ok(())
        }
        fn reset(&self, _: &str, _: &str) -> Result<(), mod_entries::Fault> {
            Ok(())
        }
        fn reset_all(&self, _: &str) -> Result<(), mod_entries::Fault> {
            Ok(())
        }
        fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), mod_entries::Fault> {
            self.calls.lock().unwrap().push((id.into(), enabled));
            if self.refuse {
                return Err(mod_entries::fault(
                    mod_entries::keys::FILE,
                    &[("mod", id), ("reason", "read only")],
                ));
            }
            Ok(())
        }
    }

    #[test]
    fn enter_opens_the_config_of_a_lua_row_that_has_settings_and_nothing_else() {
        let list = ModList::default();
        let mut with_settings = lua("alpha", "Alpha", mod_entries::Status::Loaded, true);
        with_settings.settings = true;
        let provider = FakeLua(vec![
            with_settings,
            lua("beta", "Beta", mod_entries::Status::Loaded, true),
        ]);
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
        screen.select(2);
        assert_eq!(screen.enter(), Some(Action::ConfigLua(0)));
        screen.select(3);
        assert_eq!(screen.enter(), None);
        // The search box keeps the key while it has the focus.
        screen.select(2);
        screen.search.focused = true;
        assert_eq!(screen.enter(), None);
    }

    #[test]
    fn the_panel_button_turns_a_lua_mod_off_and_on_and_shows_the_restart_note() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let list = ModList::default();
        let provider = Switch {
            mods: vec![lua("alpha", "Alpha", mod_entries::Status::Loaded, true)],
            refuse: false,
            calls: Default::default(),
        };
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
        screen.select(2);
        let (x, y) = centre(screen.geo().buttons[0]);
        let toggle = |screen: &mut ModsScreen| {
            let (action, _) = screen.click(&m, x, y);
            let Action::SetLua { index, enabled } = action else {
                panic!("expected a switch, got {action:?}");
            };
            screen.toggle_lua(&provider, index, enabled);
        };
        toggle(&mut screen);
        let note = tr("horizon.mods.screen.restart").with_color(GOLD);
        let off = tr("horizon.mods.screen.off.lua").with_color(d::GRAY);
        assert_eq!(
            screen.entries[2].status,
            Some(off.append(Text::literal("\n")).append(note.clone()))
        );
        assert_eq!(screen.entries[2].toggle, Some(false));
        toggle(&mut screen);
        assert_eq!(screen.entries[2].status, Some(note));
        assert_eq!(screen.entries[2].toggle, Some(true));
        assert_eq!(
            *provider.calls.lock().unwrap(),
            [("alpha".to_owned(), false), ("alpha".to_owned(), true)]
        );
    }

    #[test]
    fn a_refused_switch_shows_the_provider_fault_and_keeps_the_state() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let list = ModList::default();
        let provider = Switch {
            mods: vec![lua("alpha", "Alpha", mod_entries::Status::Loaded, true)],
            refuse: true,
            calls: Default::default(),
        };
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
        screen.select(2);
        let (x, y) = centre(screen.geo().buttons[0]);
        let (action, _) = screen.click(&m, x, y);
        assert_eq!(
            action,
            Action::SetLua {
                index: 0,
                enabled: false
            }
        );
        let Action::SetLua { index, enabled } = action else {
            unreachable!()
        };
        screen.toggle_lua(&provider, index, enabled);
        let fault = Text::translate(
            "mods.provider.file",
            &[Text::literal("alpha"), Text::literal("read only")],
        );
        assert_eq!(screen.entries[2].status, Some(fault.with_color(RED)));
        assert_eq!(screen.entries[2].toggle, Some(true));
    }

    /// A `w`x`h` opaque PNG, made in the test.
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let pixels = vec![255u8; (w * h * 4) as usize];
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
        out
    }

    #[test]
    fn a_refusal_shows_its_translation_with_the_arguments_or_its_reason_without_a_key() {
        let refused = |key: &str, args: Vec<(String, String)>| {
            lua(
                "gamma",
                "Gamma",
                mod_entries::Status::Refused {
                    key: key.into(),
                    args,
                    reason: "Needs Lua 9".into(),
                },
                false,
            )
        };
        let list = ModList::default();
        let provider = FakeLua(vec![
            refused(
                "lua_mod.refused.dependency_missing",
                vec![
                    ("id".into(), "Zed".into()),
                    ("requirement".into(), "^1".into()),
                ],
            ),
            refused(
                "lua_mod.refused.no_such_key",
                vec![("id".into(), "x".into())],
            ),
        ]);
        // The row's text, in the language given: (the keyed refusal, the unknown key).
        let shown = |language| {
            crate::lang::scoped(language, || {
                let screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
                (
                    screen.entries[2].status.as_ref().map(Text::plain),
                    screen.entries[3].status.as_ref().map(Text::plain),
                )
            })
            .0
        };
        let english = crate::lang::Language::of(
            "en_us",
            [(
                "lua_mod.refused.dependency_missing".to_owned(),
                "It needs %1$s %2$s, which is not installed.".to_owned(),
            )],
        );
        // The args fill the placeholders in order; a key the language lacks shows the reason.
        let (translated, unknown) = shown(english);
        assert_eq!(
            translated.as_deref(),
            Some("It needs Zed ^1, which is not installed.")
        );
        assert_eq!(unknown.as_deref(), Some("Needs Lua 9"));
        // With no keys at all, the keyed refusal falls back to the English reason too.
        let none = crate::lang::Language::of("en_us", Vec::<(String, String)>::new());
        let (fallback, unknown) = shown(none);
        assert_eq!(fallback.as_deref(), Some("Needs Lua 9"));
        assert_eq!(unknown.as_deref(), Some("Needs Lua 9"));
    }

    #[test]
    fn a_lua_icon_is_decoded_into_a_texture_and_a_bad_one_leaves_the_row() {
        let list = ModList::default();
        let mut good = lua("good", "Good", mod_entries::Status::Loaded, true);
        good.icon_png = Some(png(128, 128));
        let mut bad = lua("bad", "Bad", mod_entries::Status::Loaded, true);
        bad.icon_png = Some(b"not a png".to_vec());
        let provider = FakeLua(vec![good, bad]);
        let screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
        assert_eq!(screen.entries[2].icon.as_deref(), Some("lua/0/icon"));
        assert!(screen.icons.contains_key("lua/0/icon"));
        assert_eq!(screen.entries[3].icon, None);
        assert_eq!(screen.entries.len(), 4, "the row is still listed");
    }

    #[test]
    fn a_lua_panel_shows_its_side_and_a_native_one_shows_none() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let list = mods(&[installed("zoom", "Zoom", None)]);
        let provider = FakeLua(vec![lua(
            "alpha",
            "Alpha",
            mod_entries::Status::Loaded,
            true,
        )]);
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
        let badge = tr("horizon.mods.screen.badge.lua").with_color(d::GRAY);
        let side = field(
            "horizon.mods.screen.side",
            &crate::lang::get("horizon.mods.screen.side.both"),
            false,
        );
        let shows = |screen: &ModsScreen, entry: usize, text: &Text| {
            let (items, _, _) = screen.items(&m, &screen.entries[entry], PANEL_W);
            items.iter().any(|placed| {
                matches!(&placed.kind, Kind::Lines { lines, .. } if lines.iter().any(|(t, _)| t == text))
            })
        };
        assert!(shows(&screen, 3, &badge), "the Lua panel names its kind");
        assert!(shows(&screen, 3, &side), "the Lua panel names its side");
        assert!(
            !shows(&screen, 2, &badge),
            "a native mod's panel has no Lua badge"
        );
        assert!(
            !shows(&screen, 2, &side),
            "a native mod's panel has no Lua side"
        );
        assert_eq!(screen.entries[2].side, None);
        screen.search.value = "zoom".into();
        screen.refresh();
        assert_eq!(names(&screen), ["Zoom"]);
    }

    #[test]
    fn a_lua_mod_with_an_installed_id_shares_the_row_and_hides_nothing() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut list = mods(&[installed("shared", "Shared", None)]);
        list.enabled.insert("shared".into());
        let mut provider_entry = lua(
            "shared",
            "Shared Lua",
            mod_entries::Status::Refused {
                key: String::new(),
                args: Vec::new(),
                reason: "Needs Lua 9".into(),
            },
            false,
        );
        provider_entry.settings = true;
        provider_entry.powers = true;
        let provider = FakeLua(vec![provider_entry]);
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
        assert_eq!(screen.entries.len(), 3, "no second Lua row");
        screen.search.value = "shared".into();
        screen.refresh();
        assert_eq!(names(&screen), ["Shared"]);
        let entry = screen
            .entries
            .iter()
            .find(|entry| entry.id == "shared")
            .unwrap();
        assert_eq!(entry.index, Some(0));
        assert_eq!(entry.lua, Some(0));
        assert!(entry.config, "Lua settings and powers open from this row");
        assert_eq!(entry.toggle, None, "a refusal has no switch");
        assert_eq!(
            entry.status,
            Some(Text::literal("Needs Lua 9").with_color(RED))
        );
        screen.select(2);
        let (x, y) = centre(screen.geo().buttons[2]);
        assert_eq!(screen.click(&m, x, y), (Action::ConfigLua(0), true));
    }

    #[test]
    fn a_horizon_hmod_keeps_the_regular_panel_buttons() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut list = mods(&[installed("shared", "Shared", None)]);
        list.enabled.insert("shared".into());
        let mut provider_entry = lua("shared", "Shared Lua", mod_entries::Status::Loaded, true);
        provider_entry.settings = true;
        let provider = FakeLua(vec![provider_entry]);
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
        screen.select(2);
        let (x, y) = centre(screen.geo().buttons[0]);
        assert_eq!(
            screen.click(&m, x, y),
            (Action::Link("https://example.org/zoom".into()), true)
        );
        let (x, y) = centre(screen.geo().buttons[2]);
        assert_eq!(screen.click(&m, x, y), (Action::ConfigLua(0), true));
    }

    #[test]
    fn without_a_provider_the_list_is_the_built_in_and_installed_entries() {
        let list = mods(&[installed("zoom", "Zoom", None)]);
        let screen = ModsScreen::with_links(427, 240, false, &list, &[], None);
        assert_eq!(names(&screen), ["Event Horizon", "Minecraft", "Zoom"]);
    }

    #[test]
    fn a_stopped_or_unlisted_mod_says_so_in_its_panel() {
        let (mut broken, info) = installed("broken", "Broken", None);
        broken.problem = Some("Not loaded: boom".into());
        let screen = ModsScreen::new(427, 240, false, &mods(&[(broken, info)]));
        let note = screen
            .entries
            .iter()
            .find(|e| e.id == "broken")
            .and_then(|e| e.status.as_ref())
            .map(Text::plain);
        assert_eq!(note.as_deref(), Some("Not loaded: boom"));
        // Without a problem, a mod that is not on says that instead.
        let (idle, info) = installed("idle", "Idle", None);
        let screen = ModsScreen::new(427, 240, false, &mods(&[(idle, info)]));
        let idle = screen.entries.iter().find(|e| e.id == "idle").unwrap();
        assert!(idle.status.is_some());
    }

    #[test]
    fn a_loading_warning_shows_in_the_players_language_without_failing_the_row() {
        let (mut row, mut info) = installed("warns", "Warns", None);
        row.dev = true;
        info.warnings = vec![("test.warn.optional".into(), vec!["jei".into()])];
        let note = |language| {
            crate::lang::scoped(language, || {
                let screen =
                    ModsScreen::new(427, 240, false, &mods(&[(row.clone(), info.clone())]));
                let entry = screen.entries.iter().find(|e| e.id == "warns").unwrap();
                entry.note.as_ref().map(Text::plain)
            })
            .0
        };
        let english = crate::lang::Language::of(
            "en_us",
            [(
                "test.warn.optional".to_owned(),
                "No %s: recipes hidden".to_owned(),
            )],
        );
        assert_eq!(note(english).as_deref(), Some("No jei: recipes hidden"));
        let missing = crate::lang::Language::of("en_us", Vec::<(String, String)>::new());
        assert_eq!(note(missing).as_deref(), Some("test.warn.optional"));
    }

    #[test]
    fn all_loading_notices_remain_visible_beside_failed_and_off_status() {
        let language = crate::lang::Language::of(
            "en_us",
            [
                (
                    "horizon.mods.screen.off".to_owned(),
                    "Off for this launch".to_owned(),
                ),
                ("test.first".to_owned(), "First warning: %s".to_owned()),
                ("test.second".to_owned(), "Second override: %s".to_owned()),
            ],
        );
        let _ = crate::lang::scoped(language, || {
            for problem in [None, Some("Refused fixture")] {
                let (mut row, mut info) = installed("warns", "Warns", None);
                row.problem = problem.map(str::to_owned);
                info.warnings = vec![
                    ("test.first".into(), vec!["other".into()]),
                    ("test.second".into(), vec!["third".into()]),
                ];
                let screen = ModsScreen::new(427, 240, false, &mods(&[(row, info)]));
                let entry = screen
                    .entries
                    .iter()
                    .find(|entry| entry.id == "warns")
                    .unwrap();
                assert_eq!(
                    entry.status.as_ref().unwrap().plain(),
                    problem.unwrap_or("Off for this launch")
                );
                assert_eq!(
                    entry.note.as_ref().unwrap().plain(),
                    "First warning: other\n\nSecond override: third"
                );
            }
        });
    }

    #[test]
    fn scrolling_long_notices_keeps_the_selected_mod_and_failure_status_fixed() {
        let language = crate::lang::Language::of(
            "en_us",
            [
                (
                    "horizon.mods.screen.off".to_owned(),
                    "Off for this launch".to_owned(),
                ),
                ("test.long".to_owned(), "%s".to_owned()),
            ],
        );
        let _ = crate::lang::scoped(language, || {
            let atlas = atlas();
            let m = Measure(&atlas.font);
            for problem in [None, Some("Refused fixture")] {
                let (mut row, mut info) = installed("warns", "Warns", None);
                row.problem = problem.map(str::to_owned);
                info.warnings = vec![(
                    "test.long".into(),
                    vec!["A complete warning sentence. ".repeat(100)],
                )];
                let mut screen = ModsScreen::new(427, 240, false, &mods(&[(row, info)]));
                screen.select(
                    screen
                        .entries
                        .iter()
                        .position(|entry| entry.id == "warns")
                        .unwrap(),
                );
                let [px, py, _, view] = screen.geo().panel;
                let at = |draws: &[Draw], expected: &str| {
                    draws.iter().find_map(|draw| match draw {
                        Draw::Text { text, x, y, .. } if *x >= px && text.plain() == expected => {
                            Some((*x, *y))
                        }
                        _ => None,
                    })
                };
                let before = screen.draw(&m, (0, 0), 0, 0);
                assert!(screen.panel_content.get() > view);
                screen.scroll(f64::from(px + 20), f64::from(py + view - 1), -100.0);
                assert!(screen.panel.amount > 0.0);
                let after = screen.draw(&m, (0, 0), 0, 0);
                for text in [
                    "Warns",
                    "warns",
                    "1.0",
                    problem.unwrap_or("Off for this launch"),
                ] {
                    assert!(at(&before, text).is_some(), "missing header: {text}");
                    assert_eq!(
                        at(&before, text),
                        at(&after, text),
                        "scrolled header: {text}"
                    );
                }
            }
        });
    }

    #[test]
    fn a_tall_failure_status_leaves_the_whole_small_pane_scrollable() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let (mut row, mut info) = installed("failed", "Failed", None);
        row.problem = Some("A complete refusal sentence. ".repeat(12));
        info.warnings = vec![(
            "test.long".into(),
            vec!["An overflowing warning. ".repeat(100)],
        )];
        let mut screen = ModsScreen::new(427, 100, false, &mods(&[(row, info)]));
        screen.select(0);
        screen.draw(&m, (0, 0), 0, 0);
        assert_eq!(screen.panel_pinned.get(), 0);
        assert!(screen.panel_content.get() > screen.geo().panel[3]);
    }

    /// `BackgroundWithPipingWidget`: the info panel is framed like the list, 2 px beyond its
    /// 250 px contents on every side, with the list's background between two separators.
    #[test]
    fn the_info_panel_has_the_lists_background_and_separators() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let screen = ModsScreen::new(427, 240, false, &ModList::default());
        let [px, py, _, view] = screen.geo().panel;
        let draws = screen.draw(&m, (0, 0), 0, 0);
        let blit = |texture: &str, x: i32, y: i32, w: i32, h: i32| {
            draws.iter().any(|call| {
                matches!(call, Draw::Blit { texture: t, x: bx, y: by, w: bw, h: bh, .. }
                    if t == texture && (*bx, *by, *bw, *bh) == (x, y, w, h))
            })
        };
        assert!(blit(
            "textures/gui/menu_list_background.png",
            px - 2,
            py - 2,
            254,
            view + 4
        ));
        assert!(blit(
            "textures/gui/header_separator.png",
            px - 2,
            py - 2,
            254,
            2
        ));
        assert!(blit(
            "textures/gui/footer_separator.png",
            px - 2,
            py + view,
            254,
            2
        ));
    }

    #[test]
    fn the_panel_frame_is_drawn_before_the_list() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let screen = ModsScreen::new(427, 240, false, &ModList::default());
        let [px, _, _, _] = screen.geo().panel;
        let [lx, ..] = screen.geo().list;
        let draws = screen.draw(&m, (0, 0), 0, 0);
        let background_at = |x: i32| {
            draws.iter().position(|call| {
                matches!(call, Draw::Blit { texture, x: bx, .. }
                    if texture == "textures/gui/menu_list_background.png" && *bx == x)
            })
        };
        let (frame, list) = (background_at(px - 2).unwrap(), background_at(lx).unwrap());
        assert!(frame < list, "frame at {frame}, list at {list}");
    }

    /// `n` Lua mods named `Lua 00`, `Lua 01`..., each with `icon` as its PNG when given.
    fn lua_mods(n: usize, icon: Option<&[u8]>) -> FakeLua {
        FakeLua(
            (0..n)
                .map(|i| {
                    let mut entry = lua(
                        &format!("lua{i:02}"),
                        &format!("Lua {i:02}"),
                        mod_entries::Status::Loaded,
                        true,
                    );
                    entry.icon_png = icon.map(<[u8]>::to_vec);
                    entry
                })
                .collect(),
        )
    }

    /// A `side`x`side` RGBA PNG of pseudo-random pixels, which deflate cannot shrink: its encoded
    /// size is about `side * side * 4` bytes, so 255 gives just under `hlua::MAX_ICON`.
    fn noise_png(side: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, side, side);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut seed = 0x2545_f491_u32;
        let pixels: Vec<u8> = (0..side * side * 4)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as u8
            })
            .collect();
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
        out
    }

    /// What one screen with `n` Lua mods costs, in milliseconds (averages over `FRAMES` calls).
    struct Timings {
        construct: f64,
        layout: f64,
        first_frame: f64,
        frame: f64,
        filtered_frame: f64,
        step: f64,
        icon_binding: f64,
    }

    const FRAMES: u32 = 200;

    fn ms(since: std::time::Instant, calls: u32) -> f64 {
        since.elapsed().as_secs_f64() * 1000.0 / f64::from(calls)
    }

    /// Builds a 427x240 Mods screen with `n` Lua mods (each with `icon`), and times it. The search
    /// filter `Lua 04` keeps one of them; the list is walked 50 steps.
    fn time_screen(label: &str, n: usize, icon: Option<&[u8]>) -> Timings {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let list = ModList::default();
        let provider = lua_mods(n, icon);

        let start = std::time::Instant::now();
        let mut screen = ModsScreen::with_links(427, 240, false, &list, &[], Some(&provider));
        let construct = ms(start, 1);

        let start = std::time::Instant::now();
        for _ in 0..FRAMES {
            screen.resize(427, 240);
        }
        let layout = ms(start, FRAMES);

        let start = std::time::Instant::now();
        let first = std::hint::black_box(screen.draw(&m, (0, 0), 0, 0));
        let first_frame = ms(start, 1);
        drop(first);

        let mut patches = Vec::new();
        let mut icon_binding = std::time::Duration::ZERO;
        let start = std::time::Instant::now();
        for _ in 0..FRAMES {
            let mut draws = std::hint::black_box(screen.draw(&m, (0, 0), 0, 0));
            patches.clear();
            let bind = std::time::Instant::now();
            screen.bind_icons(&mut draws, &atlas, &mut patches);
            icon_binding += bind.elapsed();
            std::hint::black_box(&draws);
        }
        let frame = ms(start, FRAMES) - icon_binding.as_secs_f64() * 1000.0 / f64::from(FRAMES);
        let icon_binding = icon_binding.as_secs_f64() * 1000.0 / f64::from(FRAMES);

        screen.search.value = "Lua 04".into();
        screen.refresh();
        let start = std::time::Instant::now();
        for _ in 0..FRAMES {
            std::hint::black_box(screen.draw(&m, (0, 0), 0, 0));
        }
        let filtered_frame = ms(start, FRAMES);
        screen.search.value.clear();
        screen.refresh();

        let start = std::time::Instant::now();
        for _ in 0..50 {
            screen.step(1);
        }
        let step = ms(start, 50);

        let t = Timings {
            construct,
            layout,
            first_frame,
            frame,
            filtered_frame,
            step,
            icon_binding,
        };
        eprintln!(
            "mods_screen {label:<24} construct {:8.2} ms  layout {:7.4} ms  first frame {:7.3} ms  \
             frame {:7.3} ms (icon binding {:6.3} ms)  filtered frame {:7.3} ms  step {:7.4} ms",
            t.construct, t.layout, t.first_frame, t.frame, t.icon_binding, t.filtered_frame, t.step
        );
        t
    }

    #[test]
    fn mods_screen_timings_with_128_pixel_icons() {
        let icon = png(128, 128);
        let five = time_screen("5 mods, 128px icons", 5, Some(&icon));
        let fifty = time_screen("50 mods, 128px icons", 50, Some(&icon));
        assert!(
            fifty.construct < 2000.0,
            "construction {:.1} ms",
            fifty.construct
        );
        assert!(
            fifty.frame < 25.0,
            "a 50-mod frame averages {:.2} ms (5 mods: {:.3} ms)",
            fifty.frame,
            five.frame
        );
    }

    #[test]
    fn mods_screen_timings_with_the_largest_icons() {
        // `event_horizon_lua::hlua::MAX_ICON`, which this crate does not depend on.
        const MAX_ICON: usize = 256 * 1024;
        let icon = noise_png(255);
        assert!(
            icon.len() <= MAX_ICON,
            "{} bytes is over MAX_ICON",
            icon.len()
        );
        eprintln!(
            "mods_screen: largest icon is a 255x255 RGBA noise PNG of {} bytes (MAX_ICON {MAX_ICON})",
            icon.len()
        );
        let five = time_screen("5 mods, max icons", 5, Some(&icon));
        let fifty = time_screen("50 mods, max icons", 50, Some(&icon));
        assert!(
            fifty.construct < 2000.0,
            "construction {:.1} ms",
            fifty.construct
        );
        assert!(
            fifty.frame < 25.0,
            "a 50-mod frame averages {:.2} ms (5 mods: {:.3} ms)",
            fifty.frame,
            five.frame
        );
    }
}
