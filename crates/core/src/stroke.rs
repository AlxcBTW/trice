//! A drag: the mouse button goes down at one point, moves along a path and
//! comes up (ADR 0037). Only what can be decided without a screen lives
//! here: whether a path is one Trice will make, and what to tell the user
//! about it.

/// Points a stroke may hold, the start included: a circle drawn as a
/// polygon needs a few dozen, and a longer path is more than anyone reads
/// before saying yes.
pub const MOST_POINTS: usize = 200;

/// Which mouse button is held down while the pointer moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// The main button: draws, selects, moves, resizes.
    Left,
    /// The context button.
    Right,
    /// The wheel button.
    Middle,
}

impl Button {
    /// Its name in a sentence.
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
        }
    }
}

/// A key held down for the whole stroke, as Shift is to extend a selection
/// or keep a shape square.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    /// Shift.
    Shift,
    /// Ctrl on Windows, Control on a Mac.
    Ctrl,
    /// Alt on Windows, Option on a Mac.
    Alt,
}

impl Modifier {
    /// Its name in a sentence.
    pub fn name(self) -> &'static str {
        match self {
            Self::Shift => "Shift",
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
        }
    }
}

/// A path of points, in the pixels of a picture of a window, along which
/// one mouse button is held down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stroke {
    path: Vec<(u32, u32)>,
    button: Button,
    hold: Option<Modifier>,
}

impl Stroke {
    /// The stroke that starts at `start` and goes through `then` in order.
    /// Refuses a path that never leaves its start, which drags nothing,
    /// and one with more than [`MOST_POINTS`] points.
    pub fn new(
        start: (u32, u32),
        then: &[(u32, u32)],
        button: Button,
        hold: Option<Modifier>,
    ) -> Result<Self, String> {
        if then.is_empty() {
            return Err("A drag needs at least one point after the start.".into());
        }
        if then.len() + 1 > MOST_POINTS {
            return Err(format!(
                "A drag may have {MOST_POINTS} points at most, the start included; \
                 this one has {}. Draw it with fewer points.",
                then.len() + 1
            ));
        }
        if then.iter().all(|&point| point == start) {
            return Err(
                "Every point of the path is the start, so nothing would be dragged.".into(),
            );
        }
        let mut path = Vec::with_capacity(then.len() + 1);
        path.push(start);
        path.extend_from_slice(then);
        Ok(Self { path, button, hold })
    }

    /// The points, the start first.
    pub fn path(&self) -> &[(u32, u32)] {
        &self.path
    }

    /// The button held down.
    pub fn button(&self) -> Button {
        self.button
    }

    /// The key held down meanwhile, if any.
    pub fn hold(&self) -> Option<Modifier> {
        self.hold
    }

    /// Whether every point lies in a picture `width` by `height` pixels
    /// large; else the first that does not.
    pub fn outside(&self, width: u32, height: u32) -> Option<(u32, u32)> {
        self.path
            .iter()
            .copied()
            .find(|&(x, y)| x >= width || y >= height)
    }

    /// What Trice will do, in words for the user, without the model's: where
    /// the button goes down and comes up, by place in a picture `width` by
    /// `height` pixels large rather than by number.
    pub fn plainly(&self, app: &str, width: u32, height: u32) -> String {
        let (first, last) = (self.path[0], self.path[self.path.len() - 1]);
        let held = match self.hold {
            Some(key) => format!(" while holding {}", key.name()),
            None => String::new(),
        };
        let route = match self.path.len() {
            2 => "in a straight line".to_owned(),
            more => format!("along a path of {more} points"),
        };
        format!(
            "Trice presses the {} mouse button{held} at {} of a picture of {app}, moves it \
             {route} to {}, and lets go.",
            self.button.name(),
            place(first, width, height),
            place(last, width, height),
        )
    }
}

/// Where a point lies in a picture `width` by `height` pixels large, in
/// the words a person uses: the middle, the upper left, the right edge.
pub fn place((x, y): (u32, u32), width: u32, height: u32) -> String {
    // Thirds, so the middle is as large as each side.
    let third = |at: u32, size: u32| (u64::from(at) * 3 / u64::from(size.max(1))).min(2);
    match (third(x, width), third(y, height)) {
        (1, 1) => "the middle".into(),
        (0, 1) => "the left side".into(),
        (2, 1) => "the right side".into(),
        (1, 0) => "the top".into(),
        (1, 2) => "the bottom".into(),
        (column, row) => format!(
            "the {} {}",
            if row == 0 { "upper" } else { "lower" },
            if column == 0 { "left" } else { "right" }
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(start: (u32, u32), then: &[(u32, u32)]) -> Result<Stroke, String> {
        Stroke::new(start, then, Button::Left, None)
    }

    #[test]
    fn a_path_needs_somewhere_to_go() {
        assert!(left((1, 1), &[]).unwrap_err().contains("at least one"));
        assert!(
            left((5, 5), &[(5, 5), (5, 5)])
                .unwrap_err()
                .contains("nothing would be dragged")
        );
        let stroke = left((1, 1), &[(1, 1), (9, 9)]).unwrap();
        assert_eq!(stroke.path(), [(1, 1), (1, 1), (9, 9)]);
    }

    #[test]
    fn a_path_is_bounded_with_its_start_counted() {
        let points: Vec<(u32, u32)> = (1..MOST_POINTS as u32).map(|i| (i, 0)).collect();
        assert_eq!(points.len(), MOST_POINTS - 1);
        assert_eq!(left((0, 0), &points).unwrap().path().len(), MOST_POINTS);
        let one_more: Vec<(u32, u32)> = (1..=MOST_POINTS as u32).map(|i| (i, 0)).collect();
        let refused = left((0, 0), &one_more).unwrap_err();
        assert!(refused.contains("200 points at most"), "{refused}");
        assert!(refused.contains("has 201"), "{refused}");
    }

    #[test]
    fn the_first_point_outside_a_picture_is_found() {
        let stroke = left((0, 0), &[(99, 49), (100, 10), (5, 50)]).unwrap();
        assert_eq!(stroke.outside(100, 50), Some((100, 10)));
        assert_eq!(stroke.outside(101, 51), None);
    }

    #[test]
    fn places_are_told_in_words_not_numbers() {
        let at = |x, y| place((x, y), 300, 300);
        assert_eq!(at(0, 0), "the upper left");
        assert_eq!(at(299, 0), "the upper right");
        assert_eq!(at(0, 299), "the lower left");
        assert_eq!(at(299, 299), "the lower right");
        assert_eq!(at(150, 150), "the middle");
        assert_eq!(at(10, 150), "the left side");
        assert_eq!(at(290, 150), "the right side");
        assert_eq!(at(150, 10), "the top");
        assert_eq!(at(150, 290), "the bottom");
        assert_eq!(place((0, 0), 0, 0), "the upper left");
    }

    #[test]
    fn the_preview_says_from_where_to_where() {
        let line = left((10, 10), &[(290, 290)]).unwrap();
        assert_eq!(
            line.plainly("Paint", 300, 300),
            "Trice presses the left mouse button at the upper left of a picture of Paint, \
             moves it in a straight line to the lower right, and lets go."
        );
        let circle = Stroke::new(
            (150, 10),
            &[(290, 150), (150, 290), (10, 150), (150, 10)],
            Button::Right,
            Some(Modifier::Shift),
        )
        .unwrap();
        assert_eq!(
            circle.plainly("Paint", 300, 300),
            "Trice presses the right mouse button while holding Shift at the top of a picture \
             of Paint, moves it along a path of 5 points to the top, and lets go."
        );
    }
}
