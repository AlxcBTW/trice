//! Drags the mouse along a path in the latest picture of an app's window.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop::{self, Button, Modifier, Point};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct At {
    x: u32,
    y: u32,
}

impl From<At> for Point {
    fn from(At { x, y }: At) -> Self {
        Point { x, y }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    from: At,
    to: Vec<At>,
    #[serde(default)]
    button: Pressing,
    #[serde(default)]
    hold: Option<Holding>,
    what: String,
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Pressing {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Holding {
    Shift,
    Ctrl,
    Alt,
}

struct Drag;

impl Guest for Drag {
    fn run(input: String) -> Result<String, String> {
        let Input {
            from,
            to,
            button,
            hold,
            what,
        } = serde_json::from_str(&input).map_err(|e| {
            format!(
                "Expected {{\"from\": {{\"x\": a number, \"y\": a number}}, \"to\": [points like \
                 it], \"what\": text}}, and optionally \"button\" (left, right or middle) and \
                 \"hold\" (shift, ctrl or alt): {e}"
            )
        })?;
        let button = match button {
            Pressing::Left => Button::Left,
            Pressing::Right => Button::Right,
            Pressing::Middle => Button::Middle,
        };
        let hold = hold.map(|key| match key {
            Holding::Shift => Modifier::Shift,
            Holding::Ctrl => Modifier::Ctrl,
            Holding::Alt => Modifier::Alt,
        });
        let to: Vec<Point> = to.into_iter().map(Point::from).collect();
        desktop::drag(from.into(), &to, button, hold, &what)
    }
}

export!(Drag);
