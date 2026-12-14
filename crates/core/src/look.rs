//! What Trice reads of an app's window, and how far operating it reaches
//! (ADR 0017).

use crate::ActionClass;

/// The most controls a look shows; past this the rest are counted.
const SHOWN: usize = 600;
/// The most controls scrolled out of view a look keeps for `find`, apart
/// from those it shows, so that they never crowd out what is in view.
const AWAY: usize = 1_200;
/// The most a look tells the model, in tokens as a model counts them, about
/// four characters each. The controls past it stay numbered; `find` reaches
/// them.
const BUDGET: usize = 3_500;
/// The most controls a search of a look lists.
const FOUND: usize = 40;

/// The most controls named as the closest when a search finds nothing.
const CLOSEST: usize = 3;
/// The most characters of a name or a value a look shows.
const NAME: usize = 100;
const VALUE: usize = 200;

/// One thing in an app's window that Trice can read or operate, as the
/// app describes it to the system's accessibility interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    /// How many shown controls it sits inside.
    pub depth: usize,
    /// What sort of control it is.
    pub kind: Kind,
    /// The app's own word for its sort, such as "search box"; may be empty.
    pub role: String,
    /// Its label, such as "Play"; empty when the app gives none.
    pub name: String,
    /// What a field holds, or a slider's value. Never what a password
    /// field holds.
    pub value: Option<String>,
    /// How it is now.
    pub state: State,
}

/// What sort of control it is, in the words the model reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A button.
    Button,
    /// A text field or another control that takes typed text.
    Field,
    /// A document, such as the page of an editor or a web page.
    Document,
    /// Text that is only read.
    Text,
    /// A link.
    Link,
    /// A checkbox or a switch.
    CheckBox,
    /// One of a set of options.
    RadioButton,
    /// A tab.
    Tab,
    /// A list or a tree.
    List,
    /// An entry of a list, a tree or a table.
    Item,
    /// A menu or a menu bar.
    Menu,
    /// An entry of a menu.
    MenuItem,
    /// A field with a list to choose from, such as a combo box.
    Choice,
    /// A table or a grid.
    Table,
    /// A row of a table.
    Row,
    /// A cell of a table.
    Cell,
    /// A slider, a spinner or a progress bar.
    Slider,
    /// Controls that belong together, such as a pane.
    Group,
    /// A toolbar.
    Toolbar,
    /// An image.
    Image,
    /// A window or a dialog.
    Window,
    /// Anything else.
    Other,
}

impl Kind {
    /// The word the model and the user read for this sort of control.
    pub fn word(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::Field => "field",
            Self::Document => "document",
            Self::Text => "text",
            Self::Link => "link",
            Self::CheckBox => "checkbox",
            Self::RadioButton => "radio button",
            Self::Tab => "tab",
            Self::List => "list",
            Self::Item => "item",
            Self::Menu => "menu",
            Self::MenuItem => "menu item",
            Self::Choice => "dropdown",
            Self::Table => "table",
            Self::Row => "row",
            Self::Cell => "cell",
            Self::Slider => "slider",
            Self::Group => "group",
            Self::Toolbar => "toolbar",
            Self::Image => "image",
            Self::Window => "window",
            Self::Other => "control",
        }
    }

    /// Whether using it does something, as a button does, rather than
    /// holding or showing something.
    fn presses(self) -> bool {
        matches!(
            self,
            Self::Button | Self::Link | Self::MenuItem | Self::Other
        )
    }
}

/// How a control is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    /// It takes input; a greyed-out control does not.
    pub enabled: bool,
    /// It has the keyboard.
    pub focused: bool,
    /// Whether a checkbox or a toggle is on, where it is one.
    pub checked: Option<bool>,
    /// Whether a menu, a tree item or a dropdown is open, where it opens.
    pub expanded: Option<bool>,
    /// It is the chosen entry of a list or the shown tab.
    pub selected: bool,
    /// It takes typed text.
    pub editable: bool,
    /// It is a password field.
    pub secret: bool,
    /// It is scrolled out of the window's view: a look leaves it out of
    /// what it shows, and `find` reaches it.
    pub offscreen: bool,
}

/// What Trice reads of one app window for the model: the app, the window's
/// title and its controls in reading order, numbered from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// The app's name, such as "Spotify".
    pub app: String,
    /// The window's title.
    pub title: String,
    /// The controls shown, in reading order.
    pub controls: Vec<Control>,
    /// How many controls were left out past the most a look keeps.
    pub more: usize,
}

impl Look {
    /// The look as the model reads it: a heading, then one control a line,
    /// indented by depth and numbered, up to a budget of tokens. What does
    /// not fit is counted at the end; `find` reaches it.
    pub fn text(&self) -> String {
        let mut text = self.heading();
        if self.controls.is_empty() {
            text.push_str(&format!("\n{} shows no controls Trice can read.", self.app));
        }
        let mut used = text.chars().count();
        let mut shown = 0;
        for (i, control) in self.controls.iter().enumerate() {
            if control.state.offscreen {
                continue;
            }
            let line = format!("\n{}", self.numbered(i, control));
            used += line.chars().count();
            if used > BUDGET * 4 {
                break;
            }
            text.push_str(&line);
            shown += 1;
        }
        let left = self.controls.len() - shown + self.more;
        if left > 0 {
            text.push_str(&format!(
                "\n… and {left} more controls, left out to keep this short. \
                 Search for one with find."
            ));
        }
        text
    }

    /// The controls whose sort, name or value holds every word of `query`,
    /// ignoring case and accents, each with its number and the named
    /// control it sits in.
    pub fn find(&self, query: &str) -> String {
        let words: Vec<String> = fold(query).split_whitespace().map(str::to_owned).collect();
        let matches: Vec<usize> = (0..self.controls.len())
            .filter(|&i| {
                let control = &self.controls[i];
                let value = control.value.as_deref().unwrap_or_default();
                let hay = fold(&format!("{} {} {value}", control.line_kind(), control.name));
                !words.is_empty() && words.iter().all(|word| hay.contains(word.as_str()))
            })
            .collect();
        let mut text = self.heading();
        if matches.is_empty() {
            text.push_str(&format!(
                "\nNo control among {} matches “{}”.",
                self.controls.len(),
                cut(query, NAME)
            ));
            let closest = self.closest(&words);
            if !closest.is_empty() {
                let called: Vec<String> = closest.iter().map(|c| c.called()).collect();
                text.push_str(&format!(" Closest: {}.", called.join(", ")));
            }
            return text;
        }
        let mut used = text.chars().count();
        let mut listed = 0;
        for &i in matches.iter().take(FOUND) {
            let mut line = format!("\n{}", self.numbered(i, &self.controls[i]).trim_start());
            if let Some(container) = self.container(i) {
                line.push_str(&format!(" — in {}", container.called()));
            }
            used += line.chars().count();
            if used > BUDGET * 4 {
                break;
            }
            text.push_str(&line);
            listed += 1;
        }
        if listed < matches.len() {
            text.push_str(&format!(
                "\n… and {} more matches; search for more words to narrow them.",
                matches.len() - listed
            ));
        }
        text
    }

    /// Up to `CLOSEST` controls whose names have, for each of the folded
    /// `words`, a word within a few typing slips of it, the nearest first:
    /// a lead for a search that found nothing, such as a contact named
    /// "Jaimy" for "Jamie".
    fn closest(&self, words: &[String]) -> Vec<&Control> {
        let mut near: Vec<(usize, usize)> = Vec::new();
        for (i, control) in self.controls.iter().enumerate() {
            let name = fold(&control.name);
            let theirs: Vec<&str> = name
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect();
            let mut total = 0;
            for word in words {
                let best = theirs.iter().filter_map(|other| slips(word, other)).min();
                match best {
                    Some(slips) => total += slips,
                    None => {
                        total = usize::MAX;
                        break;
                    }
                }
            }
            if !words.is_empty() && total != usize::MAX {
                near.push((total, i));
            }
        }
        // The nearest first; of equal ones, the earlier in the window.
        near.sort();
        near.into_iter()
            .take(CLOSEST)
            .map(|(_, i)| &self.controls[i])
            .collect()
    }

    /// The nearest named control that holds control `i`.
    fn container(&self, i: usize) -> Option<&Control> {
        let mut depth = self.controls[i].depth;
        self.controls[..i].iter().rev().find(|above| {
            let holds = above.depth < depth;
            if holds {
                depth = above.depth;
            }
            holds && !above.name.trim().is_empty()
        })
    }

    /// The app and the window's title, as a look begins.
    fn heading(&self) -> String {
        match self.title.trim() {
            "" => self.app.clone(),
            title => format!("{}, window “{}”", self.app, cut(title, NAME)),
        }
    }

    /// Control `i` on a line of its own: indented by depth and numbered.
    pub(crate) fn numbered(&self, i: usize, control: &Control) -> String {
        format!(
            "{}[{}] {}",
            "  ".repeat(control.depth),
            i + 1,
            control.line()
        )
    }

    /// The control the model calls `number`, counting from 1.
    pub fn control(&self, number: u32) -> Option<&Control> {
        let i = usize::try_from(number).ok()?.checked_sub(1)?;
        self.controls.get(i)
    }

    /// The control that has the keyboard, if one shown does.
    pub fn focused(&self) -> Option<&Control> {
        self.controls.iter().find(|c| c.state.focused)
    }

    /// Whether the window shows a page: a document that holds controls or
    /// takes text. A browser, or an app built on one, shows none while
    /// another window covers it.
    pub fn shows_page(&self) -> bool {
        self.more > 0
            || self.controls.iter().enumerate().any(|(i, control)| {
                control.kind == Kind::Document
                    && (control.state.editable
                        || self
                            .controls
                            .get(i + 1)
                            .is_some_and(|next| next.depth > control.depth))
            })
    }

    /// What control `number` is of a grid of cells, such as a sheet: the
    /// table itself, or a cell of it, in a row of it or not; none if it is
    /// neither. A field in a table stays a field.
    pub fn grid(&self, number: u32) -> Option<Grid> {
        let i = usize::try_from(number).ok()?.checked_sub(1)?;
        let control = self.controls.get(i)?;
        match control.kind {
            Kind::Table => return Some(Grid::Table),
            Kind::Cell | Kind::Item | Kind::Text | Kind::Other => {}
            _ => return None,
        }
        // The controls it sits inside, nearest first, up to a table.
        let mut depth = control.depth;
        for outer in self.controls[..i].iter().rev() {
            if outer.depth >= depth {
                continue;
            }
            match outer.kind {
                Kind::Table => return Some(Grid::Cell),
                Kind::Row => depth = outer.depth,
                _ => return None,
            }
        }
        None
    }
}

/// What a control is of a grid of cells (see [`Look::grid`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grid {
    /// The grid itself, which types where its selection is.
    Table,
    /// One of its cells.
    Cell,
}

impl Control {
    /// Whether `now`, read again where this control was, is still it: the
    /// same kind and name. A field named for what it holds, such as a name
    /// box that shows the selected cell, is renamed whenever what it holds
    /// changes, so for one the kind and that naming are enough. A field
    /// named by a sentence keeps every word of it when its placeholder fills
    /// in: Firefox's address bar, "Search or enter address", becomes "Search
    /// with Google or enter address" once its search engine is known, even
    /// while Trice types into it.
    pub fn still_is(&self, now: &Control) -> bool {
        self.kind == now.kind
            && (self.name.trim() == now.name.trim()
                || self.named_for_value() && now.named_for_value()
                || self.state.editable && now.state.editable && reworded(&self.name, &now.name))
    }

    /// Whether the control holds the name of a file to save or open, in a
    /// file dialog.
    pub fn names_a_file(&self) -> bool {
        let name = self.name.trim().trim_end_matches(':').trim().to_lowercase();
        FILE_NAMES.contains(&name.as_str())
    }

    /// Whether the control is a field whose name is what it holds.
    fn named_for_value(&self) -> bool {
        self.kind == Kind::Field
            && self
                .value
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty() && value.trim() == self.name.trim())
    }

    /// What the control is called, for a sentence: its kind and name, such
    /// as button “Send”, or "an unnamed button".
    pub fn called(&self) -> String {
        let kind = match (self.kind, self.role.trim()) {
            (Kind::Other, role) if !role.is_empty() => cut(role, 30),
            (kind, _) => kind.word().to_owned(),
        };
        match self.name.trim() {
            "" => format!("an unnamed {kind}"),
            name => format!("{kind} “{}”", cut(name, NAME)),
        }
    }

    /// What sort of control it is, in the app's own word where it has one.
    fn line_kind(&self) -> String {
        match (self.kind, self.role.trim()) {
            (Kind::Other, role) if !role.is_empty() => cut(role, 30),
            (kind, _) => kind.word().to_owned(),
        }
    }

    /// The control on one line, without its number: kind, name, value and
    /// what is notable about its state.
    pub(crate) fn line(&self) -> String {
        let mut line = self.line_kind();
        if !self.name.trim().is_empty() {
            line.push_str(&format!(" “{}”", cut(self.name.trim(), NAME)));
        }
        line.push_str(&self.details());
        line
    }

    /// What a line says after the name: the value and the notable state,
    /// as ` = “lofi” (focused)`; empty when there is neither.
    pub(crate) fn details(&self) -> String {
        let mut line = String::new();
        match &self.value {
            _ if self.state.secret => {}
            Some(value) if !value.is_empty() && value.trim() != self.name.trim() => {
                line.push_str(&format!(" = “{}”", cut(value, VALUE)));
            }
            _ => {}
        }
        let state = self.state;
        let mut notes = Vec::new();
        if state.secret {
            notes.push("password");
        }
        if state.focused {
            notes.push("focused");
        }
        match state.checked {
            Some(true) => notes.push("on"),
            Some(false) => notes.push("off"),
            None => {}
        }
        match state.expanded {
            Some(true) => notes.push("open"),
            Some(false) => notes.push("closed"),
            None => {}
        }
        if state.selected {
            notes.push("selected");
        }
        if !state.enabled {
            notes.push("disabled");
        }
        if state.offscreen {
            notes.push("out of view");
        }
        if !notes.is_empty() {
            line.push_str(&format!(" ({})", notes.join(", ")));
        }
        line
    }
}

/// How many typing slips (an inserted, dropped or changed letter, or two
/// letters swapped) lie between the folded words `wanted` and `word`, when
/// that is few enough for them to be the same word: at most two fifths of
/// the wanted word's length, and at least one. Words that differ by more in
/// length, and long ones, are not compared.
fn slips(wanted: &str, word: &str) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (wanted.chars().collect(), word.chars().collect());
    let allowed = (a.len() * 2 / 5).max(1);
    if a.len() > 40 || b.len() > 40 || a.len().abs_diff(b.len()) > allowed {
        return None;
    }
    // Optimal string alignment distance, row by row.
    let mut before: Vec<usize> = vec![0; b.len() + 1];
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let two_back = before;
        before = row.clone();
        row[0] = i;
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (before[j] + 1)
                .min(row[j - 1] + 1)
                .min(before[j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(two_back[j - 2] + 1);
            }
        }
    }
    let slips = row[b.len()];
    (slips <= allowed).then_some(slips)
}

/// `text` in lower case with its accents taken off, so that a search for
/// "cafe" finds "Café" and "strasse" finds "Straße".
pub(crate) fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {}
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => folded.push('a'),
            'ç' => folded.push('c'),
            'è' | 'é' | 'ê' | 'ë' => folded.push('e'),
            'ì' | 'í' | 'î' | 'ï' => folded.push('i'),
            'ñ' => folded.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => folded.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => folded.push('u'),
            'ý' | 'ÿ' => folded.push('y'),
            'ß' => folded.push_str("ss"),
            'æ' => folded.push_str("ae"),
            'œ' => folded.push_str("oe"),
            c => folded.push(c),
        }
    }
    folded
}

/// `text` on one line and at most `most` characters long, with an ellipsis
/// where it was cut.
fn cut(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

/// A control as the platform found it, before Trice decides what a look
/// shows of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// How deep it sits in the window, the window being 0.
    pub depth: usize,
    /// Whether it is scrolled out of view.
    pub offscreen: bool,
    /// Whether it sits in a closed menu, which some apps keep with no room
    /// on the screen: a look neither shows nor finds it.
    pub folded: bool,
    /// The control, its own depth not yet set.
    pub control: Control,
}

/// The controls a look shows of `found`, a window's controls in reading
/// order with the window itself first, each with the index in `found` it
/// came from, and how many were left out past the most a look shows.
///
/// A control scrolled out of view, while its window is in view, is kept
/// marked so, for `find`; one in a closed menu is left out, as are unnamed
/// groups, text and images, and text that only repeats the name of the
/// control it sits in. What sits inside a control left out moves up to the
/// control around it; what is in view sits only in controls in view, as it
/// shows.
pub fn shown(found: &[Found]) -> (Vec<(usize, Control)>, usize) {
    let Some(window) = found.first() else {
        return (Vec::new(), 0);
    };
    let window_hidden = window.offscreen;
    // Ancestors so far: depth in the window, the name where kept, and
    // whether that one is out of view.
    let mut around: Vec<(usize, Option<&str>, bool)> = Vec::new();
    let mut shown = Vec::new();
    let (mut in_view, mut away, mut more) = (0, 0, 0);
    for (i, item) in found.iter().enumerate().skip(1) {
        while around
            .last()
            .is_some_and(|(depth, ..)| *depth >= item.depth)
        {
            around.pop();
        }
        let control = &item.control;
        let name = control.name.trim();
        let parent = around.iter().rev().find_map(|(_, name, _)| *name);
        let unnamed = name.is_empty();
        let left_out = (item.folded && !window_hidden)
            || (unnamed
                && matches!(
                    control.kind,
                    Kind::Group | Kind::Text | Kind::Image | Kind::Other | Kind::Window
                ))
            || (control.kind == Kind::Text && parent == Some(name));
        if left_out {
            around.push((item.depth, None, false));
            continue;
        }
        let offscreen = item.offscreen && !window_hidden;
        let room = match offscreen {
            true => &mut away,
            false => &mut in_view,
        };
        if *room == if offscreen { AWAY } else { SHOWN } {
            more += 1;
            around.push((item.depth, None, false));
            continue;
        }
        *room += 1;
        let depth = around
            .iter()
            .filter(|(_, name, out)| name.is_some() && (offscreen || !out))
            .count();
        let mut control = Control {
            depth,
            ..control.clone()
        };
        control.state.offscreen = offscreen;
        shown.push((i, control));
        around.push((item.depth, Some(name), offscreen));
    }
    (first(shown), more)
}

/// Whether controls of this kind hold others as a region of the window.
fn is_region(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Group | Kind::Toolbar | Kind::List | Kind::Table | Kind::Menu | Kind::Window
    )
}

/// `shown` with what the user is dealing with first: an open dialog, then
/// the region that holds the control with the keyboard. Each moves whole
/// and sits at depth 0 where it lands.
fn first(shown: Vec<(usize, Control)>) -> Vec<(usize, Control)> {
    let end = |i: usize| {
        let depth = shown[i].1.depth;
        (i + 1..shown.len())
            .find(|&j| shown[j].1.depth <= depth)
            .unwrap_or(shown.len())
    };
    let mut moved: Vec<(usize, usize)> = Vec::new();
    // A window inside the window is a dialog.
    if let Some(dialog) = (0..shown.len())
        .rev()
        .find(|&i| shown[i].1.kind == Kind::Window && end(i) > i + 1)
    {
        moved.push((dialog, end(dialog)));
    }
    if let Some(focus) = shown.iter().position(|(_, c)| c.state.focused) {
        let mut depth = shown[focus].1.depth;
        let region = (0..focus).rev().find(|&i| {
            let above = shown[i].1.depth < depth;
            if above {
                depth = shown[i].1.depth;
            }
            above && is_region(shown[i].1.kind)
        });
        if let Some(start) = region {
            let stop = end(start);
            let apart = moved.iter().all(|&(s, e)| stop <= s || e <= start);
            let everything = start == 0 && stop == shown.len();
            let already = start == 0 && moved.is_empty();
            if apart && !everything && !already {
                moved.push((start, stop));
            }
        }
    }
    if moved.is_empty() {
        return shown;
    }
    let mut taken = vec![false; shown.len()];
    let mut order = Vec::with_capacity(shown.len());
    for &(start, stop) in &moved {
        let top = shown[start].1.depth;
        for (i, taken) in taken.iter_mut().enumerate().take(stop).skip(start) {
            *taken = true;
            order.push((i, top));
        }
    }
    order.extend((0..shown.len()).filter(|&i| !taken[i]).map(|i| (i, 0)));
    order
        .into_iter()
        .map(|(i, top)| {
            let (found, control) = &shown[i];
            let depth = control.depth - top;
            (
                *found,
                Control {
                    depth,
                    ..control.clone()
                },
            )
        })
        .collect()
}

/// What Trice is about to do in an app.
#[derive(Debug, Clone, Copy)]
pub enum Operation<'a> {
    /// Click a control, or choose or toggle it.
    Click(&'a Control),
    /// Type text into a control.
    Type(&'a Control),
    /// Press keys while a control may have the keyboard.
    Press {
        /// The keys, such as "enter" or "ctrl+n".
        keys: &'a str,
        /// The control that has the keyboard, where Trice knows it.
        focused: Option<&'a Control>,
    },
}

/// How far an operation in an app may reach beyond the user, as Trice
/// judges it from the control's name and sort. Neither the model nor the
/// app has a say in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// It stays with the user.
    Own,
    /// It may send, share, publish or buy something.
    Others,
    /// It may delete or change something for good.
    ForGood,
    /// It presses something the app gives no name, so nobody can tell.
    Unknown,
}

impl Reach {
    /// The action class an operation of this reach has.
    pub fn class(self) -> ActionClass {
        match self {
            Self::Own => ActionClass::Reversible,
            Self::Others => ActionClass::Shared,
            Self::ForGood | Self::Unknown => ActionClass::Irreversible,
        }
    }
}

/// Words on a control that sends, shares, publishes or buys, in the
/// languages most people use: a control is judged by its name.
const TO_OTHERS: &[&str] = &[
    // English
    "send",
    "post",
    "publish",
    "share",
    "reply",
    "forward",
    "submit",
    "sign",
    "approve",
    "merge",
    "deploy",
    "order",
    "buy",
    "purchase",
    "pay",
    "checkout",
    "transfer",
    "donate",
    "subscribe",
    "invite",
    "accept",
    "agree",
    "confirm",
    "book",
    "upload",
    "tweet",
    "comment",
    // German
    "senden",
    "absenden",
    "abschicken",
    "verschicken",
    "versenden",
    "veröffentlichen",
    "posten",
    "teilen",
    "antworten",
    "weiterleiten",
    "einreichen",
    "unterschreiben",
    "unterzeichnen",
    "genehmigen",
    "bestellen",
    "kaufen",
    "bezahlen",
    "zahlen",
    "überweisen",
    "spenden",
    "abonnieren",
    "einladen",
    "akzeptieren",
    "zustimmen",
    "bestätigen",
    "buchen",
    "hochladen",
    "kommentieren",
    "zahlungspflichtig",
    // French
    "envoyer",
    "publier",
    "partager",
    "répondre",
    "transférer",
    "soumettre",
    "signer",
    "approuver",
    "commander",
    "acheter",
    "payer",
    "confirmer",
    "accepter",
    // Spanish, Italian, Portuguese
    "enviar",
    "publicar",
    "compartir",
    "responder",
    "reenviar",
    "firmar",
    "aprobar",
    "comprar",
    "pagar",
    "confirmar",
    "aceptar",
    "inviare",
    "pubblicare",
    "condividi",
    "rispondi",
    "acquista",
    "paga",
    "conferma",
    "compartilhar",
    "confirmar",
    // Dutch
    "verzenden",
    "versturen",
    "delen",
    "beantwoorden",
    "kopen",
    "betalen",
    "bevestigen",
];

/// Words on a control that deletes or changes something for good.
const FOR_GOOD: &[&str] = &[
    "delete",
    "remove",
    "erase",
    "empty",
    "discard",
    "uninstall",
    "format",
    "reset",
    "wipe",
    "destroy",
    "purge",
    "löschen",
    "entfernen",
    "leeren",
    "verwerfen",
    "deinstallieren",
    "formatieren",
    "zurücksetzen",
    "vernichten",
    "supprimer",
    "effacer",
    "vider",
    "eliminar",
    "borrar",
    "vaciar",
    "elimina",
    "cancella",
    "excluir",
    "apagar",
    "verwijderen",
    "wissen",
];

/// Words that name a field whose Enter only searches or goes to an address.
/// German joins its words, so the bars are named whole: Chrome's is the
/// "Adress- und Suchleiste".
const SEARCHES: &[&str] = &[
    "search",
    "find",
    "filter",
    "address",
    "url",
    "searchbox",
    "omnibox",
    "suche",
    "suchen",
    "durchsuchen",
    "finden",
    "adresse",
    "adress",
    "adressleiste",
    "adresszeile",
    "adressfeld",
    "suchleiste",
    "suchfeld",
    "suchbegriff",
    "recherche",
    "rechercher",
    "buscar",
    "búsqueda",
    "cerca",
    "pesquisar",
    "zoeken",
];

/// What a file dialog calls the field of the file's name, whose Enter
/// saves or opens the file: "File name:" on English Windows, "Dateiname:"
/// on German.
const FILE_NAMES: &[&str] = &[
    "file name",
    "filename",
    "save as",
    "dateiname",
    "speichern unter",
    "nom du fichier",
    "nom de fichier",
    "nombre de archivo",
    "nombre del archivo",
    "nome file",
    "nome do arquivo",
    "bestandsnaam",
];

/// Whether one of two names holds every word of the other, a sentence of
/// at least three words: never a short label such as "Name", which another
/// field's "Last name" holds too.
fn reworded(was: &str, now: &str) -> bool {
    let words = |name: &str| -> Vec<String> {
        name.split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (was, now) = (words(was), words(now));
    let within = |few: &[String], many: &[String]| {
        few.len() >= 3 && few.iter().all(|word| many.contains(word))
    };
    within(&was, &now) || within(&now, &was)
}

/// How far `operation` may reach beyond the user.
pub fn reach(operation: Operation<'_>) -> Reach {
    match operation {
        Operation::Click(control) => pressing(control),
        // Typed text stays in the field until something sends it.
        Operation::Type(_) => Reach::Own,
        Operation::Press { keys, focused } => {
            let keys: Vec<String> = keys
                .split('+')
                .map(|key| key.trim().to_lowercase())
                .collect();
            let has = |names: &[&str]| keys.iter().any(|key| names.contains(&key.as_str()));
            let typing = focused.is_some_and(|c| c.state.editable);
            if has(&["enter", "return"]) {
                match focused {
                    Some(field) if field.state.editable => {
                        if says(field, SEARCHES)
                            || field.kind == Kind::Choice
                            || field.names_a_file()
                        {
                            Reach::Own
                        } else {
                            Reach::Others
                        }
                    }
                    // Enter presses the control that has the keyboard.
                    Some(control) => pressing(control),
                    None => Reach::Unknown,
                }
            } else if has(&["delete", "del", "backspace"]) && !typing {
                Reach::ForGood
            } else {
                Reach::Own
            }
        }
    }
}

/// How far pressing `control` may reach.
fn pressing(control: &Control) -> Reach {
    if says(control, FOR_GOOD) {
        Reach::ForGood
    } else if says(control, TO_OTHERS) {
        Reach::Others
    } else if control.name.trim().is_empty() && control.kind.presses() {
        Reach::Unknown
    } else {
        Reach::Own
    }
}

/// Whether the name or the app's word for the sort of `control` holds one
/// of `words` as a word of its own.
fn says(control: &Control, words: &[&str]) -> bool {
    [&control.name, &control.role].iter().any(|text| {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| words.contains(&word))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect;

    fn control(kind: Kind, name: &str) -> Control {
        Control {
            depth: 0,
            kind,
            role: String::new(),
            name: name.into(),
            value: None,
            state: State {
                enabled: true,
                ..State::default()
            },
        }
    }

    fn field(name: &str) -> Control {
        let mut field = control(Kind::Field, name);
        field.state.editable = true;
        field.state.focused = true;
        field
    }

    #[test]
    fn a_field_named_for_what_it_holds_is_still_itself_when_that_changes() {
        let holding = |name: &str, value: &str| {
            let mut field = field(name);
            field.value = Some(value.into());
            field
        };
        let name_box = holding("A1", "A1");
        assert!(name_box.still_is(&holding("O1090", "O1090")));
        assert!(name_box.still_is(&holding("A1", "A1")));
        // A field with a label of its own is told by that label.
        let to = holding("To", "anna@example.com");
        assert!(!to.still_is(&holding("Subject", "anna@example.com")));
        assert!(to.still_is(&holding("To", "bo@example.com")));
        // A field named by a sentence keeps its words when its placeholder
        // fills in; a short label is not reworded into another field's.
        let address = field("Search or enter address");
        assert!(address.still_is(&field("Search with Google or enter address")));
        assert!(field("Search with Google or enter address").still_is(&address));
        assert!(!address.still_is(&field("Search or enter a name")));
        assert!(!field("Name").still_is(&field("Last name")));
        let mut shown = control(Kind::Field, "Search or enter address");
        shown.state.editable = false;
        assert!(!shown.still_is(&field("Search with Google or enter address")));
        // A button is never renamed into itself.
        assert!(!control(Kind::Button, "Send").still_is(&control(Kind::Button, "Sending…")));
        assert!(
            !control(Kind::Button, "Send the mail now")
                .still_is(&control(Kind::Button, "Send the mail now or later"))
        );
        assert!(!name_box.still_is(&control(Kind::Button, "O1090")));
    }

    fn found(depth: usize, control: Control) -> Found {
        Found {
            depth,
            offscreen: false,
            folded: false,
            control,
        }
    }

    #[test]
    fn a_sheet_and_its_cells_are_a_grid_and_a_field_in_it_is_not() {
        let at = |depth: usize, kind: Kind, name: &str| Control {
            depth,
            ..control(kind, name)
        };
        let look = Look {
            app: "Soffice".into(),
            title: "Budget.xlsx".into(),
            controls: vec![
                at(0, Kind::Group, "Sheet area"),
                at(1, Kind::Table, "Sheet Sheet1"),
                at(2, Kind::Other, "Cell A1"),
                at(2, Kind::Row, "Row 2"),
                at(3, Kind::Cell, "Cell A2"),
                at(3, Kind::Field, "Note"),
                at(1, Kind::Button, "OK"),
                at(1, Kind::Other, "Cell outside"),
            ],
            more: 0,
        };
        assert_eq!(look.grid(2), Some(Grid::Table));
        assert_eq!(look.grid(3), Some(Grid::Cell));
        assert_eq!(
            look.grid(5),
            Some(Grid::Cell),
            "a cell in a row of the table"
        );
        assert_eq!(look.grid(6), None, "a field in a table stays a field");
        assert_eq!(look.grid(7), None);
        assert_eq!(look.grid(8), None, "only inside a table");
        assert_eq!(look.grid(1), None);
        assert_eq!(look.grid(99), None);
    }

    #[test]
    fn a_look_names_each_control_on_its_own_numbered_line() {
        let mut search = field("What do you want to play?");
        search.value = Some("lofi".into());
        let mut liked = control(Kind::Item, "Liked Songs");
        liked.depth = 1;
        liked.state.selected = true;
        let mut password = field("Password");
        password.state.secret = true;
        password.state.focused = false;
        password.value = Some("hunter2".into());
        let mut off = control(Kind::Button, "Shuffle");
        off.state.checked = Some(false);
        off.state.enabled = false;
        let look = Look {
            app: "Spotify".into(),
            title: "Spotify Premium".into(),
            controls: vec![
                control(Kind::Button, "Home"),
                search,
                control(Kind::List, "Your Library"),
                liked,
                password,
                off,
            ],
            more: 3,
        };
        assert_eq!(
            look.text(),
            "Spotify, window “Spotify Premium”\n\
             [1] button “Home”\n\
             [2] field “What do you want to play?” = “lofi” (focused)\n\
             [3] list “Your Library”\n  \
             [4] item “Liked Songs” (selected)\n\
             [5] field “Password” (password)\n\
             [6] button “Shuffle” (off, disabled)\n\
             … and 3 more controls, left out to keep this short. \
             Search for one with find."
        );
        assert_eq!(
            look.control(4).map(|c| c.name.as_str()),
            Some("Liked Songs")
        );
        assert_eq!(look.control(0), None);
        assert_eq!(look.control(7), None);
        assert_eq!(
            look.focused().map(|c| c.name.as_str()),
            Some("What do you want to play?")
        );
    }

    #[test]
    fn a_long_name_is_cut_and_an_empty_window_says_so() {
        let long = "word ".repeat(40);
        let look = Look {
            app: "Paint".into(),
            title: String::new(),
            controls: vec![control(Kind::Button, &long)],
            more: 0,
        };
        let text = look.text();
        assert!(text.starts_with("Paint\n[1] button “word word"));
        assert!(text.ends_with("…”"));
        let empty = Look {
            controls: Vec::new(),
            ..look
        };
        assert_eq!(
            empty.text(),
            "Paint\nPaint shows no controls Trice can read."
        );
    }

    #[test]
    fn a_look_leaves_out_what_tells_the_model_nothing() {
        let mut out_of_view = found(1, control(Kind::Item, "Song 99"));
        out_of_view.offscreen = true;
        let window = found(0, control(Kind::Window, "Spotify"));
        let all = [
            window.clone(),
            found(1, control(Kind::Group, "")),
            found(2, control(Kind::Button, "Play")),
            found(3, control(Kind::Text, "Play")),
            found(2, control(Kind::List, "Queue")),
            found(3, control(Kind::Group, "")),
            found(4, control(Kind::Item, "Song 1")),
            found(5, control(Kind::Text, "Song 1")),
            found(5, control(Kind::Text, "Artist")),
            found(4, control(Kind::Image, "")),
            out_of_view,
            found(1, control(Kind::Button, "")),
        ];
        let (shown, more) = shown(&all);
        let lines: Vec<(usize, usize, &str, bool)> = shown
            .iter()
            .map(|(i, c)| (*i, c.depth, c.name.as_str(), c.state.offscreen))
            .collect();
        assert_eq!(
            lines,
            [
                (2, 0, "Play", false),
                (4, 0, "Queue", false),
                (6, 1, "Song 1", false),
                (8, 2, "Artist", false),
                // Kept for find, out of view.
                (10, 0, "Song 99", true),
                (11, 0, "", false),
            ]
        );
        assert_eq!(more, 0);

        // A window out of view, such as a minimised one, still shows.
        let mut hidden = all.clone();
        for item in &mut hidden {
            item.offscreen = true;
        }
        assert_eq!(super::shown(&hidden).0.len(), 6);
    }

    #[test]
    fn what_is_scrolled_out_of_view_is_found_but_not_shown() {
        let away = |depth: usize, control: Control| Found {
            offscreen: true,
            ..found(depth, control)
        };
        let mut closed_menu = found(2, control(Kind::MenuItem, "Quit"));
        closed_menu.folded = true;
        let all = [
            found(0, control(Kind::Window, "Hamburg – Wikipedia")),
            found(1, control(Kind::Document, "Hamburg – Wikipedia")),
            found(
                2,
                control(Kind::Text, "Hamburg ist mit rund 1,87 Millionen"),
            ),
            away(2, control(Kind::Table, "Basisdaten")),
            away(3, control(Kind::Text, "Einwohner:")),
            away(3, control(Kind::Text, "1.862.565 (31. Dez. 2024)")),
            found(2, control(Kind::Link, "Einwohnern")),
            found(1, control(Kind::Menu, "Chrome")),
            closed_menu,
        ];
        let (controls, more) = shown(&all);
        let look = Look {
            app: "Chrome".into(),
            title: "Hamburg – Wikipedia".into(),
            controls: controls.into_iter().map(|(_, c)| c).collect(),
            more,
        };
        // The look shows what is in view as before, numbered among all.
        assert_eq!(
            look.text(),
            "Chrome, window “Hamburg – Wikipedia”\n\
             [1] document “Hamburg – Wikipedia”\n  \
             [2] text “Hamburg ist mit rund 1,87 Millionen”\n  \
             [6] link “Einwohnern”\n\
             [7] menu “Chrome”\n\
             … and 3 more controls, left out to keep this short. Search for one with find."
        );
        // Find reaches what is out of view, and says so, with what holds it.
        assert_eq!(
            look.find("1.862.565"),
            "Chrome, window “Hamburg – Wikipedia”\n\
             [5] text “1.862.565 (31. Dez. 2024)” (out of view) — in table “Basisdaten”"
        );
        // A closed menu's items are neither shown nor found.
        assert!(
            look.find("Quit")
                .starts_with("Chrome, window “Hamburg – Wikipedia”\nNo control")
        );
        // Being out of view does not make a page show or not.
        assert!(look.shows_page());
    }

    #[test]
    fn what_is_out_of_view_never_crowds_out_what_is_in_view() {
        let mut all = vec![found(0, control(Kind::Window, "Log"))];
        all.extend((0..AWAY + 5).map(|i| Found {
            offscreen: true,
            ..found(1, control(Kind::Item, &format!("earlier {i}")))
        }));
        all.extend((0..5).map(|i| found(1, control(Kind::Item, &format!("now {i}")))));
        let (shown, more) = shown(&all);
        let in_view = shown.iter().filter(|(_, c)| !c.state.offscreen).count();
        assert_eq!((in_view, shown.len() - in_view, more), (5, AWAY, 5));
    }

    #[test]
    fn past_the_most_a_look_shows_the_rest_are_counted() {
        let mut all = vec![found(0, control(Kind::Window, "Log"))];
        all.extend((0..SHOWN + 5).map(|i| found(1, control(Kind::Item, &format!("line {i}")))));
        let (shown, more) = shown(&all);
        assert_eq!((shown.len(), more), (SHOWN, 5));
    }

    #[test]
    fn a_control_is_judged_by_its_name_in_the_users_language() {
        let click = |kind, name| reach(Operation::Click(&control(kind, name)));
        assert_eq!(click(Kind::Button, "Play"), Reach::Own);
        assert_eq!(click(Kind::Item, "Liked Songs"), Reach::Own);
        assert_eq!(click(Kind::Button, "Send"), Reach::Others);
        assert_eq!(click(Kind::Button, "Nachricht senden"), Reach::Others);
        assert_eq!(click(Kind::Button, "Jetzt kaufen"), Reach::Others);
        assert_eq!(click(Kind::MenuItem, "Delete forever"), Reach::ForGood);
        assert_eq!(click(Kind::Button, "Endgültig löschen"), Reach::ForGood);
        assert_eq!(click(Kind::Button, "Supprimer"), Reach::ForGood);
        assert_eq!(click(Kind::Button, ""), Reach::Unknown);
        assert_eq!(click(Kind::Item, ""), Reach::Own);
        // A word inside another word is not that word.
        assert_eq!(click(Kind::Button, "Sendungsverfolgung"), Reach::Own);
        assert_eq!(click(Kind::Button, "Sender list"), Reach::Own);
        // The app's own word for the sort counts too.
        let mut shared = control(Kind::Other, "Notes");
        shared.role = "share button".into();
        assert_eq!(reach(Operation::Click(&shared)), Reach::Others);
        // Typing alone sends nothing.
        assert_eq!(reach(Operation::Type(&field("Message"))), Reach::Own);
        assert_eq!(Reach::Unknown.class(), ActionClass::Irreversible);
        assert_eq!(Reach::Others.class(), ActionClass::Shared);
    }

    #[test]
    fn enter_in_a_field_may_send_what_it_holds_unless_it_searches() {
        let press = |keys, focused: Option<&Control>| reach(Operation::Press { keys, focused });
        assert_eq!(press("enter", Some(&field("Message"))), Reach::Others);
        assert_eq!(
            press("ctrl+Enter", Some(&field("Nachricht schreiben"))),
            Reach::Others
        );
        assert_eq!(press("enter", Some(&field("Search"))), Reach::Own);
        assert_eq!(
            press("Return", Some(&field("Address and search bar"))),
            Reach::Own
        );
        assert_eq!(press("enter", Some(&field("Suchen"))), Reach::Own);
        assert_eq!(
            press("enter", Some(&field("Adress- und Suchleiste"))),
            Reach::Own
        );
        assert_eq!(press("enter", Some(&field("Suchfeld"))), Reach::Own);
        // A recipient is no address bar.
        assert_eq!(press("enter", Some(&field("Adressat"))), Reach::Others);
        // In a file dialog, Enter saves or opens the file.
        for name in ["File name:", "Dateiname:", "Nom du fichier :", "Save As"] {
            assert_eq!(press("enter", Some(&field(name))), Reach::Own, "{name}");
        }
        assert_eq!(press("enter", Some(&field("Name"))), Reach::Others);
        let mut choice = field("Font");
        choice.kind = Kind::Choice;
        assert_eq!(press("enter", Some(&choice)), Reach::Own);
        // Enter on a button presses it.
        assert_eq!(
            press("enter", Some(&control(Kind::Button, "Send"))),
            Reach::Others
        );
        assert_eq!(
            press("enter", Some(&control(Kind::Button, "Cancel"))),
            Reach::Own
        );
        assert_eq!(press("enter", None), Reach::Unknown);
        // Delete outside a field deletes what is chosen.
        assert_eq!(press("shift+delete", None), Reach::ForGood);
        assert_eq!(
            press("cmd+backspace", Some(&control(Kind::Item, "report.pdf"))),
            Reach::ForGood
        );
        assert_eq!(press("backspace", Some(&field("Message"))), Reach::Own);
        assert_eq!(press("ctrl+n", None), Reach::Own);
        assert_eq!(press("tab", Some(&field("Message"))), Reach::Own);
    }
    #[test]
    fn a_page_shows_when_its_document_holds_controls_or_takes_text() {
        let bar = plain(0, Kind::Field, "Adress- und Suchleiste");
        let tab = plain(0, Kind::Tab, "Rust (Programmiersprache) – Wikipedia");
        // A covered browser keeps its frame and tabs but no page at all.
        assert!(!look_of(vec![bar.clone(), tab.clone()]).shows_page());
        let page = plain(1, Kind::Document, "Zoo Berlin - Google Suche");
        assert!(!look_of(vec![bar.clone(), page.clone()]).shows_page());
        let link = plain(2, Kind::Link, "Öffnungszeiten");
        assert!(look_of(vec![bar.clone(), page.clone(), link]).shows_page());
        // What sits beside the page, not in it, leaves it empty.
        let beside = plain(1, Kind::Button, "Erweiterungen");
        assert!(!look_of(vec![bar.clone(), page.clone(), beside]).shows_page());
        // An empty document that takes text is a new note, and shows.
        let mut note = page.clone();
        note.state.editable = true;
        assert!(look_of(vec![bar.clone(), note]).shows_page());
        // A look cut short holds more than it shows.
        let mut cut = look_of(vec![bar, page]);
        cut.more = 40;
        assert!(cut.shows_page());
    }

    fn plain(depth: usize, kind: Kind, name: &str) -> Control {
        Control {
            depth,
            ..control(kind, name)
        }
    }

    fn look_of(controls: Vec<Control>) -> Look {
        Look {
            app: "Spotify".into(),
            title: "Home".into(),
            controls,
            more: 0,
        }
    }

    fn names(look: &Look) -> Vec<(usize, &str)> {
        look.controls
            .iter()
            .map(|c| (c.depth, c.name.as_str()))
            .collect()
    }

    #[test]
    fn an_open_dialog_and_the_focused_region_come_first_with_their_contents() {
        let mut search = control(Kind::Field, "Search");
        search.state.focused = true;
        let all = [
            found(0, control(Kind::Window, "Spotify")),
            found(1, control(Kind::Button, "Home")),
            found(1, control(Kind::Toolbar, "Top bar")),
            found(2, search),
            found(2, control(Kind::Button, "Clear")),
            found(1, control(Kind::Button, "Queue")),
            found(1, control(Kind::Window, "Update available")),
            found(2, control(Kind::Button, "Later")),
            found(2, control(Kind::Button, "Restart now")),
        ];
        let (shown, _) = shown(&all);
        let look = look_of(shown.into_iter().map(|(_, c)| c).collect());
        assert_eq!(
            names(&look),
            [
                (0, "Update available"),
                (1, "Later"),
                (1, "Restart now"),
                (0, "Top bar"),
                (1, "Search"),
                (1, "Clear"),
                (0, "Home"),
                (0, "Queue"),
            ]
        );
    }

    #[test]
    fn a_window_without_dialog_or_region_keeps_its_reading_order() {
        let mut search = control(Kind::Field, "Search");
        search.state.focused = true;
        let all = [
            found(0, control(Kind::Window, "Spotify")),
            found(1, control(Kind::Button, "Home")),
            found(1, search),
        ];
        let (shown, _) = shown(&all);
        let order: Vec<usize> = shown.iter().map(|(i, _)| *i).collect();
        assert_eq!(order, [1, 2]);
    }

    #[test]
    fn a_look_stops_at_its_budget_and_counts_what_it_left_out() {
        let look = look_of(
            (0..1_000)
                .map(|i| {
                    plain(
                        0,
                        Kind::Item,
                        &format!("Song number {i} with a longer title"),
                    )
                })
                .collect(),
        );
        let text = look.text();
        assert!(text.chars().count() <= BUDGET * 4 + 200, "{}", text.len());
        let last = text.lines().last().unwrap();
        let left: usize = last
            .trim_start_matches("… and ")
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let shown = text.lines().count() - 2;
        assert_eq!(shown + left, 1_000);
        assert!(last.ends_with("Search for one with find."));
        // What was left out still has its number.
        assert!(look.control(1_000).is_some());
    }

    #[test]
    fn find_lists_matches_with_their_numbers_and_the_container_they_sit_in() {
        let mut playlist = plain(1, Kind::Item, "Café Playlist");
        playlist.value = Some("12 songs".into());
        let look = look_of(vec![
            plain(0, Kind::Button, "Home"),
            plain(0, Kind::List, "Your Library"),
            plain(1, Kind::Group, ""),
            playlist,
            plain(1, Kind::Item, "Liked Songs"),
            plain(0, Kind::Field, "Search"),
        ]);
        assert_eq!(
            look.find("CAFE playlist"),
            "Spotify, window “Home”\n\
             [4] item “Café Playlist” = “12 songs” — in list “Your Library”"
        );
        // Value and sort count; every word has to match.
        assert!(look.find("12 songs").contains("[4]"));
        assert!(look.find("field").contains("[6] field “Search”"));
        assert!(!look.find("liked playlist").contains("[5]"));
        assert_eq!(
            look.find("podcast"),
            "Spotify, window “Home”\nNo control among 6 matches “podcast”."
        );
        assert!(look.find("  ").contains("No control"));
    }

    #[test]
    fn a_search_that_finds_nothing_names_the_closest_controls() {
        let look = look_of(vec![
            plain(0, Kind::Button, "Home"),
            plain(0, Kind::Link, "Jaimy (direct message)"),
            plain(0, Kind::Link, "Alexander"),
            plain(0, Kind::Field, ""),
        ]);
        assert_eq!(
            look.find("Jamie"),
            "Spotify, window “Home”\nNo control among 4 matches “Jamie”. \
             Closest: link “Jaimy (direct message)”."
        );
        // Nothing is near: no lead is made up. An unnamed control is never one.
        assert_eq!(
            look.find("podcast"),
            "Spotify, window “Home”\nNo control among 4 matches “podcast”."
        );
        // Up to three, the nearest first, then the earlier.
        let many = look_of(vec![
            plain(0, Kind::Link, "Jaimy"),
            plain(0, Kind::Link, "Jamey"),
            plain(0, Kind::Link, "Jamiee"),
            plain(0, Kind::Link, "Jaime"),
            plain(0, Kind::Link, "Jamiy"),
        ]);
        let said = many.find("Jamiez");
        assert!(
            said.ends_with("Closest: link “Jamiee”, link “Jamey”, link “Jaime”."),
            "{said}"
        );
    }

    #[test]
    fn slips_count_typing_errors_and_leave_other_words_alone() {
        assert_eq!(slips("jamie", "jaimy"), Some(2));
        assert_eq!(slips("jamie", "jamie"), Some(0));
        assert_eq!(slips("jamie", "jamis"), Some(1));
        assert_eq!(slips("cat", "dog"), None);
        assert_eq!(slips("jamie", "jam"), Some(2));
        assert_eq!(slips("jamie", "alexander"), None);
    }

    #[test]
    fn find_caps_what_it_lists() {
        let look = look_of(
            (0..100)
                .map(|i| plain(0, Kind::Item, &format!("Song {i}")))
                .collect(),
        );
        let text = look.find("song");
        assert_eq!(text.lines().count(), 1 + FOUND + 1);
        assert!(text.ends_with("… and 60 more matches; search for more words to narrow them."));
    }

    #[test]
    fn an_effect_names_what_appeared_went_away_and_changed() {
        let mut field = plain(0, Kind::Field, "Search");
        let mut rest: Vec<Control> = (0..10)
            .map(|i| plain(0, Kind::Button, &format!("Shelf {i}")))
            .collect();
        let mut first = vec![
            plain(0, Kind::Button, "Home"),
            field.clone(),
            plain(0, Kind::Button, "Play"),
            plain(0, Kind::Item, "Old song"),
        ];
        first.append(&mut rest.clone());
        let before = look_of(first);
        field.value = Some("lofi".into());
        let mut next = vec![
            plain(0, Kind::Button, "Home"),
            field,
            plain(0, Kind::Button, "Play"),
            plain(0, Kind::Item, "Song 1"),
        ];
        next.append(&mut rest);
        let mut after = look_of(next);
        after.title = "Search".into();
        assert_eq!(
            effect(&before, &after),
            "What changed in the window:\n\
             The title is now “Search”, was “Home”.\n\
             Appeared:\n\
             [4] item “Song 1”\n\
             Gone:\n\
             item “Old song”\n\
             Changed:\n\
             [2] field “Search” = “lofi” — was plain\n\
             All other numbers are as before."
        );
    }

    #[test]
    fn an_effect_says_when_numbers_moved_and_when_nothing_changed() {
        let before = look_of(vec![
            plain(0, Kind::Button, "Home"),
            plain(0, Kind::Button, "Play"),
            plain(0, Kind::Button, "Next"),
            plain(0, Kind::Button, "Previous"),
            plain(0, Kind::Button, "Volume"),
            plain(0, Kind::Button, "Queue"),
        ]);
        assert_eq!(effect(&before, &before), "Nothing in the window changed.");
        let mut after = before.clone();
        after.controls.insert(1, plain(0, Kind::Button, "Banner"));
        let told = effect(&before, &after);
        assert!(told.contains("[2] button “Banner”"), "{told}");
        assert!(told.contains("may have new numbers"), "{told}");
        // A toggle that flipped is a change of state.
        let mut flipped = before.clone();
        flipped.controls[1].state.checked = Some(true);
        let mut off = before.clone();
        off.controls[1].state.checked = Some(false);
        assert!(effect(&off, &flipped).contains("[2] button “Play” (on) — was (off)"));
    }

    #[test]
    fn an_effect_longer_than_the_new_look_is_the_new_look() {
        let before = look_of(
            (0..8)
                .map(|i| plain(0, Kind::Item, &format!("Old {i}")))
                .collect(),
        );
        let after = look_of(
            (0..8)
                .map(|i| plain(0, Kind::Item, &format!("New {i}")))
                .collect(),
        );
        let told = effect(&before, &after);
        assert!(told.starts_with("The window changed a lot. It now reads:\nSpotify"));
        assert!(told.contains("[8] item “New 7”"));
        // Another app in front is a new window altogether.
        let other = Look {
            app: "Settings".into(),
            ..after.clone()
        };
        assert!(effect(&before, &other).starts_with("The window changed a lot."));
    }
}
