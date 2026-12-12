//! Does several steps in one app at once.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    steps: Vec<Step>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    r#do: Do,
    control: Option<u32>,
    text: Option<String>,
    keys: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Do {
    Click,
    TypeInto,
    PressKeys,
}

struct DoSteps;

impl Guest for DoSteps {
    fn run(input: String) -> Result<String, String> {
        let Input { steps } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"steps\": [{{\"do\": ...}}]}}: {e}"))?;
        let mut planned = Vec::with_capacity(steps.len());
        for (i, step) in steps.into_iter().enumerate() {
            let at = i + 1;
            let control = |step: &Step| {
                step.control
                    .ok_or_else(|| format!("Step {at} needs a \"control\" number."))
            };
            planned.push(match step.r#do {
                Do::Click => desktop::Step::Click(control(&step)?),
                Do::TypeInto => desktop::Step::TypeInto(desktop::Typing {
                    control: control(&step)?,
                    text: step
                        .text
                        .ok_or_else(|| format!("Step {at} needs \"text\"."))?,
                }),
                Do::PressKeys => desktop::Step::Press(
                    step.keys
                        .ok_or_else(|| format!("Step {at} needs \"keys\"."))?,
                ),
            });
        }
        desktop::steps(&planned)
    }
}

export!(DoSteps);
