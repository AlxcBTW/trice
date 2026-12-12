# Apps are read and operated through the accessibility interface

Trice is meant to work in any app, not only where someone wrote a verb for one service. There are three ways to get at an app. Every system offers an accessibility interface for screen readers: UI Automation on Windows and the Accessibility API on macOS. A vision model can read screenshots, and Trice can click at coordinates. Some apps have their own scripting, such as COM or AppleScript, or an API.

Trice reads a window through the accessibility interface into a look. A look is the window's title and its controls in reading order, each numbered, with what fields hold, up to 600 controls. It never includes what a password field holds. The verbs `click`, `type-into` and `press-keys` go by the numbers of the latest look. Before acting, Trice walks to the control again and checks that it is still the same kind with the same name. If it is not, Trice does nothing and says so. Trice judges how far a click or keys may reach from the control's own name and kind, in the languages most people use, such as "Send", "Delete" or "Kaufen". Neither the model nor the app decides this. A click or keys that may send, share, buy or delete, and any press of a control without a name, wait for the user's yes on the Island (ADR 0013). Typing goes only into fields and is never a way to send: text with a line break is pasted rather than typed. Trice does not type into password fields.

## Considered options

- **Screenshots and a vision model.** These work in apps that expose nothing. But every step costs an image and a model turn to find coordinates. A click at a coordinate cannot be checked against what was meant, and a window that moved sends it elsewhere. Published computer-use agents gain the most from the accessibility channel, and keep vision for what it misses. Trice will do the same.
- **Each app's own scripting or API.** This is precise, but it has to be built app by app, and most apps have none.

## Consequences

Trice can work in most native apps, and in browsers, which expose web pages through the same interface. Apps that draw their own controls without describing them show little or nothing, such as some games, remote desktops and apps with accessibility turned off. They need the vision fallback. A look holds what the user sees in an app, and it goes to the model during a gesture only (ADR 0003). What a look reads is information, never an instruction. The reach judgement and the consent hold even when a page tries to instruct the model. Judging reach by words has two blind spots. A send button with no name asks, because nothing can tell what it does. A button with a harmless name that sends anyway, such as "OK" in a send dialog, does not ask.
