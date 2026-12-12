//! What Trice reads of an app's window, and how far operating it reaches
//! (ADR 0017).

use crate::ActionClass;

/// The most controls a look shows; past this the rest are counted.
const SHOWN: usize = 600;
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
    fn word(self) -> &'static str {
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
    /// How many controls were left out past the most a look shows.
    pub more: usize,
}

impl Look {
    /// The look as the model reads it: a heading, then one control a line,
    /// indented by depth and numbered.
    pub fn text(&self) -> String {
        let mut text = match self.title.trim() {
            "" => self.app.clone(),
            title => format!("{}, window “{}”", self.app, cut(title, NAME)),
        };
        if self.controls.is_empty() {
            text.push_str(&format!("\n{} shows no controls Trice can read.", self.app));
        }
        for (i, control) in self.controls.iter().enumerate() {
            text.push('\n');
            text.push_str(&"  ".repeat(control.depth));
            text.push_str(&format!("[{}] {}", i + 1, control.line()));
        }
        if self.more > 0 {
            text.push_str(&format!("\n… and {} more controls.", self.more));
        }
        text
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
}

impl Control {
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

    /// The control on one line, without its number: kind, name, value and
    /// what is notable about its state.
    fn line(&self) -> String {
        let kind = match (self.kind, self.role.trim()) {
            (Kind::Other, role) if !role.is_empty() => cut(role, 30),
            (kind, _) => kind.word().to_owned(),
        };
        let mut line = kind;
        if !self.name.trim().is_empty() {
            line.push_str(&format!(" “{}”", cut(self.name.trim(), NAME)));
        }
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
        if !notes.is_empty() {
            line.push_str(&format!(" ({})", notes.join(", ")));
        }
        line
    }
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
    /// Whether it is scrolled or tucked out of view.
    pub offscreen: bool,
    /// The control, its own depth not yet set.
    pub control: Control,
}

/// The controls a look shows of `found`, a window's controls in reading
/// order with the window itself first, each with the index in `found` it
/// came from, and how many were left out past the most a look shows.
///
/// A control out of view is left out while its window is in view, as are
/// unnamed groups, text and images, and text that only repeats the name
/// of the control it sits in. What sits inside a control left out moves
/// up to the shown control around it.
pub fn shown(found: &[Found]) -> (Vec<(usize, Control)>, usize) {
    let Some(window) = found.first() else {
        return (Vec::new(), 0);
    };
    let window_hidden = window.offscreen;
    // Ancestors so far: depth in the window, and the name where shown.
    let mut around: Vec<(usize, Option<&str>)> = Vec::new();
    let mut shown = Vec::new();
    let mut more = 0;
    for (i, item) in found.iter().enumerate().skip(1) {
        while around.last().is_some_and(|(depth, _)| *depth >= item.depth) {
            around.pop();
        }
        let control = &item.control;
        let name = control.name.trim();
        let parent = around.iter().rev().find_map(|(_, name)| *name);
        let unnamed = name.is_empty();
        let left_out = (item.offscreen && !window_hidden)
            || (unnamed
                && matches!(
                    control.kind,
                    Kind::Group | Kind::Text | Kind::Image | Kind::Other | Kind::Window
                ))
            || (control.kind == Kind::Text && parent == Some(name));
        if left_out {
            around.push((item.depth, None));
            continue;
        }
        if shown.len() == SHOWN {
            more += 1;
            around.push((item.depth, None));
            continue;
        }
        let depth = around.iter().filter(|(_, name)| name.is_some()).count();
        shown.push((
            i,
            Control {
                depth,
                ..control.clone()
            },
        ));
        around.push((item.depth, Some(name)));
    }
    (shown, more)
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
const SEARCHES: &[&str] = &[
    "search",
    "find",
    "filter",
    "address",
    "url",
    "suche",
    "suchen",
    "durchsuchen",
    "finden",
    "adresse",
    "recherche",
    "rechercher",
    "buscar",
    "búsqueda",
    "cerca",
    "pesquisar",
    "zoeken",
];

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
                        if says(field, SEARCHES) || field.kind == Kind::Choice {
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

    fn found(depth: usize, control: Control) -> Found {
        Found {
            depth,
            offscreen: false,
            control,
        }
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
             … and 3 more controls."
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
        let lines: Vec<(usize, usize, &str)> = shown
            .iter()
            .map(|(i, c)| (*i, c.depth, c.name.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (2, 0, "Play"),
                (4, 0, "Queue"),
                (6, 1, "Song 1"),
                (8, 2, "Artist"),
                (11, 0, ""),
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
}
