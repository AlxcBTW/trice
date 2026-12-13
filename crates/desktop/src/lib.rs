//! What Trice needs from the desktop it runs on.
//!
//! [`Focus`] is the app the user is working in, read once when a gesture
//! starts, so its result can go back there. [`Field`] is the text field
//! inserted text went into, read back at a later press to learn what the
//! user did with it. The surface functions let the
//! Island appear and disappear without ever taking the keyboard from that
//! app, and take it only when the user asks to type into the Island.

use std::thread;
use std::time::{Duration, Instant};

use raw_window_handle::HasWindowHandle;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(not(any(windows, target_os = "macos")))]
mod other;
#[cfg(not(any(windows, target_os = "macos")))]
use other as platform;

#[cfg(any(windows, target_os = "macos"))]
mod drag;
mod picture;
mod shell;
mod watch;
mod window;
pub use picture::Shot;
pub use shell::{Printed, SHELL, run_command};
pub use watch::Recorder;
pub use window::{Input, MOVED, Operated, Typed, Window, open_windows};

/// The app that had the keyboard at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Focus {
    app: String,
    title: String,
    build: String,
    target: platform::Target,
}

impl Focus {
    /// The app that has the keyboard now, if any.
    pub fn current() -> Option<Self> {
        platform::focus()
    }

    /// The app's name, such as "Firefox".
    pub fn app(&self) -> &str {
        &self.app
    }

    /// Where the app runs from, which changes when it is updated or moved;
    /// empty where the platform does not say. It tells whether the app is
    /// the one a learned path was learned in.
    pub fn build(&self) -> &str {
        &self.build
    }

    /// The title of its focused window; empty where the platform does not
    /// share it without extra permission.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Gives the keyboard back to this app. Returns false when the app is
    /// gone or the system refused.
    pub fn restore(&self) -> bool {
        platform::restore(&self.target)
    }
}

/// The most of a field's text Trice reads, in characters.
const FIELD_TEXT_LIMIT: usize = 200_000;

/// The most of a selection Trice takes along with a request, in characters.
const SELECTION_LIMIT: usize = 50_000;

/// What the user had selected in the app that had the keyboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selected {
    /// The selected text.
    Text(String),
    /// More than 50 000 characters: too much to take along.
    TooLong,
}

/// What is selected in the app that has the keyboard now; `None` when
/// nothing is, when the app does not say, or in a password field. Asks the
/// app, so keep it off threads that must stay responsive.
pub fn selected() -> Option<Selected> {
    selection(platform::selected_text(SELECTION_LIMIT + 1)?)
}

fn selection(text: String) -> Option<Selected> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some(match text.chars().nth(SELECTION_LIMIT) {
        Some(_) => Selected::TooLong,
        None => Selected::Text(text.to_owned()),
    })
}

/// A text field in another app, such as the one inserted text went into.
///
/// A field belongs to the thread that found it: Windows ties it there.
/// Reading one asks the app, which takes a moment and can stall on an app
/// that hangs, so keep it off threads that must stay responsive.
pub struct Field {
    target: platform::Field,
    _thread_bound: std::marker::PhantomData<*const ()>,
}

impl Field {
    /// The field that has the keyboard now; `None` when that is no text
    /// field, is a password field, or the app does not say.
    pub fn focused() -> Option<Self> {
        platform::focused_field().map(|target| Self {
            target,
            _thread_bound: std::marker::PhantomData,
        })
    }

    /// The field's text as it reads now; `None` when the field is gone or
    /// holds more than 200 000 characters, since part of a text could tell
    /// a wrong story about the whole.
    pub fn text(&self) -> Option<String> {
        self.target
            .text()
            .filter(|text| text.chars().nth(FIELD_TEXT_LIMIT).is_none())
    }
}

impl PartialEq for Field {
    /// Whether both are the same field.
    fn eq(&self, other: &Self) -> bool {
        self.target.same(&other.target)
    }
}

/// Whether this process may type into other apps. macOS asks the user to
/// allow that under Accessibility; elsewhere it is always allowed. With
/// `ask`, macOS shows its prompt, which also lists Trice in the settings.
pub fn may_type(ask: bool) -> bool {
    platform::may_type(ask)
}

/// Makes sure the process has a terminal to talk in, and opens one when
/// it was started without, as by a double click. Returns whether that
/// terminal closes when this process ends, so the last words need a pause.
pub fn open_terminal() -> bool {
    platform::open_terminal()
}

/// How many columns the terminal on standard error has, or `None` when
/// standard error is not a terminal or the platform cannot say.
pub fn terminal_columns() -> Option<usize> {
    platform::terminal_columns()
}

/// Turns `window` into a surface that floats above every app, stays out of
/// the task switcher, lets clicks pass through and starts hidden. Call once,
/// right after creating it, and change it afterwards only through the
/// functions here: some windowing libraries re-show, and so activate, a
/// window whenever they change its style.
pub fn prepare_surface(window: &impl HasWindowHandle) {
    platform::prepare(window);
}

/// Shows or hides the surface without activating it, so the keyboard stays
/// where the user is typing.
pub fn set_surface_shown(window: &impl HasWindowHandle, shown: bool) {
    platform::set_shown(window, shown);
}

/// Lets the surface take clicks and the keyboard (`true`), or makes it
/// click-through and unable to take focus again (`false`).
pub fn set_surface_interactive(window: &impl HasWindowHandle, interactive: bool) {
    platform::set_interactive(window, interactive);
}

/// Gives the keyboard to the surface, after the user asked to type into it.
/// Returns false when the system refused.
pub fn focus_surface(window: &impl HasWindowHandle) -> bool {
    platform::take_focus(window)
}

/// Whether the surface has the keyboard.
pub fn surface_focused(window: &impl HasWindowHandle) -> bool {
    platform::has_focus(window)
}

/// The apps that hold `path` open so that it cannot be replaced, by the
/// names the user knows them by: none where Trice cannot tell, and none on
/// a Mac, where a file an app has open can still be replaced.
pub fn holders(path: &std::path::Path) -> Vec<String> {
    platform::holders(path)
}

/// Opens `url` in the user's browser. The caller makes sure it is a web
/// address, since the system opens any address it has a handler for.
pub fn open_link(url: &str) -> Result<(), String> {
    platform::open_link(url)
}

/// Opens a draft in the user's mail app from `mailto`, a `mailto:` address
/// whose parts the caller has encoded.
pub fn compose_mail(mailto: &str) -> Result<(), String> {
    if !mailto.starts_with("mailto:") {
        return Err(format!("{mailto} is not a mailto: address."));
    }
    platform::open_link(mailto).map_err(|e| format!("No mail app took the draft: {e}"))
}

/// One of the user's own folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    /// The folder that holds all the others.
    Home,
    /// What the desktop shows.
    Desktop,
    /// Documents.
    Documents,
    /// Where the browser saves downloads.
    Downloads,
    /// Pictures.
    Pictures,
    /// Music.
    Music,
    /// Videos, which macOS calls Movies.
    Videos,
}

impl Folder {
    /// Every folder, for tests and lists.
    pub const ALL: [Folder; 7] = [
        Folder::Home,
        Folder::Desktop,
        Folder::Documents,
        Folder::Downloads,
        Folder::Pictures,
        Folder::Music,
        Folder::Videos,
    ];
}

/// Where `folder` is on this computer.
pub fn folder_path(folder: Folder) -> Result<std::path::PathBuf, String> {
    platform::folder(folder)
}

/// Opens `folder` in Explorer or Finder.
pub fn open_folder(folder: Folder) -> Result<(), String> {
    platform::open_path(&platform::folder(folder)?)
}

/// Opens the installed app the user means by `name` and returns the name
/// it goes by, which can be longer: "chrome" opens "Google Chrome".
pub fn open_app(name: &str) -> Result<String, String> {
    platform::open_app(name)
}

/// What this system calls its trash: "Recycle Bin" on Windows, "Trash" on
/// macOS.
pub const TRASH: &str = platform::TRASH;

/// How many items the trash holds and, where the system says, their size
/// in bytes.
pub fn trash() -> Result<(u64, Option<u64>), String> {
    platform::trash()
}

/// Empties the trash for good, without asking: the caller has asked the
/// user.
pub fn empty_trash() -> Result<(), String> {
    platform::empty_trash()
}

/// How loud the speakers or headphones are, from 0 to 100 as the system's
/// slider shows it, and whether they are muted.
pub fn sound() -> Result<(u8, bool), String> {
    platform::sound()
}

/// Sets the volume of the speakers or headphones to `level`, at most 100,
/// and mutes or unmutes them.
pub fn set_sound(level: u8, muted: bool) -> Result<(), String> {
    platform::set_sound(level.min(100), muted)
}

/// What to make the media that plays do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    /// Play, or go on playing.
    Play,
    /// Pause.
    Pause,
    /// Skip to the next track.
    Next,
    /// Go back to the previous track.
    Previous,
}

/// What plays, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    /// The app it plays in, by the name the user knows it by.
    pub app: String,
    /// The track or video, where the app says.
    pub title: String,
    /// Who made it, where the app says.
    pub artist: String,
    /// Whether it plays now, rather than being paused.
    pub playing: bool,
}

/// How long a skip gets to show in what the app says plays.
const SKIPPING: Duration = Duration::from_secs(2);

/// How often what plays is read again while it may still change.
const LISTENING: Duration = Duration::from_millis(150);

/// Has the app that plays media `act`, where given, and says what plays
/// in it; `None` when no app plays media.
///
/// Apps tell the system what plays a moment after it changed. After a skip,
/// and for `settle` when something else may have changed it, such as a
/// click in the app, what plays is read again until it changes or that
/// time is up.
pub fn media(act: Option<Playback>, settle: Duration) -> Result<Option<Playing>, String> {
    let skipping = matches!(act, Some(Playback::Next | Playback::Previous));
    let before = match skipping {
        true => platform::media(None)?,
        false => None,
    };
    let now = platform::media(act)?;
    let (from, patience) = match act {
        Some(Playback::Next | Playback::Previous) => (before, SKIPPING),
        None => (now.clone(), settle),
        // Whether it plays is what was asked; the app may say so late.
        Some(Playback::Play | Playback::Pause) => return Ok(now),
    };
    Ok(changed(|| platform::media(None), &from, now, patience))
}

/// What `read` says plays once it is no longer what `from` was, or `now`
/// when that does not happen within `patience`. A change is read once
/// more, since an app may name the new track before its artist.
fn changed(
    mut read: impl FnMut() -> Result<Option<Playing>, String>,
    from: &Option<Playing>,
    now: Option<Playing>,
    patience: Duration,
) -> Option<Playing> {
    let track = |playing: &Option<Playing>| {
        playing
            .as_ref()
            .map(|p| (p.app.clone(), p.title.clone(), p.artist.clone()))
    };
    let until = Instant::now() + patience;
    let mut latest = now;
    while track(&latest) == track(from) {
        if Instant::now() >= until {
            return latest;
        }
        thread::sleep(LISTENING);
        match read() {
            Ok(again) => latest = again,
            Err(_) => return latest,
        }
    }
    thread::sleep(LISTENING);
    read().unwrap_or(latest)
}

/// Whether apps and the system show themselves dark.
pub fn dark() -> Result<bool, String> {
    platform::dark()
}

/// Switches apps and the system to dark or light, as the system's own
/// setting does.
pub fn set_dark(dark: bool) -> Result<(), String> {
    platform::set_dark(dark)
}

/// Which of the installed `apps`, each a name and the system's id for it,
/// the user means by `name`: the app called exactly that, else the shortest
/// name that holds it as whole words, so "chrome" finds "Google Chrome" and
/// "word" never finds "WordPad", else the shortest whose id does. Ids are
/// the same in every language, so "calculator" finds "Rechner", whose id is
/// `Microsoft.WindowsCalculator…`. For an open window the id is its title, so
/// "LibreOffice Calc" finds the window of `soffice` titled
/// "Sheet1.xlsx - LibreOffice Calc". Last, an app whose whole name begins
/// what is wanted: "LibreOffice Calc" finds "LibreOffice" when the system
/// knows only that one name for all its kinds.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn best_app<'a>(name: &str, apps: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<usize> {
    let wanted = name.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let wanted_words = id_words(name);
    apps.into_iter()
        .enumerate()
        .filter_map(|(i, (app, id))| {
            let have = app.to_lowercase();
            let rank = if have == wanted {
                0
            } else if have.starts_with("uninstall") {
                return None;
            } else if holds_words(&have, &wanted) {
                1
            } else if holds_words(&id.to_lowercase(), &wanted)
                || (!wanted_words.is_empty() && holds_words(&id_words(id), &wanted_words))
            {
                2
            } else if !have.is_empty() && begins_with_words(&wanted, &have) {
                3
            } else {
                return None;
            };
            Some(((rank, app.chars().count()), i))
        })
        .min()
        .map(|(_, i)| i)
}

/// An id as lower-case words with one space between them, split where a
/// capital follows a small letter and at everything that is neither letter
/// nor digit.
fn id_words(id: &str) -> String {
    let mut words = String::with_capacity(id.len() + 8);
    let mut previous = ' ';
    for c in id.chars() {
        if !c.is_alphanumeric() {
            if !words.is_empty() && !words.ends_with(' ') {
                words.push(' ');
            }
        } else {
            if c.is_uppercase() && previous.is_lowercase() {
                words.push(' ');
            }
            words.extend(c.to_lowercase());
        }
        previous = c;
    }
    words.truncate(words.trim_end().len());
    words
}

/// Whether `text` begins with `words` and a word boundary follows them.
fn begins_with_words(text: &str, words: &str) -> bool {
    text.strip_prefix(words)
        .is_some_and(|rest| !rest.chars().next().is_some_and(char::is_alphanumeric))
}

/// Whether `words` occur in `text` with no letter or digit glued to them.
fn holds_words(text: &str, words: &str) -> bool {
    text.match_indices(words).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + words.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// The file name of an executable without folder and extension, with its
/// first letter capitalised: `C:\…\firefox.exe` becomes "Firefox".
#[cfg_attr(not(windows), allow(dead_code))]
fn app_name_from_path(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let stem = match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => file,
    };
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(title: &str, artist: &str) -> Option<Playing> {
        Some(Playing {
            app: "Spotify".into(),
            title: title.into(),
            artist: artist.into(),
            playing: true,
        })
    }

    #[test]
    fn what_plays_is_read_again_until_the_app_names_the_new_track() {
        let old = playing("The One That Got Away", "prodArvee");
        // The app names the new track, then its artist.
        let mut said = vec![
            Ok(old.clone()),
            Ok(playing("Palmen aus Plastik", "")),
            Ok(playing("Palmen aus Plastik", "Bonez MC, RAF Camora")),
        ]
        .into_iter();
        let read = || said.next().unwrap_or(Err("no more".into()));
        let now = changed(read, &old, old.clone(), Duration::from_secs(2));
        assert_eq!(now, playing("Palmen aus Plastik", "Bonez MC, RAF Camora"));
    }

    #[test]
    fn what_plays_stays_as_it_was_when_nothing_changes_in_time() {
        let old = playing("The One That Got Away", "prodArvee");
        let started = Instant::now();
        let now = changed(
            || Ok(old.clone()),
            &old,
            old.clone(),
            Duration::from_millis(400),
        );
        assert_eq!(now, old);
        assert!(started.elapsed() < Duration::from_secs(1));
        // Without patience it is not read again.
        let now = changed(|| Err("not read".into()), &old, old.clone(), Duration::ZERO);
        assert_eq!(now, old);
    }

    #[test]
    fn a_selection_is_taken_along_whole_or_not_at_all() {
        assert_eq!(selection("  \n ".into()), None);
        assert_eq!(
            selection(" Guten Morgen\n".into()),
            Some(Selected::Text("Guten Morgen".into()))
        );
        let most = "a".repeat(SELECTION_LIMIT);
        assert_eq!(selection(most.clone()), Some(Selected::Text(most.clone())));
        assert_eq!(selection(format!("{most}a")), Some(Selected::TooLong));
    }

    #[test]
    fn the_app_meant_is_the_closest_by_name() {
        let apps = [
            (
                "WordPad",
                r"{6D809377-6AF0-444B-8957-A3773F02200E}\Windows NT\wordpad.exe",
            ),
            ("Uninstall Google Chrome", "Chrome.Uninstall"),
            ("Google Chrome", "Chrome"),
            ("Chrome Remote Desktop", "Google.ChromeRemoteDesktop"),
            ("Rechner", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            ("Editor", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"),
            (
                "Registrierungs-Editor",
                r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\regedit.exe",
            ),
            ("Visual Studio Code", "Microsoft.VisualStudioCode"),
            (
                "Visual Studio Code - Insiders",
                "Microsoft.VisualStudioCodeInsiders",
            ),
        ];
        let meant = |name| best_app(name, apps).map(|i| apps[i].0);
        assert_eq!(meant(" Chrome "), Some("Google Chrome"));
        assert_eq!(meant("visual studio code"), Some("Visual Studio Code"));
        assert_eq!(meant("code"), Some("Visual Studio Code"));
        assert_eq!(meant("calculator"), Some("Rechner"));
        assert_eq!(meant("Notepad"), Some("Editor"));
        assert_eq!(meant("editor"), Some("Editor"));
        assert_eq!(meant("word"), None);
        assert_eq!(meant("calc"), None);
        assert_eq!(meant(""), None);
    }

    #[test]
    fn a_product_name_in_a_window_title_finds_the_window_of_the_process() {
        // Open windows on Windows: the executable's name and the window's title.
        let windows = [
            ("Explorer", "Documents"),
            ("Notepad", "chrome notes - Notepad"),
            ("Chrome", "New Tab - Google Chrome"),
            ("Soffice", "Sheet1.xlsx - LibreOffice Calc"),
            ("Soffice", "Letter.docx - LibreOffice Writer"),
        ];
        let meant = |name| best_app(name, windows).map(|i| windows[i].1);
        assert_eq!(
            meant("LibreOffice Calc"),
            Some("Sheet1.xlsx - LibreOffice Calc")
        );
        assert_eq!(
            meant("libreoffice calc"),
            Some("Sheet1.xlsx - LibreOffice Calc")
        );
        assert_eq!(
            meant("LibreOffice Writer"),
            Some("Letter.docx - LibreOffice Writer")
        );
        assert_eq!(meant("Soffice"), Some("Sheet1.xlsx - LibreOffice Calc"));
        assert_eq!(meant("chrome"), Some("New Tab - Google Chrome"));
        assert_eq!(meant("calc"), Some("Sheet1.xlsx - LibreOffice Calc"));
        assert_eq!(meant("Paint"), None);
    }

    #[test]
    fn an_app_with_one_name_for_all_its_kinds_is_found_by_the_kind() {
        // Open apps on macOS: the app's name and its bundle id.
        let apps = [
            ("Finder", "com.apple.finder"),
            ("LibreOffice", "org.libreoffice.script"),
            ("Editor", "com.example.editor"),
        ];
        let meant = |name| best_app(name, apps).map(|i| apps[i].0);
        assert_eq!(meant("LibreOffice Calc"), Some("LibreOffice"));
        assert_eq!(meant("libreoffice writer"), Some("LibreOffice"));
        // A name that only ends with an app's name is a different app.
        assert_eq!(meant("Registrierungs-Editor"), None);
        assert_eq!(meant("Libre"), None);
    }

    #[test]
    fn app_names_come_from_the_executable() {
        assert_eq!(
            app_name_from_path(r"C:\Program Files\Mozilla Firefox\firefox.exe"),
            "Firefox"
        );
        assert_eq!(app_name_from_path("/usr/bin/zed"), "Zed");
        assert_eq!(app_name_from_path("Code.exe"), "Code");
        assert_eq!(app_name_from_path(".hidden"), ".hidden");
        assert_eq!(app_name_from_path(""), "");
    }

    #[test]
    #[cfg(windows)]
    fn the_recycle_bin_says_what_it_holds() {
        // Only counts; nothing is deleted.
        let (items, bytes) = std::thread::spawn(trash).join().unwrap().unwrap();
        assert_eq!(
            items == 0,
            bytes == Some(0),
            "{items} items, {bytes:?} bytes"
        );
    }

    #[test]
    #[cfg(windows)]
    fn the_volume_is_read_and_set_as_the_slider_shows_it() {
        // Sets the volume to what it is, so nothing changes that anyone
        // hears; a machine without speakers says so.
        let kept = std::thread::spawn(|| {
            let (level, muted) = sound()?;
            set_sound(level, muted)?;
            Ok::<_, String>(((level, muted), sound()?))
        });
        match kept.join().unwrap() {
            Ok((before, after)) => {
                assert!(before.0 <= 100, "{before:?}");
                assert_eq!(before, after);
            }
            Err(said) => assert_eq!(said, "No speakers or headphones are connected."),
        }
    }

    #[test]
    #[cfg(any(windows, target_os = "macos"))]
    fn the_users_folders_are_found_where_the_system_keeps_them() {
        // Only looks them up; nothing opens.
        for folder in Folder::ALL {
            let path = std::thread::spawn(move || platform::folder(folder))
                .join()
                .unwrap()
                .unwrap();
            assert!(path.is_absolute(), "{folder:?}: {path:?}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn windows_says_what_plays() {
        // Only reads, and keeps what it read to itself.
        assert!(
            media(None, Duration::ZERO).is_ok(),
            "{:?}",
            media(None, Duration::ZERO).err()
        );
    }

    #[test]
    #[cfg(windows)]
    fn windows_says_whether_it_is_dark() {
        // Only reads.
        assert!(dark().is_ok(), "{dark:?}", dark = dark());
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "switches the desktop to dark and back; CI runs it"]
    fn dark_mode_is_switched_and_back() {
        let was = dark().unwrap();
        set_dark(!was).unwrap();
        let switched = dark().unwrap();
        set_dark(was).unwrap();
        assert_eq!(switched, !was);
        assert_eq!(dark().unwrap(), was);
    }

    #[test]
    #[ignore = "asks the desktop which field has the keyboard"]
    fn a_focused_field_is_found_again() {
        // Reads no text, only whether a text field has the keyboard, from
        // a thread of its own as Trice does.
        let found = std::thread::spawn(|| {
            let first = Field::focused();
            let again = Field::focused();
            match (first, again) {
                (Some(first), Some(again)) => Some(first == again),
                _ => None,
            }
        })
        .join()
        .unwrap();
        eprintln!("text field with the keyboard found again: {found:?}");
        assert_ne!(found, Some(false));
    }

    #[test]
    fn the_focus_can_be_read_where_there_is_a_desktop() {
        // CI machines may have no foreground window; this only checks that
        // asking never fails loudly.
        if let Some(focus) = Focus::current() {
            assert!(!focus.app().contains('\\'));
        }
    }
}
