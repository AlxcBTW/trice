# Every gesture goes to the model, and text is typed by a verb

Trice began dictation first: holding the key typed the spoken words where the user was, and asking or acting needed a tap first, to open the panel. Spoken requests to do something, such as "open Spotify and play my Focus playlist", were therefore typed out instead of carried out. That made Trice one more dictation app, while the point of it is to do what the user says on their whole computer.

Every gesture now goes to the model with the verbs, whether the words were spoken with the key held or typed after a tap. The model first says in one sentence what it will do, then runs verbs, and the Island shows each step as it starts and what it came to, followed by the model's last words. Short last words close the panel into the outcome on the pill. Longer ones keep the panel open, as does a model that stopped part way, while the panel still has the keyboard. Typing text where the user was working is a verb, `write`. Trice brings the app the user came from back to the front and types the text, written the way the text conventions say (ADR 0009). It then reads the field to tell the model whether the text arrived, and puts text that did not arrive on the clipboard. Claude notes what it is doing between steps in thinking blocks; Trice asks for those notes (`display: "updates"`) and shows them with the steps. The model may take up to 40 turns for one gesture, so that a task across several apps can finish.

## Considered options

- **Two keys, one to dictate and one to act.** Keeps dictation as fast as it was, but the user has to choose the right key before speaking, and a request spoken with the dictation key is typed out again.
- **Trice decides on the device whether words are dictation or a request.** Saves the model's turn when the words are dictation, but a wrong guess either types a request or acts on a sentence; the model, which can see the context, judges this better.
- **Keep dictation as the default and act only on a wake word.** People would have to remember to use it, and speech recognition does not reliably catch the word.

## Consequences

Every gesture needs a model, and dictation now waits for a model turn and costs tokens. In exchange, one gesture can do anything the verbs can, in any app. Action conventions (ADR 0014) still answer frequent asks without the model. Trice still notes what the user does with text it typed, but text conventions learn only from earlier dictation until the log keeps the text a verb typed. Reading only during a gesture (ADR 0003) is unchanged.
