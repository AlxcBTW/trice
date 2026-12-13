//! A drag on the screen: the button goes down, the pointer moves along a
//! path in small steps with short pauses, and the button comes up (ADR
//! 0037). The seam is [`Pointer`]: each platform moves a real one, and the
//! tests move one that only remembers.

use std::thread;
use std::time::Duration;

use trice_core::{Button, Modifier};

/// The farthest the pointer jumps between two moves, in physical pixels.
/// Apps that sample the pointer, as drawing apps do, see a continuous
/// stroke below this, and a drag threshold (a few pixels) is passed in the
/// first step.
const STEP: f64 = 6.0;

/// The most moves one drag makes. A path longer than `STEP` times this has
/// larger steps, so that a stroke across several screens still takes a
/// few seconds, not minutes.
const MOST_MOVES: usize = 1_500;

/// How long the pointer rests between two moves.
const BETWEEN: Duration = Duration::from_millis(4);

/// How long it rests after the button went down and before it comes up,
/// which apps need to take the press and the release as such.
const EDGE: Duration = Duration::from_millis(40);

/// How long a drag takes: the pauses, and nothing it waits on.
pub(crate) struct Pace {
    /// Between two moves.
    pub(crate) between: Duration,
    /// After the press and before the release.
    pub(crate) edge: Duration,
}

/// The pace a drag keeps on a real desktop.
pub(crate) const PACE: Pace = Pace {
    between: BETWEEN,
    edge: EDGE,
};

/// A pointer to move, a button to press and a key to hold. Each call does
/// one thing and says so when it could not.
pub(crate) trait Pointer {
    /// Puts the pointer at (`x`, `y`) on the screen, in physical pixels,
    /// as a moving mouse would, with any button held kept held.
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), String>;
    /// Presses `button` where the pointer is.
    fn press(&mut self, button: Button) -> Result<(), String>;
    /// Lets go of `button`.
    fn release(&mut self, button: Button) -> Result<(), String>;
    /// Presses `key` down, or lets it up.
    fn hold(&mut self, key: Modifier, down: bool) -> Result<(), String>;
}

/// The points the pointer visits on the way along `path`, each at most
/// [`STEP`] from the one before (more on a path too long for
/// [`MOST_MOVES`]), the start left out and every corner and the end hit
/// exactly.
pub(crate) fn moves(path: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let length: f64 = path.windows(2).map(|pair| distance(pair[0], pair[1])).sum();
    let step = STEP.max(length / MOST_MOVES as f64);
    let mut out: Vec<(i32, i32)> = Vec::new();
    let mut last = path.first().copied();
    for pair in path.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let n = (distance(from, to) / step).ceil().max(1.0) as usize;
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let at = if i == n {
                to
            } else {
                (
                    from.0 + (f64::from(to.0 - from.0) * t).round() as i32,
                    from.1 + (f64::from(to.1 - from.1) * t).round() as i32,
                )
            };
            if Some(at) != last {
                out.push(at);
                last = Some(at);
            }
        }
    }
    out
}

fn distance(a: (i32, i32), b: (i32, i32)) -> f64 {
    f64::from(b.0 - a.0).hypot(f64::from(b.1 - a.1))
}

/// Drags `pointer` along `path` (the start first) with `button` down and
/// `hold` held. Whatever fails on the way, the button comes up and the key
/// goes up before this returns, so that no button or key stays stuck. Every
/// failure is reported, the first as it came and a failed release or key-up
/// after it, so that the caller learns when a button may still be down.
pub(crate) fn perform(
    pointer: &mut impl Pointer,
    path: &[(i32, i32)],
    button: Button,
    hold: Option<Modifier>,
    pace: &Pace,
) -> Result<(), String> {
    let Some(&(x, y)) = path.first() else {
        return Err("There is nothing to drag along.".into());
    };
    let mut held = false;
    let mut pressed = false;
    let drag = (|| {
        if let Some(key) = hold {
            // Marked first: a key whose press half-failed is let up too.
            held = true;
            pointer.hold(key, true)?;
        }
        pointer.move_to(x, y)?;
        // Apps that draw their own controls take a press only once the
        // pointer has been seen over them.
        thread::sleep(pace.edge);
        pointer.press(button)?;
        pressed = true;
        thread::sleep(pace.edge);
        for (x, y) in moves(path) {
            pointer.move_to(x, y)?;
            thread::sleep(pace.between);
        }
        thread::sleep(pace.edge);
        Ok(())
    })();
    let mut failures: Vec<String> = drag.err().into_iter().collect();
    if pressed && let Err(why) = pointer.release(button) {
        failures.push(format!(
            "The {} mouse button may still be down: {why}",
            button.name()
        ));
    }
    if let (true, Some(key)) = (held, hold)
        && let Err(why) = pointer.hold(key, false)
    {
        failures.push(format!("{} may still be held down: {why}", key.name()));
    }
    match failures.len() {
        0 => Ok(()),
        _ => {
            eprintln!("drag: {}", failures.join(" "));
            Err(failures.join(" "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Remembers {
        did: Vec<String>,
        /// The call, counted from 1, that fails.
        fails_at: Option<usize>,
        /// Letting go of the button fails.
        release_fails: bool,
        /// Letting a key up fails.
        up_fails: bool,
    }

    impl Remembers {
        fn note(&mut self, what: String) -> Result<(), String> {
            self.did.push(what);
            match self.fails_at == Some(self.did.len()) {
                true => Err("refused".into()),
                false => Ok(()),
            }
        }
    }

    impl Pointer for Remembers {
        fn move_to(&mut self, x: i32, y: i32) -> Result<(), String> {
            self.note(format!("move {x},{y}"))
        }
        fn press(&mut self, button: Button) -> Result<(), String> {
            self.note(format!("press {}", button.name()))
        }
        fn release(&mut self, button: Button) -> Result<(), String> {
            self.did.push(format!("release {}", button.name()));
            match self.release_fails {
                true => Err("stuck".into()),
                false => Ok(()),
            }
        }
        fn hold(&mut self, key: Modifier, down: bool) -> Result<(), String> {
            let what = format!("{} {}", if down { "down" } else { "up" }, key.name());
            match down {
                true => self.note(what),
                false => {
                    self.did.push(what);
                    match self.up_fails {
                        true => Err("jammed".into()),
                        false => Ok(()),
                    }
                }
            }
        }
    }

    const QUICK: Pace = Pace {
        between: Duration::ZERO,
        edge: Duration::ZERO,
    };

    #[test]
    fn a_straight_line_is_walked_in_small_steps_that_end_exactly() {
        let walked = moves(&[(0, 0), (60, 0)]);
        assert_eq!(walked.len(), 10);
        assert_eq!(walked[0], (6, 0));
        assert_eq!(walked.last(), Some(&(60, 0)));
        for pair in walked.windows(2) {
            assert!(distance(pair[0], pair[1]) <= STEP + 1.0);
        }
        // A short hop is one move, and none at all where nothing moves.
        assert_eq!(moves(&[(5, 5), (7, 5)]), [(7, 5)]);
        assert!(moves(&[(5, 5), (5, 5)]).is_empty());
    }

    #[test]
    fn every_corner_of_a_path_is_visited() {
        let path = [(0, 0), (50, 0), (50, 50), (0, 50), (0, 0)];
        let walked = moves(&path);
        for corner in &path[1..] {
            assert!(walked.contains(corner), "{corner:?}");
        }
        assert_eq!(walked.last(), Some(&(0, 0)));
    }

    #[test]
    fn a_very_long_path_is_bounded_in_moves() {
        let far = moves(&[(0, 0), (30_000, 0), (30_000, 30_000)]);
        assert!(far.len() <= MOST_MOVES + 2, "{}", far.len());
        assert_eq!(far.last(), Some(&(30_000, 30_000)));
        assert!(far.contains(&(30_000, 0)));
    }

    #[test]
    fn the_button_goes_down_at_the_start_and_up_at_the_end() {
        let mut mouse = Remembers::default();
        perform(
            &mut mouse,
            &[(10, 10), (22, 10)],
            Button::Left,
            None,
            &QUICK,
        )
        .unwrap();
        assert_eq!(
            mouse.did,
            [
                "move 10,10",
                "press left",
                "move 16,10",
                "move 22,10",
                "release left"
            ]
        );
    }

    #[test]
    fn a_held_key_surrounds_the_button() {
        let mut mouse = Remembers::default();
        perform(
            &mut mouse,
            &[(0, 0), (3, 0)],
            Button::Right,
            Some(Modifier::Shift),
            &QUICK,
        )
        .unwrap();
        assert_eq!(
            mouse.did,
            [
                "down Shift",
                "move 0,0",
                "press right",
                "move 3,0",
                "release right",
                "up Shift"
            ]
        );
    }

    #[test]
    fn every_failure_to_let_go_is_told() {
        let path = [(0, 0), (30, 0)];
        // A move fails and the release fails too: both are in the answer.
        let mut mouse = Remembers {
            fails_at: Some(5),
            release_fails: true,
            up_fails: true,
            ..Remembers::default()
        };
        let said = perform(
            &mut mouse,
            &path,
            Button::Left,
            Some(Modifier::Ctrl),
            &QUICK,
        )
        .unwrap_err();
        assert!(said.starts_with("refused"), "{said}");
        assert!(
            said.contains("left mouse button may still be down: stuck"),
            "{said}"
        );
        assert!(
            said.contains("Ctrl may still be held down: jammed"),
            "{said}"
        );
        // A drag that went well but could not let go is no success.
        let mut mouse = Remembers {
            release_fails: true,
            ..Remembers::default()
        };
        let said = perform(&mut mouse, &path, Button::Right, None, &QUICK).unwrap_err();
        assert!(
            said.contains("right mouse button may still be down"),
            "{said}"
        );
    }

    #[test]
    fn the_button_and_key_come_up_whatever_fails() {
        let path = [(0, 0), (30, 0)];
        // The fifth call is a move on the way; the third is the press.
        for (fails_at, pressed) in [(2, false), (3, false), (5, true)] {
            let mut mouse = Remembers {
                fails_at: Some(fails_at),
                ..Remembers::default()
            };
            let result = perform(
                &mut mouse,
                &path,
                Button::Left,
                Some(Modifier::Ctrl),
                &QUICK,
            );
            assert_eq!(result.unwrap_err(), "refused", "fails at {fails_at}");
            let did = &mouse.did;
            assert_eq!(did.last().unwrap(), "up Ctrl", "{did:?}");
            assert_eq!(did.contains(&"release left".to_owned()), pressed, "{did:?}");
        }
        // The key's own press failing leaves the key let up and the button
        // never pressed.
        let mut mouse = Remembers {
            fails_at: Some(1),
            ..Remembers::default()
        };
        assert!(perform(&mut mouse, &path, Button::Left, Some(Modifier::Alt), &QUICK).is_err());
        assert_eq!(mouse.did, ["down Alt", "up Alt"]);
    }
}
