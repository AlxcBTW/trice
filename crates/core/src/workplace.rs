//! Where Trice works: in view of the user, or in the background (ADR 0039).

/// Where Trice works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    /// Trice may take the mouse and the keyboard: it brings windows
    /// forward, presses keys, clicks at points, drags and types key by key.
    #[default]
    InView,
    /// The user keeps working. Trice acts only through the accessibility
    /// interfaces and never moves the pointer, presses a key or takes the
    /// foreground, unless the user lends it the screen.
    Background,
}

impl Place {
    /// Every place, by the name the user sets it with.
    pub const ALL: [(&str, Self); 2] = [("view", Self::InView), ("background", Self::Background)];

    /// The place called `name`, such as "background".
    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim().to_lowercase();
        Self::ALL
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, place)| *place)
    }

    /// The name the user sets it with.
    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(_, place)| *place == self)
            .map_or("view", |(name, _)| name)
    }

    /// The other place, for the switch on the Island.
    pub fn other(self) -> Self {
        match self {
            Self::InView => Self::Background,
            Self::Background => Self::InView,
        }
    }
}

/// What an error begins with when a step cannot go on without the mouse or
/// the keyboard, so that the one place that knows what the user allowed can
/// tell it from any other failure.
const NEEDS_SCREEN: &str = "This needs the mouse or keyboard, and Trice works in the background: ";

/// The error for a step that cannot be done without the mouse or the
/// keyboard, saying why in `why`, such as "the control has no action of its
/// own".
pub fn needs_screen(why: &str) -> String {
    format!("{NEEDS_SCREEN}{why}")
}

/// Whether `error` says that a step needs the mouse or the keyboard.
pub fn says_needs_screen(error: &str) -> bool {
    error.starts_with(NEEDS_SCREEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_known_by_its_name() {
        assert_eq!(Place::named(" Background "), Some(Place::Background));
        assert_eq!(Place::named("view"), Some(Place::InView));
        assert_eq!(Place::named("window"), None);
        assert_eq!(Place::default(), Place::InView);
        for (name, place) in Place::ALL {
            assert_eq!(place.name(), name);
            assert_ne!(place.other(), place);
        }
    }

    #[test]
    fn a_step_that_needs_the_screen_is_told_from_other_failures() {
        let error = needs_screen("the button has no action of its own.");
        assert!(says_needs_screen(&error));
        assert!(!says_needs_screen("The app refused the click."));
    }
}
